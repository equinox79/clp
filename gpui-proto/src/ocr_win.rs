//! Windows の文字読み取り。Windows 10 以降に入っている OCR（Windows.Media.Ocr）を使う。
//! 読める言語は、Windows に入れてある言語（設定 → 時刻と言語）による。
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::HSTRING;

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

/// 使える言語が 1 つでもあるか
pub fn ready() -> bool {
    init();
    engine().is_some()
}

pub fn read(w: usize, h: usize, rgba: &[u8]) -> Option<String> {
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
    Some(res.Text().ok()?.to_string_lossy())
}
