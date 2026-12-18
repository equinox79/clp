//! macOS 依存部分。win.rs と同じ関数群を実装する（src-tauri/src/platform_mac.rs が元）。
//! 「窓のハンドル」（isize）は NSWindow のポインタ、「前面の窓」はアプリのプロセス ID。
use std::cell::RefCell;
use std::ffi::{CStr, c_char};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use futures::channel::mpsc::UnboundedSender;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use objc2::encode::{Encode, Encoding};
use objc2::rc::autoreleasepool;
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send, sel};

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

const KEY_V: u16 = 9;
const MASK_MODS: u64 = 0x20000 | 0x40000 | 0x80000 | 0x100000; // shift|control|option|command

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Size {
    w: f64,
    h: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    origin: Point,
    size: Size,
}
unsafe impl Encode for Point {
    const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}
unsafe impl Encode for Size {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}
unsafe impl Encode for Rect {
    const ENCODING: Encoding = Encoding::Struct("CGRect", &[Point::ENCODING, Size::ENCODING]);
}

fn obj(v: isize) -> *mut AnyObject {
    v as *mut AnyObject
}

fn nil() -> *mut AnyObject {
    std::ptr::null_mut()
}

/// GPUI の窓 → NSWindow のポインタ
pub fn hwnd_of(window: &gpui::Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::AppKit(h)) => unsafe {
            let view = h.ns_view.as_ptr() as *mut AnyObject;
            let w: *mut AnyObject = msg_send![view, window];
            w as isize
        },
        _ => 0,
    }
}

/// 角を丸め、影を付ける（枠なしの窓は既定で角が四角いため）
pub fn round_corners(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let w = obj(hwnd);
        let view: *mut AnyObject = msg_send![w, contentView];
        if view.is_null() {
            return;
        }
        let _: () = msg_send![view, setWantsLayer: Bool::YES];
        let layer: *mut AnyObject = msg_send![view, layer];
        if !layer.is_null() {
            let _: () = msg_send![layer, setCornerRadius: 10.0f64];
            let _: () = msg_send![layer, setMasksToBounds: Bool::YES];
        }
        let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
        let _: () = msg_send![w, setOpaque: Bool::NO];
        let _: () = msg_send![w, setBackgroundColor: clear];
        let _: () = msg_send![w, setHasShadow: Bool::YES];
        let _: () = msg_send![w, invalidateShadow];
    }
}

/// 設定の表示位置（"center" / "mouse" / "caret"）に窓を置いて出す。
/// 座標は macOS の画面座標（左下が原点、単位はポイント）。はみ出さないよう画面の使える範囲に収める
pub fn show_at(hwnd: isize, position: &str, lw: f32, lh: f32) {
    if hwnd == 0 {
        return;
    }
    autoreleasepool(|_| unsafe {
        let mouse: Point = msg_send![class!(NSEvent), mouseLocation];
        let anchor = match position {
            "caret" => Some(caret_pos().unwrap_or(mouse)),
            "mouse" => Some(mouse),
            _ => None,
        };
        let a = anchor.unwrap_or(mouse);
        // マウス（または入力カーソル）のある画面。見つからなければメインの画面
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        let n: usize = msg_send![screens, count];
        let mut vf: Option<Rect> = None;
        for i in 0..n {
            let s: *mut AnyObject = msg_send![screens, objectAtIndex: i];
            let f: Rect = msg_send![s, frame];
            if a.x >= f.origin.x && a.x < f.origin.x + f.size.w && a.y >= f.origin.y && a.y <= f.origin.y + f.size.h {
                vf = Some(msg_send![s, visibleFrame]);
                break;
            }
        }
        let vf = vf.unwrap_or_else(|| {
            let s: *mut AnyObject = msg_send![class!(NSScreen), mainScreen];
            if s.is_null() { Rect::default() } else { msg_send![s, visibleFrame] }
        });
        let (w, h) = (lw as f64, lh as f64);
        let (x, top) = match anchor {
            Some(p) => (p.x, p.y - if position == "caret" { 6. } else { 12. }),
            None => (vf.origin.x + (vf.size.w - w) / 2., vf.origin.y + vf.size.h - (vf.size.h - h) / 4.),
        };
        let x = x.clamp(vf.origin.x, (vf.origin.x + vf.size.w - w).max(vf.origin.x));
        let y = (top - h).clamp(vf.origin.y, (vf.origin.y + vf.size.h - h).max(vf.origin.y));
        let r = Rect { origin: Point { x, y }, size: Size { w, h } };
        let win = obj(hwnd);
        let _: () = msg_send![win, setFrame: r, display: Bool::YES];
        // 呼び出す窓は GPUI では「前のアプリをアクティブにしたまま出るパネル」なので、キーは届いても日本語入力（IME）が
        // 前のアプリに残る。clp をアクティブにしてから出し、閉じるときに前のアプリへ戻す（hide）
        let me = std::process::id() as isize;
        let front = foreground();
        if front != me {
            PREV_APP.store(front, Ordering::SeqCst);
        }
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        // macOS 14 からの activate はすぐ効く。それより前は activateIgnoringOtherApps:
        let modern: Bool = msg_send![app, respondsToSelector: sel!(activate)];
        if modern.as_bool() {
            let _: () = msg_send![app, activate];
        } else {
            let _: () = msg_send![app, activateIgnoringOtherApps: Bool::YES];
        }
        let _: () = msg_send![win, makeKeyAndOrderFront: nil()];
        let _: () = msg_send![win, orderFrontRegardless];
        let _: () = msg_send![win, invalidateShadow];
    });
}

