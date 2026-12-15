//! 画像の文字読み取り（OCR）。Windows 10 以降に入っている OCR（Windows.Media.Ocr）を使うので、
//! 追加のダウンロードはなく、画像は端末の外に出ない。読める言語は、Windows に入れてある言語（設定 → 時刻と言語）による。
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::HSTRING;

use std::sync::atomic::{AtomicU8, Ordering};

/// 0 = まだ調べていない / 1 = 使える / 2 = 使えない（OCR の言語が入っていない）。画面から見るための印
static STATE: AtomicU8 = AtomicU8::new(0);

/// この端末で OCR が使えるか（バックグラウンドの OCR が一度調べた結果。まだなら None）
pub fn state() -> Option<bool> {
    match STATE.load(Ordering::Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// この端末で OCR が使えるか調べる（使える言語が 1 つもなければ false）。OCR のスレッドから呼ぶ
pub fn available() -> bool {
    init();
    let ok = engine().is_some();
    STATE.store(if ok { 1 } else { 2 }, Ordering::Relaxed);
    ok
}

fn init() {
    // すでに初期化済みのスレッドでは失敗するが、そのまま使える
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
}

/// ユーザーの言語設定に合う OCR。なければ英語
fn engine() -> Option<OcrEngine> {
    OcrEngine::TryCreateFromUserProfileLanguages()
        .ok()
        .or_else(|| Language::CreateLanguage(&HSTRING::from("en-US")).ok().and_then(|l| OcrEngine::TryCreateFromLanguage(&l).ok()))
}

/// RGBA の画像から文字を読み取る。読めなかったら None、文字がなければ Some("")。
/// 重いので、必ずバックグラウンドのスレッドで呼ぶこと
pub fn recognize(w: usize, h: usize, rgba: &[u8]) -> Option<String> {
    init();
    let eng = engine()?;
    let max = OcrEngine::MaxImageDimension().ok()? as usize;
    // 大きすぎる画像は縮める（上限を超えると OCR が失敗する）
    let (w, h, bgra) = if w > max || h > max {
        let k = (max as f32 / w as f32).min(max as f32 / h as f32);
        let (nw, nh) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
        let img = image::RgbaImage::from_raw(w as u32, h as u32, rgba.to_vec())?;
        let small = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle).into_raw();
        (nw as usize, nh as usize, small)
    } else {
        (w, h, rgba.to_vec())
    };
    // RGBA → BGRA
    let mut bgra = bgra;    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let stream = InMemoryRandomAccessStream::new().ok()?;
    let writer = DataWriter::CreateDataWriter(&stream).ok()?;
    writer.WriteBytes(&bgra).ok()?;
    let buf = writer.DetachBuffer().ok()?;
    let bmp = SoftwareBitmap::CreateCopyFromBuffer(&buf, BitmapPixelFormat::Bgra8, w as i32, h as i32).ok()?;
    // 完了まで待つ（バックグラウンドのスレッドなので、止まっても画面には影響しない）
    let res = eng.RecognizeAsync(&bmp).ok()?.join().ok()?;
    Some(clean(&res.Text().ok()?.to_string_lossy()))
}

/// 日本語は OCR が文字ごとに空白を入れるので、日本語の文字どうしの間の空白は取り除く
fn clean(s: &str) -> String {
    let jp = |c: char| {
        matches!(c as u32,
            0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xFF00..=0xFFEF | 0x3000..=0x303F)
    };
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == ' ' && i > 0 && i + 1 < chars.len() && jp(chars[i - 1]) && jp(chars[i + 1]) {
            continue;
        }
        out.push(c);
    }
    // カタカナの間の伸ばし棒「ー」は、ハイフンに読まれやすい
    static LONG: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = LONG.get_or_init(|| regex::Regex::new(r"(\p{Katakana})\s*[-−–‐]\s*(\p{Katakana})").unwrap());
    re.replace_all(out.trim(), "${1}ー${2}").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_japanese_spaces() {
        assert_eq!(clean("ク リ ッ プ ボ ー ド"), "クリップボード");
        assert_eq!(clean("hello world"), "hello world");
        assert_eq!(clean("clp は 軽 快"), "clp は軽快");
        assert_eq!(clean("  a b \n"), "a b");
        assert_eq!(clean("ク リ ッ プ ホ - ド 履 歴 ツ - ル"), "クリップホード履歴ツール");
        assert_eq!(clean("A-B 12-34"), "A-B 12-34");
    }

    /// 実機で OCR の呼び出しが通ることの確認（`cargo test ocr -- --ignored`）。白い画像には文字がないので、空文字が返る
    #[test]
    #[ignore]
    fn blank_image_has_no_text() {
        let (w, h) = (200usize, 100usize);
        let rgba = vec![255u8; w * h * 4];
        assert!(available(), "OCR の言語が入っていない");
        assert_eq!(recognize(w, h, &rgba).as_deref(), Some(""));
    }

    /// 文字の入った PNG を読ませる（`OCR_TEST_PNG=ファイル cargo test ocr_png -- --ignored --nocapture`）
    #[test]
    #[ignore]
    fn ocr_png() {
        let Ok(path) = std::env::var("OCR_TEST_PNG") else { return };
        let data = std::fs::read(path).unwrap();
        // ブラウザーのスクリーンショットは RGB なので、RGBA にそろえる
        let mut dec = png::Decoder::new(std::io::Cursor::new(&data));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut r = dec.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).unwrap();
        let (w, h) = (info.width as usize, info.height as usize);
        let rgba: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
            png::ColorType::Rgb => buf[..info.buffer_size()].chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
            c => panic!("unsupported {c:?}"),
        };
        println!("OCR RESULT: {:?}", recognize(w, h, &rgba));
    }
}