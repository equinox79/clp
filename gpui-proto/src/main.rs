//! clp の GPUI 版（移行中）。呼び出す窓を GPUI で描き、履歴・定型文・言語は本家のコードをそのまま使う。
//! データは %APPDATA%\clp-gpui に置き、初回だけ本家 clp のデータ（履歴・設定・定型文・言語）を複製する。
//! 本家と同時に動かせるよう、設定のホットキーが使用中なら Ctrl+Alt+B で呼び出す。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[allow(dead_code)]
#[path = "../../src-tauri/src/store.rs"]
mod store;
#[allow(dead_code)]
#[path = "../../src-tauri/src/snippets.rs"]
mod snippets;
#[allow(dead_code)]
#[path = "../../src-tauri/src/i18n.rs"]
mod i18n;
#[allow(dead_code)]
#[path = "../../src-tauri/src/safety.rs"]
mod safety;
mod clip;
mod config;
mod popup;
mod settings;
mod text_area;
mod text_input;
mod theme;
mod tray;
mod win;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

use gpui::{App, Bounds, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, prelude::*, px, size};
use gpui_platform::application;

use config::Config;
use snippets::Snippets;
use store::{Store, fnv, fnv_bytes};

/// 窓の大きさ（論理ピクセル）。本家の tauri.conf.json と同じ
pub const WIN_W: f32 = 640.;
pub const WIN_H: f32 = 440.;

/// snippets.rs が使う（設定画面とのやりとり用の形）
#[derive(Clone)]
pub struct SnipDto {
    pub title: String,
    pub body: String,
}

pub struct Shared {
    pub dir: PathBuf,
    cfg: RwLock<Config>,
    pub store: Mutex<Store>,
    pub snips: Mutex<Snippets>,
    /// 自分で書き戻したクリップボードの内容（再記録しないため）
    pub self_hash: AtomicU64,
    /// 記録の一時停止（トレイから切り替え。再起動で解除）
    pub paused: AtomicBool,
    /// 安全フィルター（設定でオンのときだけ使う）
    pub safe: safety::Safety,
    dict: RwLock<serde_json::Map<String, serde_json::Value>>,
    /// 実際に登録できた呼び出しキー（設定のキーが使用中なら代わりのキー）
    pub hotkey: Mutex<String>,
    /// 最近コピーしたアプリ（設定画面の「記録しないアプリ」の候補）
    pub recent: Mutex<Vec<String>>,
}

impl Shared {
    /// 表示用の文言（訳がなければキーをそのまま）
    pub fn tr(&self, key: &str) -> String {
        self.dict.read().unwrap().get(key).and_then(|v| v.as_str()).unwrap_or(key).to_string()
    }

    /// {name} を置き換えた文言
    pub fn trv(&self, key: &str, vars: &[(&str, &str)]) -> String {
        let mut s = self.tr(key);
        for (k, v) in vars {
            s = s.replace(&format!("{{{k}}}"), v);
        }
        s
    }

    pub fn cfg(&self) -> RwLockReadGuard<'_, Config> {
        self.cfg.read().unwrap()
    }

    /// 設定を変えて config.toml に書き出す（本家と同じ形式）
    pub fn update_cfg(&self, f: impl FnOnce(&mut Config)) {
        let mut c = self.cfg.write().unwrap();
        f(&mut c);
        let body = toml::to_string_pretty(&*c).unwrap_or_default();
        let _ = std::fs::write(
            self.dir.join("config.toml"),
            format!("# clp の設定。設定画面から変更できます（直接編集した場合は再起動してください）\n{body}"),
        );
    }

    /// 表示言語を読み直す
    pub fn reload_dict(&self) {
        let lang = self.cfg().language.clone();
        *self.dict.write().unwrap() = i18n::dict(&self.dir, &i18n::resolve(&lang, &self.dir));
    }
}

fn data_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        let dir = base.join("clp-gpui");
        let _ = std::fs::create_dir_all(&dir);
        copy_from_clp(&base.join("clp"), &dir);
        dir
    })
    .clone()
}

/// まだ無いファイルだけ、本家のデータから複製する（本家のデータには書き込まない）
fn copy_from_clp(src: &Path, dst: &Path) {
    for f in ["history.db", "config.toml", "snippets.toml", "safety_words.txt", "models/nsfw384.onnx"] {
        if !dst.join(f).exists() && src.join(f).exists() {
            if let Some(p) = dst.join(f).parent() {
                let _ = std::fs::create_dir_all(p);
            }
            let _ = std::fs::copy(src.join(f), dst.join(f));
        }
    }
    if !dst.join("locales").exists()
        && let Ok(rd) = std::fs::read_dir(src.join("locales"))
    {
        let _ = std::fs::create_dir_all(dst.join("locales"));
        for e in rd.flatten() {
            let _ = std::fs::copy(e.path(), dst.join("locales").join(e.file_name()));
        }
    }
}

pub fn log(s: &str) {
    use std::io::Write;
    let p = data_dir().join("perf.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{} {s}", chrono::Local::now().format("%m-%d %H:%M:%S"));
    }
}

