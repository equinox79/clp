//! Windows 依存部分。src-tauri/src/platform_win.rs から、試作に要るものだけを持ってきた。
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::System::DataExchange::{
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, RegisterClipboardFormatW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetMessageW, SW_HIDE, SW_SHOW, SWP_NOSIZE, SWP_NOZORDER,
    SetForegroundWindow, SetWindowPos, ShowWindow, MSG, WM_HOTKEY,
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

/// マウスのある位置の少し上に、窓の左上を置く（画面外にはみ出す分は OS に任せる）
pub fn show_near_mouse(hwnd: isize, w: i32) {
    unsafe {
        let mut p = Default::default();
        if GetCursorPos(&mut p).is_ok() {
            let _ = SetWindowPos(h(hwnd), None, p.x - w / 2, p.y - 40, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
        }
        let _ = ShowWindow(h(hwnd), SW_SHOW);
        let _ = SetForegroundWindow(h(hwnd));
    }
}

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

/// 専用スレッドでグローバルホットキーを登録し、押されたら (時刻, 直前の前面窓) を送る。
/// Ctrl+Alt+V が使用中（本家 clp が起動中など）なら Ctrl+Alt+B にする。戻り値は使ったキーの表示名
pub fn start_hotkey(tx: UnboundedSender<(Instant, isize)>) -> &'static str {
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
        let name = if RegisterHotKey(None, 1, mods, 'V' as u32).is_ok() {
            "Ctrl+Alt+V"
        } else if RegisterHotKey(None, 1, mods, 'B' as u32).is_ok() {
            "Ctrl+Alt+B"
        } else {
            "（登録失敗）"
        };
        let _ = ready_tx.send(name);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY {
                let _ = tx.unbounded_send((Instant::now(), foreground()));
            }
        }
    });
    ready_rx.recv().unwrap_or("（登録失敗）")
}
