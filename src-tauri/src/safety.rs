//! 安全フィルター（任意機能・既定オフ）。
//! - 文字: 単語リスト（同梱 + ユーザー追加）に一致したら記録しない
//! - 画像: 小型の分類モデル（ONNX・端末内で実行）が「不適切」と判定したら記録しない
//!
//! 他の部分からはこのモジュールの `Safety` だけを使う。外したいときはこのファイルと呼び出し箇所を消せばよい。

use crate::store::normalize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use tract_onnx::prelude::*;

/// 同梱の単語リスト（LDNOOBW, CC BY 4.0。src-tauri/safety/LICENSE-LDNOOBW.txt）
const WORDS: &[&str] = &[
    include_str!("../safety/words_en.txt"),
    include_str!("../safety/words_ja.txt"),
    include_str!("../safety/words_zh.txt"),
    include_str!("../safety/words_ko.txt"),
    include_str!("../safety/words_es.txt"),
    include_str!("../safety/words_fr.txt"),
    include_str!("../safety/words_de.txt"),
];

/// 画像モデル（Marqo/nsfw-image-detection-384, Apache-2.0 を ONNX に変換したもの）
pub const MODEL_URL: &str = "https://github.com/equinox79/clp/releases/download/models-v1/nsfw384.onnx";
pub const MODEL_SHA256: &str = "1ba7cf26c5fe7b9f2ef58381b378691ca27c2953bc3ca0bf814fdab5c3ed402e";
pub const MODEL_MB: usize = 23;
const MODEL_FILE: &str = "nsfw384.onnx";
const SIZE: usize = 384;
/// 「不適切」の確率がこの値以上なら除外する
const THRESHOLD: f32 = 0.5;
/// 長い文章でも先頭からこの文字数だけ調べる
const SCAN_CHARS: usize = 200_000;

struct Words {
    /// 英数字だけの語（単語として一致したときだけ当てる。例: "ass" は "class" に当てない）
    ascii: Vec<String>,
    /// 日本語・中国語などを含む語（部分一致）
    other: Vec<String>,
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

impl Words {
    fn load(dir: &Path) -> Words {
        let mut all: Vec<String> = WORDS.iter().flat_map(|s| s.lines()).map(|s| s.to_string()).collect();
        if let Ok(extra) = std::fs::read_to_string(dir.join("safety_words.txt")) {
            all.extend(extra.lines().filter(|l| !l.trim_start().starts_with('#')).map(|s| s.to_string()));
        }
        let mut ascii = Vec::new();
        let mut other = Vec::new();
        for w in all {
            let n = normalize(w.trim());
            if n.is_empty() {
                continue;
            }
            if n.is_ascii() {
                ascii.push(n);
            } else {
                other.push(n);
            }
        }
        ascii.sort();
        ascii.dedup();
        other.sort();
        other.dedup();
        Words { ascii, other }
    }

    fn hit(&self, text: &str) -> bool {
        let head: String = text.chars().take(SCAN_CHARS).collect();
        let n = normalize(&head);
        if self.other.iter().any(|w| n.contains(w.as_str())) {
            return true;
        }
        self.ascii.iter().any(|w| {
            let mut from = 0;
            while let Some(p) = n[from..].find(w.as_str()) {
                let s = from + p;
                let e = s + w.len();
                let before = n[..s].chars().next_back().map_or(false, is_word_char);
                let after = n[e..].chars().next().map_or(false, is_word_char);
                // 語の両端が英数字でなければ（記号・空白・日本語などが隣なら）単語として一致
                let edge_l = !w.chars().next().map_or(false, is_word_char) || !before;
                let edge_r = !w.chars().next_back().map_or(false, is_word_char) || !after;
                if edge_l && edge_r {
                    return true;
                }
                from = s + w.chars().next().map_or(1, |c| c.len_utf8());
                if from >= n.len() {
                    break;
                }
            }
            false
        })
    }
}

struct Model {
    run: Box<dyn Fn(Tensor) -> TractResult<TVec<TValue>> + Send + Sync>,
}

impl Model {
    fn load(path: &Path) -> TractResult<Model> {
        let plan = tract_onnx::onnx()
            .model_for_path(path)?
            .with_input_fact(0, f32::fact([1, 3, SIZE, SIZE]).into())?
            .into_optimized()?
            .into_runnable()?;
        Ok(Model { run: Box::new(move |t| plan.run(tvec!(t.into_tvalue()))) })
    }

    /// 「不適切」の確率（0〜1）
    fn prob(&self, w: usize, h: usize, rgba: &[u8]) -> TractResult<f32> {
        let img = image::RgbaImage::from_raw(w as u32, h as u32, rgba.to_vec()).ok_or_else(|| TractError::msg("bad image"))?;
        let small = image::imageops::resize(&img, SIZE as u32, SIZE as u32, image::imageops::FilterType::CatmullRom);
        let mut data = vec![0f32; 3 * SIZE * SIZE];
        for (i, px) in small.pixels().enumerate() {
            // 透明部分は白として扱う
            let a = px[3] as f32 / 255.0;
            for c in 0..3 {
                let v = (px[c] as f32 * a + 255.0 * (1.0 - a)) / 255.0;
                data[c * SIZE * SIZE + i] = (v - 0.5) / 0.5;
            }
        }
        let input: Tensor = tract_ndarray::Array4::from_shape_vec((1, 3, SIZE, SIZE), data)?.into();
        let out = (self.run)(input)?;
        let l = out[0].to_plain_array_view::<f32>()?;
        // クラス 0 = NSFW, 1 = SFW
        let (a, b) = (l[[0, 0]], l[[0, 1]]);
        let m = a.max(b);
        let (ea, eb) = ((a - m).exp(), (b - m).exp());
        Ok(ea / (ea + eb))
    }
}

pub enum Verdict {
    Ok,
    Flagged,
    /// 画像モデルが未取得（判定できない）
    NoModel,
}

pub struct Safety {
    dir: PathBuf,
    words: Mutex<(Arc<Words>, Option<SystemTime>)>,
    model: Mutex<Option<Arc<Model>>>,
}

impl Safety {
    pub fn new(dir: PathBuf) -> Safety {
        let w = Arc::new(Words::load(&dir));
        let m = Self::words_mtime(&dir);
        Safety { dir, words: Mutex::new((w, m)), model: Mutex::new(None) }
    }

