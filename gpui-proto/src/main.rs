//! clp の呼び出す窓を GPUI で作る試作。
//! 履歴の保存と検索は src-tauri/src/store.rs をそのまま使い、データは %APPDATA%\clp-gpui に分けて置く
//! （初回だけ本家 clp の history.db を複製する）。本家と同時に動かせるよう、
//! Ctrl+Alt+V が使用中なら Ctrl+Alt+B で呼び出す。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[allow(dead_code)]
#[path = "../../src-tauri/src/store.rs"]
mod store;
mod text_input;
mod win;

use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt;
use gpui::{
    App, Bounds, Context, Entity, FocusHandle, Focusable, HighlightStyle, KeyBinding, ScrollStrategy,
    SharedString, StyledText, UniformListScrollHandle, Window, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, actions, div, prelude::*, px, rgb, size, uniform_list,
};
use gpui_platform::application;

use store::{Row, Store, fnv, normalize};
use text_input::{InputEvent, TextInput};

actions!(clp, [MoveUp, MoveDown, Dismiss, Quit]);

const WIN_W: f32 = 640.;
const WIN_H: f32 = 420.;

/// 色（本家の「ダーク」テーマに近いもの）
mod c {
    pub const BG: u32 = 0x2b2c30;
    pub const FG: u32 = 0xe6e6e6;
    pub const SUB: u32 = 0x9aa0a8;
    pub const LINE: u32 = 0x3a3b40;
    pub const SEL: u32 = 0x2f3d5c;
    pub const MARK: u32 = 0x7a6420;
    pub const ACCENT: u32 = 0x5b8cff;
    pub const MARKER: u32 = 0x6f9bff;
}

struct Shared {
    store: Mutex<Store>,
    /// 自分で書き戻したクリップボードの内容（再記録しないため）
    self_hash: AtomicU64,
}

struct Popup {
    shared: Arc<Shared>,
    input: Entity<TextInput>,
    rows: Vec<Row>,
    sel: usize,
    preview: String,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    hwnd: isize,
    prev: isize,
    hotkey: &'static str,
    /// ホットキーを受けた時刻（次の描画で、表示までの時間を測る）
    pending: Option<Instant>,
    last_ms: Option<f64>,
    startup_ms: f64,
}

impl Popup {
    fn new(
        shared: Arc<Shared>,
        hotkey: &'static str,
        startup: Instant,
        rx: futures::channel::mpsc::UnboundedReceiver<(Instant, isize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| TextInput::new("検索…", "", cx));
        cx.subscribe(&input, |this, input, ev, cx| match ev {
            InputEvent::Changed => {
                let q = input.read(cx).text().to_string();
                this.refresh(&q);
                cx.notify();
            }
            InputEvent::Submitted => this.paste(cx),
        })
        .detach();

        // ホットキー（別スレッド）を受けて窓を出す
        let mut rx = rx;
        cx.spawn_in(window, async move |this, cx| {
            while let Some((at, prev)) = rx.next().await {
                let _ = this.update_in(cx, |this, window, cx| this.show(at, prev, window, cx));
            }
        })
        .detach();

        // ほかの窓に移ったら隠す
        cx.observe_window_activation(window, |this, window, _cx| {
            if !window.is_window_active() && this.hwnd != 0 {
                win::hide(this.hwnd);
            }
        })
        .detach();

        let hwnd = win::hwnd_of(window);
        win::round_corners(hwnd);
        let mut p = Self {
            shared,
            input,
            rows: vec![],
            sel: 0,
            preview: String::new(),
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            hwnd,
            prev: 0,
            hotkey,
            pending: None,
            last_ms: None,
            startup_ms: startup.elapsed().as_secs_f64() * 1000.,
        };
        p.refresh("");
        p
    }

    fn refresh(&mut self, q: &str) {
        self.rows = self.shared.store.lock().unwrap().search(q);
        self.sel = 0;
        self.load_preview();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    fn load_preview(&mut self) {
        self.preview = self
            .rows
            .get(self.sel)
            .and_then(|r| self.shared.store.lock().unwrap().get_text(r.id))
            .map(|t| visible(&t))
            .unwrap_or_default();
    }

    fn show(&mut self, at: Instant, prev: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.hwnd == 0 {
            return;
        }
        if prev == self.hwnd {
            // 表示中にもう一度押したら閉じる
            win::hide(self.hwnd);
            return;
        }
        self.prev = prev;
        self.pending = Some(at);
        self.input.update(cx, |i, cx| i.set_text("", cx));
        self.refresh("");
        win::show_near_mouse(self.hwnd, WIN_W as i32);
        window.focus(&self.input.focus_handle(cx), cx);
        window.refresh();
        cx.notify();
    }

    fn move_sel(&mut self, d: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let n = self.rows.len() as isize;
        self.sel = ((self.sel as isize + d + n) % n) as usize;
        self.scroll.scroll_to_item(self.sel, ScrollStrategy::Nearest);
        self.load_preview();
        cx.notify();
    }

    fn paste(&mut self, _cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(self.sel) else { return };
        let text = {
            let mut s = self.shared.store.lock().unwrap();
            s.touch(row.id);
            s.get_text(row.id)
        };
        let Some(text) = text else { return };
        self.shared.self_hash.store(fnv(&text), Ordering::SeqCst);
        if arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).is_err() {
            return;
        }
        win::hide(self.hwnd);
        let prev = self.prev;
        std::thread::spawn(move || {
            win::restore_foreground(prev, Duration::from_millis(400));
            std::thread::sleep(Duration::from_millis(15));
            win::send_paste();
        });
    }