fn on_clipboard_changed(sh: &Shared) {
    if sh.paused.load(Ordering::SeqCst) || win::clip_excluded() {
        return;
    }
    let src = win::foreground_app();
    if !src.is_empty() && src != "clp-gpui.exe" {
        let mut r = sh.recent.lock().unwrap();
        r.retain(|x| x != &src);
        r.insert(0, src.clone());
        r.truncate(8);
    }
    if !src.is_empty() && sh.cfg().exclude_apps.iter().any(|e| src.contains(&e.to_lowercase())) {
        return;
    }
    let Some(text) = clip::get_text() else {
        capture_image(sh);
        return;
    };
    if text.trim().is_empty() || text.len() > sh.cfg().max_kb * 1024 {
        return;
    }
    let h = fnv(&text);
    if sh.self_hash.compare_exchange(h, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
        return; // 自分が書き戻したもの
    }
    if sh.cfg().safety && sh.safe.text_flagged(&text) {
        return;
    }
    sh.store.lock().unwrap().insert(&text);
}

/// クリップボードの画像を PNG にして履歴に保存する
fn capture_image(sh: &Shared) {
    if sh.cfg().max_images == 0 {
        return;
    }
    let Some((w, h, rgba)) = clip::get_image() else { return };
    if w == 0 || h == 0 || w * h > clip::MAX_IMG_PIXELS || rgba.len() != w * h * 4 {
        return;
    }
    let hash = fnv_bytes(&rgba);
    if sh.self_hash.compare_exchange(hash, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
        return;
    }
    // 不適切と判定、またはモデル未取得で判定できない画像は記録しない
    if sh.cfg().safety && !matches!(sh.safe.image_verdict(w, h, &rgba), safety::Verdict::Ok) {
        return;
    }
    let Some(png) = clip::encode_png(w, h, &rgba) else { return };
    if png.len() > clip::MAX_IMG_BYTES {
        return;
    }
    let thumb = clip::make_thumb(w, h, &rgba);
    sh.store.lock().unwrap().insert_image(hash, &png, w, h, thumb.as_deref());
}

/// クリップボードを監視する（本家と同じく 120ms ごとに番号を見る）
fn start_monitor(sh: Arc<Shared>) {
    std::thread::spawn(move || {
        let mut last = win::clip_seq();
        loop {
            std::thread::sleep(Duration::from_millis(120));
            let s = win::clip_seq();
            if s != last {
                last = s;
                on_clipboard_changed(&sh);
            }
        }
    });
}

/// キーバインドを（設定に合わせて）すべて作り直す
pub fn bind_all_keys(sh: &Shared, cx: &mut App) {
    cx.clear_key_bindings();
    text_input::bind_keys(cx);
    text_area::bind_keys(cx);
    popup::bind_keys(&sh.cfg(), cx);
}

fn main() {
    let startup = Instant::now();
    let dir = data_dir();
    let cfg = Config::load(&dir);
    let store = Store::open(&dir.join("history.db"), cfg.max_items, cfg.max_images).expect("history.db を開けません");
    let snips = Snippets::new(dir.join("snippets.toml"));
    let dict = i18n::dict(&dir, &i18n::resolve(&cfg.language, &dir));
    let hotkey_cfg = cfg.hotkey.clone();
    let glass = cfg.glass;
    let (tx, rx) = futures::channel::mpsc::unbounded();
    let show_tx = tx.clone();
    let hotkey = win::start_hotkey(hotkey_cfg, tx);
    let sh = Arc::new(Shared {
        safe: safety::Safety::new(dir.clone()),
        dir,
        cfg: RwLock::new(cfg),
        store: Mutex::new(store),
        snips: Mutex::new(snips),
        self_hash: AtomicU64::new(0),
        paused: AtomicBool::new(false),
        dict: RwLock::new(dict),
        hotkey: Mutex::new(hotkey.clone()),
        recent: Mutex::new(Vec::new()),
    });
    start_monitor(sh.clone());

    application().run(move |cx: &mut App| {
        bind_all_keys(&sh, cx);
        let bounds = Bounds::centered(None, size(px(WIN_W), px(WIN_H)), cx);
        let sh_tray = sh.clone();
        let sh = sh.clone();
        log(&format!("startup {:.0}ms hotkey {hotkey}", startup.elapsed().as_secs_f64() * 1000.));
        let rx = Mutex::new(Some(rx));
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                kind: WindowKind::PopUp,
                show: false,
                focus: false,
                // 左上のつまみ（WindowControlArea::Drag）で動かせるように
                is_movable: true,
                is_resizable: false,
                window_background: if glass { WindowBackgroundAppearance::Blurred } else { WindowBackgroundAppearance::Opaque },
                ..Default::default()
            },
            move |window, cx| {
                let rx = rx.lock().unwrap().take().expect("window opened twice");
                cx.new(|cx| popup::Popup::new(sh.clone(), rx, window, cx))
            },
        )
        .detach_and_log_err(cx);
        tray::start(sh_tray.clone(), show_tx.clone(), cx);
    });
}
