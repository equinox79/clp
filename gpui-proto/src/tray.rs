//! トレイアイコンとメニュー（tray-icon クレート）。GPUI のメインスレッドで作り、イベントはチャネルで受ける。
//! メニューの文言は起動時の言語のまま（言語を変えたら再起動で反映）
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::App;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::{Shared, win};

enum Cmd {
    Show,
    Menu(String),
    /// 新しい版が見つかった（ツールチップで知らせる）
    UpdateFound(String),
}

static TX: OnceLock<UnboundedSender<Cmd>> = OnceLock::new();

/// 新しい版が見つかったことをトレイに知らせる（どのスレッドからでもよい）
pub fn notify_update(version: &str) {
    if let Some(tx) = TX.get() {
        let _ = tx.unbounded_send(Cmd::UpdateFound(version.to_string()));
    }
}

fn icon() -> Option<Icon> {
    let (w, h, rgba) = crate::clip::decode_png(include_bytes!("../../src-tauri/icons/32x32.png"))?;
    Icon::from_rgba(rgba, w as u32, h as u32).ok()
}

/// トレイを作る。show には窓を出す要求（ホットキーと同じ形）を送る
pub fn start(sh: Arc<Shared>, show: UnboundedSender<(Instant, isize)>, cx: &mut App) {
    let (tx, mut rx) = unbounded::<Cmd>();
    let _ = TX.set(tx.clone());
    let t = tx.clone();
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        let _ = t.unbounded_send(Cmd::Menu(e.id.0));
    }));
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            let _ = tx.unbounded_send(Cmd::Show);
        }
    }));

    let m_show = MenuItem::with_id("show", sh.tr("tray.show"), true, None);
    let m_pause = CheckMenuItem::with_id("pause", sh.tr("tray.pause"), true, false, None);
    let m_snip = MenuItem::with_id("snip", sh.tr("tray.snippets"), true, None);
    let m_auto = CheckMenuItem::with_id("auto", sh.tr("gen.auto_h"), true, win::autostart_enabled(), None);
    let m_set = MenuItem::with_id("settings", sh.tr("tray.settings"), true, None);
    let m_upd = MenuItem::with_id("update", sh.tr("tray.update"), true, None);
    let m_quit = MenuItem::with_id("quit", sh.tr("tray.quit"), true, None);
    let menu = Menu::new();
    let sep = PredefinedMenuItem::separator();
    let _ = menu.append_items(&[&m_show, &m_pause, &m_snip, &sep, &m_auto, &m_set, &m_upd, &sep, &m_quit]);
    let mut b = TrayIconBuilder::new().with_menu(Box::new(menu)).with_menu_on_left_click(false).with_tooltip("clp");
    if let Some(i) = icon() {
        b = b.with_icon(i);
    }
    let tray: TrayIcon = match b.build() {
        Ok(t) => t,
        Err(e) => {
            crate::log(&format!("tray failed: {e}"));
            return;
        }
    };

    cx.spawn(async move |cx| {
        let _tray = tray; // タスクが生きている間、トレイを保つ
        let mut update: Option<String> = None;
        let tip = |paused: bool, update: &Option<String>| {
            if paused {
                sh.tr("tray.tip_paused")
            } else if let Some(v) = update {
                sh.trv("tray.tip_update", &[("v", v)])
            } else {
                "clp".into()
            }
        };
        while let Some(cmd) = rx.next().await {
            match cmd {
                Cmd::Show => {
                    let _ = show.unbounded_send((Instant::now(), win::foreground()));
                }
                Cmd::UpdateFound(v) => {
                    update = Some(v);
                    let _ = _tray.set_tooltip(Some(tip(sh.paused.load(Ordering::SeqCst), &update)));
                }
                Cmd::Menu(id) => match id.as_str() {
                    "show" => {
                        let _ = show.unbounded_send((Instant::now(), win::foreground()));
                    }
                    "pause" => {
                        let on = !sh.paused.load(Ordering::SeqCst);
                        sh.paused.store(on, Ordering::SeqCst);
                        m_pause.set_checked(on);
                        let _ = _tray.set_tooltip(Some(tip(on, &update)));
                    }
                    "snip" => {
                        let sh2 = sh.clone();
                        let _ = cx.update(|cx| crate::settings::open(sh2, Some(crate::settings::Page::Snip), cx));
                    }
                    "auto" => {
                        let on = !win::autostart_enabled();
                        win::set_autostart(on);
                        m_auto.set_checked(win::autostart_enabled());
                    }
                    "settings" => {
                        let sh2 = sh.clone();
                        let _ = cx.update(|cx| crate::settings::open(sh2, None, cx));
                    }
                    "update" => {
                        let sh2 = sh.clone();
                        let _ = cx.update(|cx| crate::settings::open(sh2, Some(crate::settings::Page::About), cx));
                    }
                    "quit" => {
                        let _ = cx.update(|cx| cx.quit());
                    }
                    _ => {}
                },
            }
        }
    })
    .detach();
}
