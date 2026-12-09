//! Windows 依存部分。src-tauri/src/platform_win.rs から、試作に要るものだけを持ってきた。
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::System::DataExchange::{
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, RegisterClipboardFormatW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetMessageW, GetWindowThreadProcessId,
    MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindow, WM_APP, WM_HOTKEY,
};
use windows::core::w;

pub fn hwnd_of(window: &gpui::Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

fn h(v: isize) -> HWND {
    HWND(v as *mut _)
}

/// Windows 11 の角丸（枠なし窓は既定で角が四角いため）
pub fn round_corners(hwnd: isize) {
    let pref = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            h(hwnd),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const _,
            std::mem::size_of_val(&pref) as u32,
        );
    }
}

/// 設定の表示位置（"center" / "mouse" / "caret"）に窓を置いて出す。
/// 本家の place_window と同じ計算で、はみ出さないよう作業領域に収める。
/// 大きさは (lw, lh)（論理ピクセル）を、出す先のモニターの拡大率で毎回設定し直す
/// （モニターをまたぐと OS が大きさを変えてしまうため）
pub fn show_at(hwnd: isize, position: &str, lw: f32, lh: f32) {
    unsafe {
        let mut cur = POINT::default();
        let _ = GetCursorPos(&mut cur);
        let anchor = match position {
            "caret" => Some(caret_pos().unwrap_or((cur.x, cur.y))),
            "mouse" => Some((cur.x, cur.y)),
            _ => None,
        };
        let (ax, ay) = anchor.unwrap_or((cur.x, cur.y));
        let mon = MonitorFromPoint(POINT { x: ax, y: ay }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let m = mi.rcWork;
            // 先にそのモニターへ移してから（拡大率の変更をここで済ませる）、大きさを決める
            let _ = SetWindowPos(h(hwnd), None, m.left, m.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            let (mut dx, mut dy) = (96u32, 96u32);
            if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_err() {
                dx = 96;
            }
            let k = dx as f32 / 96.0;
            let (ww, wh) = ((lw * k).round() as i32, (lh * k).round() as i32);
            let (mw, mh) = (m.right - m.left, m.bottom - m.top);
            let (x, y) = match anchor {
                Some(_) => (ax, ay + if position == "caret" { 6 } else { 12 }),
                None => (m.left + (mw - ww) / 2, m.top + (mh - wh) / 4),
            };
            let x = x.clamp(m.left, (m.right - ww).max(m.left));
            let y = y.clamp(m.top, (m.bottom - wh).max(m.top));
            let _ = SetWindowPos(h(hwnd), None, x, y, ww, wh, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let _ = ShowWindow(h(hwnd), SW_SHOW);
        let _ = SetForegroundWindow(h(hwnd));
    }
}

/// 前面アプリの入力カーソル（キャレット）の画面座標（x, 下端y）。取れないアプリでは None
fn caret_pos() -> Option<(i32, i32)> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return None;
        }
        let tid = GetWindowThreadProcessId(fg, None);
        let mut gi = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(tid, &mut gi).ok()?;
        if gi.hwndCaret.0.is_null() {
            return None;
        }
        let r = gi.rcCaret;
        if r.right == 0 && r.bottom == 0 && r.left == 0 && r.top == 0 {
            return None;
        }
        let mut p = POINT { x: r.left, y: r.bottom };
        if !ClientToScreen(gi.hwndCaret, &mut p).as_bool() {
            return None;
        }
        Some((p.x, p.y))
    }
}

/// 前面アプリの実行ファイル名（小文字）。除外するアプリの判定用（mac.rs と形をそろえて Vec で返す）
pub fn foreground_app() -> Vec<String> {
    let s = foreground_exe();
    if s.is_empty() { vec![] } else { vec![s] }
}

fn foreground_exe() -> String {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::core::PWSTR;
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        if pid == 0 {
            return String::new();
        }
        let Ok(hp) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(hp, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(hp);
        if !ok {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase()
    }
}

/// ログイン時の自動起動（HKCU の Run）。値の名前は Tauri 版と同じ "clp"（side-by-side では "clp-gpui"）
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = crate::APP;

/// すでに起動していれば false（名前付きミューテックスで判定。ハンドルはプロセス終了まで持ち続ける）
pub fn single_instance(app: &str) -> bool {
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = format!("Local\\{app}-single-instance\0").encode_utf16().collect();
    unsafe {
        match CreateMutexW(None, false, windows::core::PCWSTR(name.as_ptr())) {
            // ハンドルは閉じない（プロセスが終わるまでミューテックスを持つ）
            Ok(_h) => GetLastError() != ERROR_ALREADY_EXISTS,
            Err(_) => true,
        }
    }
}

fn no_window(c: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000)
}

