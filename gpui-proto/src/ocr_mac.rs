//! macOS の文字読み取り。標準の Vision フレームワーク（VNRecognizeTextRequest）を使う。
//! 日本語は macOS 13 以降。それより前では英語だけ読む。
use objc2::rc::{Retained, autoreleasepool};
use objc2::{AnyThread, ClassType, msg_send, sel};
use objc2_core_foundation::{CFData, CFRetained};
use objc2_core_graphics::{CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo};
use objc2_foundation::{NSArray, NSDictionary, NSString};
use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel};

/// 読む言語。先頭の言語で読み方が決まり、英語を先にすると日本語が読めないので、日本語を先にする
const LANGS: [&str; 2] = ["ja-JP", "en-US"];

/// 使える言語が 1 つでもあるか
pub fn ready() -> bool {
    autoreleasepool(|_| !languages(&VNRecognizeTextRequest::new()).is_empty())
}

/// LANGS のうち、この macOS で読めるもの
fn languages(req: &VNRecognizeTextRequest) -> Vec<Retained<NSString>> {
    // 新しい方の supportedRecognitionLanguages は macOS 12 以降なので、前からあるこちらで調べる
    #[allow(deprecated)]
    let all = unsafe {
        VNRecognizeTextRequest::supportedRecognitionLanguagesForTextRecognitionLevel_revision_error(
            VNRequestTextRecognitionLevel::Accurate,
            req.revision(),
        )
    };
    let Ok(all) = all else { return vec![] };
    LANGS.iter().filter(|l| all.iter().any(|a| a.to_string() == **l)).map(|l| NSString::from_str(l)).collect()
}

pub fn read(w: usize, h: usize, rgba: &[u8]) -> Option<String> {
    autoreleasepool(|_| {
        let img = cg_image(w, h, rgba)?;
        let req = VNRecognizeTextRequest::new();
        req.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        req.setRecognitionLanguages(&NSArray::from_retained_slice(&languages(&req)));
        req.setUsesLanguageCorrection(true);
        // 言語の自動判定（macOS 13 以降）。英語だけの画像の記号が全角になるのを防ぎ、中国語・韓国語なども読める
        let auto: bool = unsafe { msg_send![&*req, respondsToSelector: sel!(setAutomaticallyDetectsLanguage:)] };
        if auto {
            req.setAutomaticallyDetectsLanguage(true);
        }
        let handler = unsafe {
            VNImageRequestHandler::initWithCGImage_options(VNImageRequestHandler::alloc(), &img, &NSDictionary::new())
        };
        // 終わるまで待つ（バックグラウンドのスレッドなので、止まっても画面には影響しない）
        let base: &VNRequest = req.as_super().as_super();
        handler.performRequests_error(&NSArray::from_slice(&[base])).ok()?;
        let lines: Vec<String> = req
            .results()?
            .iter()
            .filter_map(|o| o.topCandidates(1).firstObject().map(|t| t.string().to_string()))
            .collect();
        Some(lines.join("\n"))
    })
}

/// RGBA → CGImage。透明なところは白にする（そのまま渡すと、背景が透明な画像の文字を読めない）
fn cg_image(w: usize, h: usize, rgba: &[u8]) -> Option<CFRetained<CGImage>> {
    if w == 0 || h == 0 || rgba.len() != w * h * 4 {
        return None;
    }
    let mut px = rgba.to_vec();
    for p in px.chunks_exact_mut(4).filter(|p| p[3] != 255) {
        let a = p[3] as u32;
        for c in &mut p[..3] {
            *c = ((*c as u32 * a + 255 * (255 - a)) / 255) as u8;
        }
        p[3] = 255;
    }
    let provider = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(&px)))?;
    let space = CGColorSpace::new_device_rgb()?;
    unsafe {
        CGImage::new(
            w,
            h,
            8,
            32,
            w * 4,
            Some(&space),
            CGBitmapInfo(CGImageAlphaInfo::NoneSkipLast.0),
            Some(&provider),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}