/// 前面アプリの入力カーソル位置は未対応（Tauri 版と同じく、マウス位置にフォールバックする）
fn caret_pos() -> Option<Point> {
    None
}

/// 窓が出ているか（表示中にもう一度ホットキーを押したら閉じるため）
pub fn is_shown(hwnd: isize, _prev: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    unsafe {
        let v: Bool = msg_send![obj(hwnd), isVisible];
        v.as_bool()
    }
}

/// 窓を出す前に前面だったアプリのプロセス ID（閉じたときにそこへ戻す）
static PREV_APP: AtomicIsize = AtomicIsize::new(0);

pub fn hide(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    autoreleasepool(|_| unsafe {
        let _: () = msg_send![obj(hwnd), orderOut: nil()];
        // clp がアクティブなまま閉じたとき（Esc、貼り付け、もう一度ホットキー）は、前のアプリに戻す。
        // ほかのアプリをクリックして閉じたときは、そのアプリがもうアクティブなので何もしない
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let active: Bool = msg_send![app, isActive];
        let prev = PREV_APP.load(Ordering::SeqCst);
        if active.as_bool() && prev != 0 {
            let ra: *mut AnyObject =
                msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: prev as i32];
            if !ra.is_null() {
                // NSApplicationActivateIgnoringOtherApps
                let _: Bool = msg_send![ra, activateWithOptions: 2usize];
            }
        }
    });
}

/// 最前面アプリのプロセス ID
pub fn foreground() -> isize {
    autoreleasepool(|_| unsafe {
        let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        let app: *mut AnyObject = msg_send![ws, frontmostApplication];
        if app.is_null() {
            return 0;
        }
        let pid: i32 = msg_send![app, processIdentifier];
        pid as isize
    })
}

fn nsstring(s: *mut AnyObject) -> Option<String> {
    if s.is_null() {
        return None;
    }
    unsafe {
        let c: *const c_char = msg_send![s, UTF8String];
        (!c.is_null()).then(|| CStr::from_ptr(c).to_string_lossy().into_owned())
    }
}

/// 前面アプリの名前（小文字）と Bundle ID（小文字）。除外するアプリの判定用。先頭が表示に使う名前
pub fn foreground_app() -> Vec<String> {
    autoreleasepool(|_| unsafe {
        let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        let app: *mut AnyObject = msg_send![ws, frontmostApplication];
        if app.is_null() {
            return vec![];
        }
        let name: *mut AnyObject = msg_send![app, localizedName];
        let id: *mut AnyObject = msg_send![app, bundleIdentifier];
        [nsstring(name), nsstring(id)].into_iter().flatten().map(|s| s.to_lowercase()).collect()
    })
}