pub fn autostart_enabled() -> bool {
    no_window(std::process::Command::new("reg").args(["query", RUN_KEY, "/v", RUN_NAME]))
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn set_autostart(on: bool) {
    let mut c = std::process::Command::new("reg");
    if on {
        let Ok(exe) = std::env::current_exe() else { return };
        c.args(["add", RUN_KEY, "/v", RUN_NAME, "/t", "REG_SZ", "/d", &format!("\"{}\"", exe.display()), "/f"]);
    } else {
        c.args(["delete", RUN_KEY, "/v", RUN_NAME, "/f"]);
    }
    let _ = no_window(&mut c).status();
}

pub fn open_text(p: &std::path::Path) {
    let _ = std::process::Command::new("notepad.exe").arg(p).spawn();
}

/// フォルダを開く（無ければ作る。無いまま渡すとエクスプローラーはドキュメントを開いてしまう）
pub fn open_folder(p: &std::path::Path) {
    let _ = std::fs::create_dir_all(p);
    let _ = std::process::Command::new("explorer.exe").arg(p).spawn();
}

/// 窓が出ているか（ホットキーを押したとき前面にあったのがこの窓か）
pub fn is_shown(hwnd: isize, prev: isize) -> bool {
    prev == hwnd
}

/// macOS 用（アクセシビリティの許可）。Windows では何もしない
pub fn ensure_permissions() {}

pub fn hide(hwnd: isize) {
    unsafe {
        let _ = ShowWindow(h(hwnd), SW_HIDE);
    }
}

pub fn foreground() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

pub fn clip_seq() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

/// パスワードマネージャー等が付ける「履歴に残さない」フラグ
pub fn clip_excluded() -> bool {
    unsafe {
        let f = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        f != 0 && IsClipboardFormatAvailable(f).is_ok()
    }
}

/// 前面ウィンドウが `target` に戻るのを待つ
pub fn restore_foreground(target: isize, timeout: Duration) {
    if target == 0 {
        return;
    }
    let start = Instant::now();
    let mut tried = false;
    while foreground() != target && start.elapsed() < timeout {
        if !tried && start.elapsed() > Duration::from_millis(40) {
            unsafe {
                let _ = SetForegroundWindow(h(target));
            }
            tried = true;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// 押しっぱなしの修飾キーを先に離してから Ctrl+V を送る
pub fn send_paste() {
    let mut inputs: Vec<INPUT> = Vec::new();
    for vk in [VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, VK_CONTROL] {
        let down = unsafe { GetAsyncKeyState(vk.0 as i32) } as u16 & 0x8000 != 0;
        if down {
            inputs.push(key(vk, true));
        }
    }
    inputs.push(key(VK_CONTROL, false));
    inputs.push(key(VK_V, false));
    inputs.push(key(VK_V, true));
    inputs.push(key(VK_CONTROL, true));
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// "Ctrl+Alt+V" → RegisterHotKey の (修飾キー, 仮想キー)
fn parse_hotkey(s: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let parts: Vec<&str> = s.split('+').collect();
    let (key, mods) = parts.split_last()?;
    let mut m = MOD_NOREPEAT;
    for x in mods {
        m |= match *x {
            "Ctrl" => MOD_CONTROL,
            "Alt" => MOD_ALT,
            "Shift" => MOD_SHIFT,
            "Super" => MOD_WIN,
            _ => return None,
        };
    }
    let vk = match *key {
        k if k.len() == 1 && k.chars().all(|c| c.is_ascii_alphanumeric()) => k.to_ascii_uppercase().as_bytes()[0] as u32,
        "Space" => VK_SPACE.0 as u32,
        k if k.starts_with('F') => VK_F1.0 as u32 + k[1..].parse::<u32>().ok().filter(|n| (1..=12).contains(n))? - 1,
        _ => return None,
    };
    Some((m, vk))
}

/// ホットキーのスレッド（登録し直しの依頼を送る先）
static HK_THREAD: AtomicU32 = AtomicU32::new(0);
/// 登録し直しの依頼（新しいキー, 結果の返し先）
static HK_REQ: Mutex<Option<((HOT_KEY_MODIFIERS, u32), std::sync::mpsc::Sender<bool>)>> = Mutex::new(None);
const WM_REREGISTER: u32 = WM_APP + 1;

/// 専用スレッドでグローバルホットキーを登録し、押されたら (時刻, 直前の前面窓) を送る。
/// 設定のキーが使用中（本家 clp が起動中など）なら Ctrl+Alt+B にする。戻り値は使ったキーの表示名
pub fn start_hotkey(combo: String, tx: UnboundedSender<(Instant, isize)>) -> String {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        // スレッドのメッセージキューを先に作る（PostThreadMessage を受けられるように）
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        HK_THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
        let fallback = (MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'B' as u32);
        let mut cur = parse_hotkey(&combo).unwrap_or((MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'V' as u32));
        let name = if RegisterHotKey(None, 1, cur.0, cur.1).is_ok() {
            combo
        } else if RegisterHotKey(None, 1, fallback.0, fallback.1).is_ok() {
            cur = fallback;
            "Ctrl+Alt+B".into()
        } else {
            "（登録失敗）".into()
        };
        let _ = ready_tx.send(name);
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY {
                let _ = tx.unbounded_send((Instant::now(), foreground()));
            } else if msg.message == WM_REREGISTER
                && let Some((new, reply)) = HK_REQ.lock().unwrap().take()
            {
                let _ = UnregisterHotKey(None, 1);
                let ok = RegisterHotKey(None, 1, new.0, new.1).is_ok();
                if ok {
                    cur = new;
                } else {
                    let _ = RegisterHotKey(None, 1, cur.0, cur.1);
                }
                let _ = reply.send(ok);
            }
        }
    });
    ready_rx.recv().unwrap_or_else(|_| "（登録失敗）".into())
}

/// 呼び出しキーとして使える形か（RegisterHotKey に渡せるか）
pub fn hotkey_supported(combo: &str) -> bool {
    parse_hotkey(combo).is_some()
}

/// 呼び出しキーを登録し直す。使えなければ元のキーのまま false
pub fn set_hotkey(combo: &str) -> bool {
    let Some(k) = parse_hotkey(combo) else { return false };
    let tid = HK_THREAD.load(Ordering::SeqCst);
    if tid == 0 {
        return false;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    *HK_REQ.lock().unwrap() = Some((k, tx));
    unsafe {
        if PostThreadMessageW(tid, WM_REREGISTER, WPARAM(0), LPARAM(0)).is_err() {
            return false;
        }
    }
    rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false)
}
