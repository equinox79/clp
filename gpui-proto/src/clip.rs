//! クリップボードの読み書きと、画像の PNG 変換・サムネイル。src-tauri/src/lib.rs と同じ処理
use std::time::Duration;

/// 画像1枚あたりの上限（ピクセル数 / PNG のバイト数）
pub const MAX_IMG_PIXELS: usize = 30_000_000;
pub const MAX_IMG_BYTES: usize = 24 * 1024 * 1024;

pub fn get_text() -> Option<String> {
    for _ in 0..4 {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            match cb.get_text() {
                Ok(t) => return Some(t),
                Err(arboard::Error::ContentNotAvailable) => return None,
                Err(_) => {}
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    None
}

pub fn set_text(text: &str) -> bool {
    for _ in 0..6 {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            if cb.set_text(text.to_string()).is_ok() {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    false
}

pub fn get_image() -> Option<(usize, usize, Vec<u8>)> {
    for _ in 0..4 {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            match cb.get_image() {
                Ok(i) => return Some((i.width, i.height, i.bytes.into_owned())),
                Err(arboard::Error::ContentNotAvailable) => return None,
                Err(_) => {}
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    None
}

pub fn set_image(w: usize, h: usize, rgba: Vec<u8>) -> bool {
    for _ in 0..6 {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let img = arboard::ImageData { width: w, height: h, bytes: std::borrow::Cow::Borrowed(&rgba) };
            if cb.set_image(img).is_ok() {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    false
}

pub fn encode_png(w: usize, h: usize, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    enc.write_header().ok()?.write_image_data(rgba).ok()?;
    Some(out)
}

/// 一覧用の小さなサムネイル（PNG。72×44 に収まる大きさ）
pub fn make_thumb(w: usize, h: usize, rgba: &[u8]) -> Option<Vec<u8>> {
    let img = image::RgbaImage::from_raw(w as u32, h as u32, rgba.to_vec())?;
    let k = (72.0 / w as f32).min(44.0 / h as f32).min(1.0);
    let (tw, th) = (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1));
    let small = image::imageops::resize(&img, tw, th, image::imageops::FilterType::Triangle);
    encode_png(tw as usize, th as usize, small.as_raw())
}

/// 表示用に、PNG を (max_w, max_h) に収まるよう縮めて GPUI の画像（BGRA）にする。
/// 原寸のまま渡すと、大きなスクリーンショットで GPU メモリを数百 MB 使うため
pub fn render_image(png: &[u8], max_w: u32, max_h: u32) -> Option<gpui::RenderImage> {
    let (w, h, rgba) = decode_png(png)?;
    let img = image::RgbaImage::from_raw(w as u32, h as u32, rgba)?;
    let k = (max_w as f32 / w as f32).min(max_h as f32 / h as f32).min(1.0);
    let mut img = if k < 1.0 {
        let (tw, th) = (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1));
        image::imageops::resize(&img, tw, th, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    for px in img.chunks_exact_mut(4) {
        px.swap(0, 2); // RGBA → BGRA
    }
    Some(gpui::RenderImage::new(vec![image::Frame::new(img)]))
}

pub fn decode_png(data: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    buf.truncate(info.buffer_size());
    Some((info.width as usize, info.height as usize, buf))
}

/// 貼り付け前の整形
pub fn transform(text: &str, kind: Xform) -> String {
    match kind {
        Xform::None => text.to_string(),
        Xform::Trim => text.trim().to_string(),
        Xform::OneLine => text
            .split(['\r', '\n'])
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
        Xform::Upper => text.to_uppercase(),
        Xform::Lower => text.to_lowercase(),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Xform {
    None,
    Trim,
    OneLine,
    Upper,
    Lower,
}