    fn words_mtime(dir: &Path) -> Option<SystemTime> {
        std::fs::metadata(dir.join("safety_words.txt")).and_then(|m| m.modified()).ok()
    }

    pub fn words_path(&self) -> PathBuf {
        self.dir.join("safety_words.txt")
    }

    /// 追加リストを作る（なければ説明つきで作成）
    pub fn ensure_words_file(&self) -> PathBuf {
        let p = self.words_path();
        if !p.exists() {
            let _ = std::fs::write(
                &p,
                "# 安全フィルターの追加リスト。1行に1語。# で始まる行は無視されます。\n# 英数字だけの語は単語として一致したときだけ、それ以外（日本語など）は部分一致で判定します。\n",
            );
        }
        p
    }

    fn words(&self) -> Arc<Words> {
        let mt = Self::words_mtime(&self.dir);
        let mut g = self.words.lock().unwrap();
        if g.1 != mt {
            *g = (Arc::new(Words::load(&self.dir)), mt);
        }
        g.0.clone()
    }

    pub fn text_flagged(&self, text: &str) -> bool {
        self.words().hit(text)
    }

    pub fn model_path(&self) -> PathBuf {
        self.dir.join("models").join(MODEL_FILE)
    }

    pub fn model_ready(&self) -> bool {
        self.model_path().exists()
    }

    fn model(&self) -> Option<Arc<Model>> {
        let mut g = self.model.lock().unwrap();
        if g.is_none() {
            let p = self.model_path();
            if p.exists() {
                match Model::load(&p) {
                    Ok(m) => *g = Some(Arc::new(m)),
                    Err(e) => eprintln!("safety model load failed: {e}"),
                }
            }
        }
        g.clone()
    }

    pub fn image_verdict(&self, w: usize, h: usize, rgba: &[u8]) -> Verdict {
        let Some(m) = self.model() else { return Verdict::NoModel };
        match m.prob(w, h, rgba) {
            Ok(p) if p >= THRESHOLD => Verdict::Flagged,
            Ok(_) => Verdict::Ok,
            // 判定に失敗したときは、安全側に倒して記録しない
            Err(_) => Verdict::Flagged,
        }
    }

    /// モデルをダウンロードする。progress(取得済み, 全体) を随時呼ぶ。SHA-256 が合わなければ破棄する
    pub fn download(&self, progress: impl Fn(u64, u64)) -> Result<(), String> {
        let dest = self.model_path();
        std::fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
        let part = dest.with_extension("part");
        let mut resp = ureq::get(MODEL_URL).call().map_err(|e| e.to_string())?;
        let total: u64 = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let mut reader = resp.body_mut().as_reader();
        let mut f = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut done = 0u64;
        loop {
            let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            progress(done, total);
        }
        drop(f);
        let hex: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if hex != MODEL_SHA256 {
            let _ = std::fs::remove_file(&part);
            return Err("checksum mismatch".into());
        }
        std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;
        *self.model.lock().unwrap() = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Words {
        Words::load(Path::new("."))
    }

    #[test]
    fn ascii_words_match_as_words_only() {
        let w = words();
        assert!(!w.hit("This class is fine? classic assassin compass assistant"));
        assert!(w.hit("what an ass"));
        assert!(w.hit("これはsexです"));
        assert!(!w.hit("Sussex County, sexagenarian"));
        assert!(!w.hit("SELECT * FROM users WHERE active = 1;"));
        assert!(!w.hit("こんにちは。請求書を添付いたします。"));
    }

    #[test]
    fn model_runs_when_available() {
        let Ok(p) = std::env::var("CLP_TEST_MODEL") else { return };
        let m = Model::load(Path::new(&p)).unwrap();
        let rgba: Vec<u8> = (0..64 * 48).flat_map(|_| [200u8, 50, 50, 255]).collect();
        let t = std::time::Instant::now();
        let prob = m.prob(64, 48, &rgba).unwrap();
        println!("flat-color nsfw prob = {prob:.6}  ({:?})", t.elapsed());
        let t = std::time::Instant::now();
        let _ = m.prob(1920, 1080, &vec![128u8; 1920 * 1080 * 4]).unwrap();
        println!("1080p total {:?}", t.elapsed());
        assert!((0.0..=1.0).contains(&prob));
    }
}

#[cfg(test)]
mod download_tests {
    use super::*;

    /// ネットワークを使うので通常は実行しない（cargo test -- --ignored）
    #[test]
    #[ignore]
    fn download_real_model() {
        let dir = std::env::temp_dir().join(format!("clp_dl_{}", std::process::id()));
        let s = Safety::new(dir.clone());
        assert!(!s.model_ready());
        s.download(|_, _| {}).unwrap();
        assert!(s.model_ready());
        let m = s.image_verdict(64, 48, &vec![128u8; 64 * 48 * 4]);
        assert!(matches!(m, Verdict::Ok));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