    fn dismiss(&mut self, _: &Dismiss, _: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).text().is_empty() {
            win::hide(self.hwnd);
        } else {
            self.input.update(cx, |i, cx| i.set_text("", cx));
        }
    }

    fn render_row(&self, ix: usize, terms: &[String]) -> gpui::Stateful<gpui::Div> {
        let r = &self.rows[ix];
        let text: SharedString = r.preview.clone().into();
        let hl = highlights(&r.preview, terms);
        div()
            .id(("row", ix))
            .h(px(34.))
            .px_4()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .when(ix == self.sel, |d| d.bg(rgb(c::SEL)))
            .child(
                div()
                    .w(px(14.))
                    .flex_none()
                    .text_size(px(11.))
                    .text_color(rgb(c::ACCENT))
                    .child(if r.pinned { "●" } else { "" }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(StyledText::new(text).with_highlights(hl)),
            )
            .child(div().flex_none().text_size(px(12.)).text_color(rgb(c::SUB)).child(when(r.ts)))
    }
}

impl Render for Popup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(at) = self.pending.take() {
            // この描画が画面に出た時点までを「表示にかかった時間」とする
            let entity = cx.entity();
            window.on_next_frame(move |_, cx| {
                let ms = at.elapsed().as_secs_f64() * 1000.;
                entity.update(cx, |this, cx| {
                    this.last_ms = Some(ms);
                    cx.notify();
                });
                log(&format!("show {ms:.1}ms"));
            });
        }
        let terms = store::terms(self.input.read(cx).text());
        let count = self.rows.len();
        let hint = format!(
            "Enter 貼付　↑↓ 選択　Esc 閉じる　Ctrl+Q 終了　|　呼び出し {}　|　起動 {:.0}ms　表示 {}",
            self.hotkey,
            self.startup_ms,
            self.last_ms.map(|m| format!("{m:.1}ms")).unwrap_or("–".into()),
        );
        div()
            .key_context("Clp")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &MoveUp, _, cx| this.move_sel(-1, cx)))
            .on_action(cx.listener(|this, _: &MoveDown, _, cx| this.move_sel(1, cx)))
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(c::BG))
            .text_color(rgb(c::FG))
            .text_size(px(14.))
            .font_family("Yu Gothic UI")
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(c::LINE))
                    .child(self.input.clone())
                    .child(div().text_size(px(12.)).text_color(rgb(c::SUB)).child(format!("{count} 件"))),
            )
            .child(
                div().flex_1().min_h_0().child(
                    uniform_list(
                        "rows",
                        count,
                        cx.processor(move |this, range: Range<usize>, _, _| {
                            range.map(|ix| this.render_row(ix, &terms)).collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(&self.scroll)
                    .size_full(),
                ),
            )
            .child(
                div()
                    .h(px(110.))
                    .flex_none()
                    .overflow_hidden()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(c::LINE))
                    .font_family("Consolas")
                    .text_size(px(12.))
                    .text_color(rgb(c::SUB))
                    .child(styled_preview(&self.preview)),
            )
            .child(
                div()
                    .px_4()
                    .py_1()
                    .border_t_1()
                    .border_color(rgb(c::LINE))
                    .text_size(px(11.))
                    .text_color(rgb(c::SUB))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(hint),
            )
    }
}

