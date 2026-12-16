//! 画像の文字読み取り（OCR）。OS に入っている OCR を使うので、追加のダウンロードはなく、画像は端末の外に出ない。
//! 読み取りそのものは OS ごとに分ける（Windows: ocr_win.rs / macOS: ocr_mac.rs。同じ名前の関数をそろえてある）。
use std::sync::atomic::{AtomicU8, Ordering};

#[cfg_attr(windows, path = "ocr_win.rs")]
#[cfg_attr(target_os = "macos", path = "ocr_mac.rs")]
mod engine;

/// 0 = まだ調べていない / 1 = 使える / 2 = 使えない（読める言語がない）。画面から見るための印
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
    let ok = engine::ready();
    STATE.store(if ok { 1 } else { 2 }, Ordering::Relaxed);
    ok
}

/// RGBA の画像から文字を読み取る。読めなかったら None、文字がなければ Some("")。
/// 重いので、必ずバックグラウンドのスレッドで呼ぶこと
pub fn recognize(w: usize, h: usize, rgba: &[u8]) -> Option<String> {
    engine::read(w, h, rgba).map(|t| clean_lines(&t))
}

/// 行ごとに整える（行をまたいで直すと、次の行の箇条書きの「-」まで伸ばし棒にしてしまう）
fn clean_lines(s: &str) -> String {
    s.lines().map(clean).collect::<Vec<_>>().join("\n").trim().to_string()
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

    #[test]
    fn clean_keeps_lines() {
        assert_eq!(clean_lines("買い物 リ ス ト\n- ツ - ル\n- b \n"), "買い物リスト\n- ツール\n- b");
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