/// 前面ウィンドウ（アプリ）が `target` に戻るのを待つ
pub fn restore_foreground(target: isize, timeout: Duration) {
    if target == 0 {
        return;
    }
    let start = Instant::now();
    let mut tried = false;
    while foreground() != target && start.elapsed() < timeout {
        if !tried && start.elapsed() > Duration::from_millis(40) {
            autoreleasepool(|_| unsafe {
                let app: *mut AnyObject =
                    msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: target as i32];
                if !app.is_null() {
                    // NSApplicationActivateIgnoringOtherApps
                    let _: Bool = msg_send![app, activateWithOptions: 2usize];
                }
            });
            tried = true;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

/// 押しっぱなしの修飾キー（ホットキーの ⌃⌥ など）が離れるのを待ってから ⌘V を送る
pub fn send_paste() {
    let start = Instant::now();
    while unsafe { CGEventSourceFlagsState(0) } & MASK_MODS != 0 && start.elapsed() < Duration::from_millis(300) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let Ok(src) = CGEventSource::new(CGEventSourceStateID::HIDSystemState) else { return };
    for down in [true, false] {
        if let Ok(ev) = CGEvent::new_keyboard_event(src.clone(), KEY_V, down) {
            ev.set_flags(CGEventFlags::CGEventFlagCommand);
            ev.post(CGEventTapLocation::HID);
        }
    }
}

/// アクセシビリティの許可（自動貼り付けに必須）が無ければ、システム設定のその画面を開く
pub fn ensure_permissions() {
    if unsafe { AXIsProcessTrusted() } == 0 {
        let _ = Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .spawn();
    }
}

// ---------- クリップボード ----------

/// NSPasteboard.changeCount（変更のたびに増える）
pub fn clip_seq() -> u32 {
    autoreleasepool(|_| unsafe {
        let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
        let n: isize = msg_send![pb, changeCount];
        n as u32
    })
}

/// パスワードマネージャー等の「機密/一時」マーカー（nspasteboard.org の規約）
pub fn clip_excluded() -> bool {
    autoreleasepool(|_| unsafe {
        let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
        let types: *mut AnyObject = msg_send![pb, types];
        if types.is_null() {
            return false;
        }
        let count: usize = msg_send![types, count];
        (0..count).any(|i| {
            let t: *mut AnyObject = msg_send![types, objectAtIndex: i];
            matches!(
                nsstring(t).as_deref(),
                Some("org.nspasteboard.ConcealedType" | "org.nspasteboard.TransientType")
            )
        })
    })
}

// ---------- 起動・自動起動・ファイル ----------

/// すでに起動していれば false（一時フォルダのロックファイルで判定。ロックはプロセス終了まで持ち続ける）
pub fn single_instance(app: &str) -> bool {
    let p = std::env::temp_dir().join(format!("{app}-single-instance.lock"));
    let Ok(f) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&p) else { return true };
    match f.try_lock() {
        Ok(()) => {
            std::mem::forget(f);
            true
        }
        Err(std::fs::TryLockError::WouldBlock) => false,
        Err(_) => true,
    }
}

/// ログイン時の自動起動（LaunchAgent）。場所と Label は Tauri 版と同じ
fn agent_path() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    let name = if cfg!(feature = "side-by-side") { "local.clp-gpui.app.plist" } else { "local.clp.app.plist" };
    Path::new(&home).join("Library/LaunchAgents").join(name)
}

pub fn autostart_enabled() -> bool {
    agent_path().exists()
}

pub fn set_autostart(on: bool) {
    let p = agent_path();
    if !on {
        let _ = std::fs::remove_file(&p);
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let label = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>Label</key><string>{label}</string>\n<key>ProgramArguments</key><array><string>{}</string></array>\n<key>RunAtLoad</key><true/>\n</dict></plist>\n",
        exe.display()
    );
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&p, plist);
}

pub fn open_text(p: &Path) {
    let _ = Command::new("open").arg("-t").arg(p).spawn();
}

/// フォルダを開く（無ければ作る）
pub fn open_folder(p: &Path) {
    let _ = std::fs::create_dir_all(p);
    let _ = Command::new("open").arg(p).spawn();
}

// ---------- 呼び出しキー ----------

thread_local! {
    /// グローバルホットキー（メインスレッドで作り、メインスレッドから登録し直す）
    static HK: RefCell<Option<(GlobalHotKeyManager, HotKey)>> = const { RefCell::new(None) };
}

fn parse_hotkey(s: &str) -> Option<HotKey> {
    s.parse::<HotKey>().ok()
}

/// グローバルホットキーを登録し、押されたら (時刻, 直前の前面アプリ) を送る。メインスレッドで呼ぶこと。
/// 設定のキーが使えなければ Ctrl+Alt+B にする。戻り値は使ったキーの表示名
pub fn start_hotkey(combo: String, tx: UnboundedSender<(Instant, isize)>) -> String {
    let Ok(mgr) = GlobalHotKeyManager::new() else { return "（登録失敗）".into() };
    GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
        if e.state == HotKeyState::Pressed {
            let _ = tx.unbounded_send((Instant::now(), foreground()));
        }
    }));
    let mut name = "（登録失敗）".to_string();
    let mut used = None;
    // macOS は他のアプリと同じキーでも登録できてしまうので、本家と並べて動かすときは最初から Ctrl+Alt+B にする
    let first = if cfg!(feature = "side-by-side") { "Ctrl+Alt+B" } else { combo.as_str() };
    for c in [first, "Ctrl+Alt+B"] {
        if let Some(k) = parse_hotkey(c)
            && mgr.register(k).is_ok()
        {
            name = c.to_string();
            used = Some(k);
            break;
        }
    }
    if let Some(k) = used {
        HK.with(|h| *h.borrow_mut() = Some((mgr, k)));
    }
    name
}

/// 呼び出しキーとして使える形か
pub fn hotkey_supported(combo: &str) -> bool {
    parse_hotkey(combo).is_some()
}

/// 呼び出しキーを登録し直す。使えなければ元のキーのまま false
pub fn set_hotkey(combo: &str) -> bool {
    let Some(new) = parse_hotkey(combo) else { return false };
    HK.with(|h| {
        let mut h = h.borrow_mut();
        let Some((mgr, cur)) = h.as_mut() else { return false };
        let _ = mgr.unregister(*cur);
        if mgr.register(new).is_ok() {
            *cur = new;
            true
        } else {
            let _ = mgr.register(*cur);
            false
        }
    })
}