impl Focusable for Popup {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// 一覧の日時（今日は時刻、それ以外は月/日）
fn when(ts: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(t) = Local.timestamp_millis_opt(ts).single() else { return String::new() };
    if t.date_naive() == Local::now().date_naive() {
        t.format("%H:%M").to_string()
    } else {
        t.format("%-m/%-d").to_string()
    }
}

/// 検索語に一致する部分（元の文字列のバイト範囲）。1文字ずつ正規化して対応をとる
fn highlights(text: &str, terms: &[String]) -> Vec<(Range<usize>, HighlightStyle)> {
    if terms.is_empty() {
        return vec![];
    }
    let mut norm = String::new();
    let mut map: Vec<Range<usize>> = vec![]; // 正規化後の各バイト → 元の文字の範囲
    for (i, ch) in text.char_indices() {
        let n = normalize(ch.encode_utf8(&mut [0; 4]));
        for _ in 0..n.len() {
            map.push(i..i + ch.len_utf8());
        }
        norm.push_str(&n);
    }
    let mut hit = vec![false; text.len()];
    for t in terms {
        for (p, _) in norm.match_indices(t.as_str()) {
            for k in p..p + t.len() {
                for b in map[k].clone() {
                    hit[b] = true;
                }
            }
        }
    }
    let style = HighlightStyle { background_color: Some(rgb(c::MARK).into()), ..Default::default() };
    let mut out = vec![];
    let mut start = None;
    for i in 0..=text.len() {
        let on = i < text.len() && hit[i];
        match (on, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s..i, style));
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// プレビュー用に、見えない文字を記号にする（改行 ↵、タブ →、行末の空白 ·、全角空白 □）
fn visible(t: &str) -> String {
    let mut out = String::new();
    for (i, line) in t.chars().take(1500).collect::<String>().split('\n').enumerate() {
        if i > 0 {
            out.push_str("↵\n");
        }
        let line = line.trim_end_matches('\r');
        let body = line.trim_end_matches(' ');
        for ch in body.chars() {
            match ch {
                '\t' => out.push('→'),
                '　' => out.push('□'),
                _ => out.push(ch),
            }
        }
        for _ in 0..line.len() - body.len() {
            out.push('·');
        }
    }
    out
}

fn styled_preview(s: &str) -> StyledText {
    let style = HighlightStyle { color: Some(rgb(c::MARKER).into()), ..Default::default() };
    let hl = s
        .char_indices()
        .filter(|(_, ch)| matches!(ch, '↵' | '→' | '□' | '·'))
        .map(|(i, ch)| (i..i + ch.len_utf8(), style))
        .collect::<Vec<_>>();
    StyledText::new(SharedString::from(s.to_string())).with_highlights(hl)
}

fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("clp-gpui");
    let _ = std::fs::create_dir_all(&dir);
    let db = dir.join("history.db");
    if !db.exists() {
        let _ = std::fs::copy(base.join("clp").join("history.db"), &db);
    }
    dir
}

fn log(s: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(data_dir().join("perf.log")) {
        let _ = writeln!(f, "{} {s}", chrono::Local::now().format("%H:%M:%S"));
    }
}

/// クリップボードを監視して、テキストを履歴に入れる（本家と同じく 120ms ごとに番号を見る）
fn start_monitor(shared: Arc<Shared>) {
    std::thread::spawn(move || {
        let mut last = win::clip_seq();
        loop {
            std::thread::sleep(Duration::from_millis(120));
            let s = win::clip_seq();
            if s == last {
                continue;
            }
            last = s;
            if win::clip_excluded() {
                continue;
            }
            let Ok(text) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) else { continue };
            if text.trim().is_empty() || text.len() > 1024 * 1024 {
                continue;
            }
            let h = fnv(&text);
            if shared.self_hash.compare_exchange(h, 0, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                continue;
            }
            shared.store.lock().unwrap().insert(&text);
        }
    });
}

fn main() {
    let startup = Instant::now();
    let dir = data_dir();
    let store = Store::open(&dir.join("history.db"), 3000, 100).expect("history.db を開けません");
    let shared = Arc::new(Shared { store: Mutex::new(store), self_hash: AtomicU64::new(0) });
    start_monitor(shared.clone());
    let (tx, rx) = futures::channel::mpsc::unbounded();
    let hotkey = win::start_hotkey(tx);

    application().run(move |cx: &mut App| {
        text_input::bind_keys(cx);
        let ctx = Some("Clp");
        cx.bind_keys([
            KeyBinding::new("up", MoveUp, ctx),
            KeyBinding::new("down", MoveDown, ctx),
            KeyBinding::new("ctrl-k", MoveUp, ctx),
            KeyBinding::new("ctrl-j", MoveDown, ctx),
            KeyBinding::new("escape", Dismiss, ctx),
            KeyBinding::new("ctrl-q", Quit, ctx),
        ]);
        let bounds = Bounds::centered(None, size(px(WIN_W), px(WIN_H)), cx);
        let shared = shared.clone();
        let rx = Mutex::new(Some(rx));
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                kind: WindowKind::PopUp,
                show: false,
                focus: false,
                is_movable: false,
                window_background: WindowBackgroundAppearance::Opaque,
                ..Default::default()
            },
            move |window, cx| {
                let rx = rx.lock().unwrap().take().expect("window opened twice");
                cx.new(|cx| Popup::new(shared.clone(), hotkey, startup, rx, window, cx))
            },
        )
        .detach_and_log_err(cx);
        log(&format!("startup {:.0}ms hotkey {hotkey}", startup.elapsed().as_secs_f64() * 1000.));
    });
}
