//! 呼び出す窓（履歴 / 画像 / 定型文）。src/main.js と src/style.css の GPUI 版
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, FontWeight, HighlightStyle, Image, ImageFormat,
    KeyDownEvent, ObjectFit, RenderImage, ScrollStrategy, SharedString, StyledText, UniformListScrollHandle, Window,
    WindowAppearance, actions, div, img, prelude::*, px, rgb, uniform_list,
};

use crate::clip::{self, Xform};
use crate::query::Marks;
use crate::config::{self, Config};
use crate::store::{self, Row, fnv, fnv_bytes, normalize};
use crate::text_input::{InputEvent, TextInput};
use crate::theme::{self, Theme};
use crate::{Shared, log, os};

actions!(
    clp,
    [Next, Prev, Choose, PasteTrim, PasteOneLine, PasteUpper, PasteLower, SwitchTab, Pin, Delete, EditSnippets, Close, Quit]
);

/// 設定のキー割り当てを GPUI のキーバインドにする（窓のキー文脈 "Clp"）
pub fn bind_keys(cfg: &Config, cx: &mut App) {
    use gpui::KeyBinding;
    let k = &cfg.keys;
    let ctx = Some("Clp");
    let mut b: Vec<KeyBinding> = vec![KeyBinding::new("ctrl-q", Quit, ctx)];
    macro_rules! add {
        ($list:expr, $act:expr) => {
            for c in &$list {
                if let Some(ks) = config::to_keystroke(c) {
                    // KeyBinding は &'static str を取る。起動時に一度だけ作るので leak してよい
                    let ks: &'static str = Box::leak(ks.into_boxed_str());
                    b.push(KeyBinding::new(ks, $act, ctx));
                }
            }
        };
    }
    add!(k.next, Next);
    add!(k.prev, Prev);
    add!(k.choose, Choose);
    add!(k.paste_trim, PasteTrim);
    add!(k.paste_oneline, PasteOneLine);
    add!(k.paste_upper, PasteUpper);
    add!(k.paste_lower, PasteLower);
    add!(k.switch_tab, SwitchTab);
    add!(k.pin, Pin);
    add!(k.delete, Delete);
    add!(k.edit_snippets, EditSnippets);
    add!(k.close, Close);
    cx.bind_keys(b);
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    History,
    Images,
    Snippets,
}

enum Preview {
    None,
    Text(String),
    /// 画像と、OCR で読み取った文字（なければ空）
    Image(Arc<RenderImage>, String),
}

pub struct Popup {
    shared: Arc<Shared>,
    input: Entity<TextInput>,
    mode: Mode,
    rows: Vec<Row>,
    /// いまの検索の語（正規化済み）。一覧とプレビューで一致箇所を強調するのに使う
    /// 一覧・プレビューで強調する一致
    marks: Marks,
    sel: usize,
    preview: Preview,
    /// 画像タブのサムネイル（id ごとに一度だけデコード）
    thumbs: HashMap<i64, Arc<Image>>,
    /// 差し替えたプレビュー画像。次の描画で GPU から解放する
    to_drop: Vec<Arc<RenderImage>>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    hwnd: isize,
    prev_window: isize,
    os_dark: bool,
    /// ホットキーを受けた時刻（次の描画で、表示までの時間を測る）
    pending: Option<Instant>,
    last_ms: Option<f64>,
}

impl Popup {
    pub fn new(
        shared: Arc<Shared>,
        rx: UnboundedReceiver<(Instant, isize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ph = shared.tr("search.ph");
        let input = cx.new(|cx| TextInput::new(&ph, "", cx));
        cx.subscribe(&input, |this, _, ev, cx| {
            if let InputEvent::Changed = ev {
                this.refresh(cx);
                cx.notify();
            }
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

        // ほかの窓に移ったら隠す（設定でオフにできる）
        cx.observe_window_activation(window, move |this, window, _| {
            if this.shared.cfg().close_on_blur && !window.is_window_active() {
                os::hide(this.hwnd);
            }
        })
        .detach();
        cx.observe_window_appearance(window, |this, window, cx| {
            this.os_dark = is_dark(window.appearance());
            cx.notify();
        })
        .detach();

        let hwnd = os::hwnd_of(window);
        os::round_corners(hwnd);
        let mut p = Self {
            shared,
            input,
            mode: Mode::History,
            rows: vec![],
            marks: Marks::default(),
            sel: 0,
            preview: Preview::None,
            thumbs: HashMap::new(),
            to_drop: vec![],
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            hwnd,
            prev_window: 0,
            os_dark: is_dark(window.appearance()),
            pending: None,
            last_ms: None,
        };
        p.refresh(cx);
        p
    }

    fn query(&self, cx: &App) -> String {
        self.input.read(cx).text().trim().to_string()
    }

    /// 今のタブと検索語で一覧を作り直す
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let q = self.query(cx);
        self.marks = if self.mode == Mode::History {
            crate::query::parse(&q).marks()
        } else {
            Marks { terms: store::terms(&q), re: None }
        };
        self.rows = match self.mode {
            Mode::History => {
                let qq = crate::query::parse(&q);
                let st = self.shared.store.lock().unwrap();
                let mut rows = st.search_with(|p| qq.matches(p));
                // 一致した語が行の先頭から遠いときは、一致箇所が見える位置から表示する
                if !self.marks.is_empty() {
                    for r in &mut rows {
                        if let Some(s) = st.head(r.id).and_then(|h| crate::query::snippet(&h, &self.marks)) {
                            r.preview = s;
                        }
                    }
                }
                rows
            }
            // 画像は、OCR で読み取った文字で検索する
            Mode::Images => self.shared.store.lock().unwrap().search_images(&store::terms(&q)),
            Mode::Snippets => self.shared.snips.lock().unwrap().search(&q),
        };
        if self.mode == Mode::Images {
            for r in &self.rows {
                if !self.thumbs.contains_key(&r.id) {
                    if let Some(png) = r.thumb.as_deref().and_then(decode_data_url) {
                        self.thumbs.insert(r.id, Arc::new(Image::from_bytes(ImageFormat::Png, png)));
                    }
                }
            }
        }
        self.select(0);
    }

    fn select(&mut self, i: usize) {
        self.sel = i.min(self.rows.len().saturating_sub(1));
        self.scroll.scroll_to_item(self.sel, ScrollStrategy::Nearest);
        let new = match self.rows.get(self.sel) {
            None => Preview::None,
            Some(r) => match self.mode {
                // プレビュー欄（約 300×330）の 2 倍まで縮める（高 DPI でもぼやけない大きさ）
                Mode::Images => {
                    let s = self.shared.store.lock().unwrap();
                    let text = focus(&visible(&s.get_ocr(r.id).unwrap_or_default()), &self.marks);
                    s.get_image(r.id)
                        .and_then(|png| clip::render_image(&png, 640, 680))
                        .map(|im| Preview::Image(Arc::new(im), text))
                        .unwrap_or(Preview::None)
                }
                Mode::History => Preview::Text(focus(
                    &self.shared.store.lock().unwrap().get_text(r.id).map(|t| visible(&t)).unwrap_or_default(),
                    &self.marks,
                )),
                Mode::Snippets => Preview::Text(focus(
                    &self.shared.snips.lock().unwrap().get(r.id).map(|s| visible(&s.body)).unwrap_or_default(),
                    &self.marks,
                )),
            },
        };
        if let Preview::Image(old, _) = std::mem::replace(&mut self.preview, new) {
            self.to_drop.push(old);
        }
    }

    fn set_mode(&mut self, m: Mode, cx: &mut Context<Self>) {
        self.mode = m;
        self.refresh(cx);
        cx.notify();
    }

    fn show(&mut self, at: Instant, prev: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.hwnd == 0 {
            return;
        }
        if os::is_shown(self.hwnd, prev) {
            // 表示中にもう一度押したら閉じる
            os::hide(self.hwnd);
            return;
        }
        self.prev_window = prev;
        self.pending = Some(at);
        self.shared.snips.lock().unwrap().reload_if_changed();
        self.mode = Mode::History;
        self.input.update(cx, |i, cx| i.set_text("", cx)); // Changed → refresh
        self.refresh(cx);
        // すりガラスは設定画面で切り替えられるので、出すたびに合わせる
        window.set_background_appearance(if self.shared.cfg().glass {
            gpui::WindowBackgroundAppearance::Blurred
        } else {
            gpui::WindowBackgroundAppearance::Opaque
        });
        let pos = self.shared.cfg().position.clone();
        os::show_at(self.hwnd, &pos, crate::WIN_W, crate::WIN_H);
        window.focus(&self.input.focus_handle(cx), cx);
        window.refresh();
        cx.notify();
    }

    fn hide(&self) {
        os::hide(self.hwnd);
    }

    /// i 番目を貼り付ける（直前のアプリに戻して Ctrl+V を送る）
    fn choose(&mut self, i: usize, x: Xform, cx: &mut Context<Self>) {
        let Some(r) = self.rows.get(i) else { return };
        let id = r.id;
        let sh = &self.shared;
        let ok = match self.mode {
            // Shift+Enter など（文字の整形つきの貼り付け）は、画像ではなく OCR で読み取った文字を貼る
            Mode::Images if x != Xform::None => {
                let Some(text) = sh.store.lock().unwrap().get_ocr(id).map(|t| clip::transform(&t, x)) else { return };
                if text.is_empty() {
                    return;
                }
                sh.self_hash.store(fnv(&text), Ordering::SeqCst);
                clip::set_text(&text)
            }
            Mode::Images => {
                let png = {
                    let mut s = sh.store.lock().unwrap();
                    s.touch_image(id);
                    s.get_image(id)
                };
                let Some((w, h, rgba)) = png.as_deref().and_then(clip::decode_png) else { return };
                sh.self_hash.store(fnv_bytes(&rgba), Ordering::SeqCst);
                clip::set_image(w, h, rgba)
            }
            Mode::History | Mode::Snippets => {
                let text = if self.mode == Mode::Snippets {
                    let clipboard = clip::get_text().unwrap_or_default();
                    sh.snips.lock().unwrap().get(id).map(|s| crate::snippets::expand(&s.body, &clipboard))
                } else {
                    let mut s = sh.store.lock().unwrap();
                    s.touch(id);
                    s.get_text(id)
                };
                let Some(text) = text.map(|t| clip::transform(&t, x)) else { return };
                if text.is_empty() {
                    return;
                }
                sh.self_hash.store(fnv(&text), Ordering::SeqCst);
                clip::set_text(&text)
            }
        };
        if !ok {
            return;
        }
        self.hide();
        let prev = self.prev_window;
        std::thread::spawn(move || {
            os::restore_foreground(prev, Duration::from_millis(400));
            std::thread::sleep(Duration::from_millis(15));
            os::send_paste();
        });
        cx.notify();
    }

    fn toggle_pin(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.rows.get(self.sel).map(|r| r.id) else { return };
        match self.mode {
            Mode::History => self.shared.store.lock().unwrap().toggle_pin(id),
            Mode::Images => self.shared.store.lock().unwrap().toggle_pin_image(id),
            Mode::Snippets => return,
        }
        self.refresh(cx);
        if let Some(i) = self.rows.iter().position(|r| r.id == id) {
            self.select(i);
        }
        cx.notify();
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.rows.get(self.sel).map(|r| r.id) else { return };
        let at = self.sel;
        match self.mode {
            Mode::History => self.shared.store.lock().unwrap().delete(id),
            Mode::Images => {
                self.shared.store.lock().unwrap().delete_image(id);
                self.thumbs.remove(&id);
            }
            Mode::Snippets => return,
        }
        self.refresh(cx);
        self.select(at);
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.input.read(cx).text().is_empty() {
            self.hide();
        } else {
            self.input.update(cx, |i, cx| i.set_text("", cx));
        }
    }

    /// 修飾キー + 数字で上から1〜10番目を即貼り付け。定型文タブで検索欄が空なら数字だけでも
    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let Some(d) = k.key.parse::<usize>().ok().filter(|_| k.key.len() == 1) else { return };
        let m = &k.modifiers;
        let keys = self.shared.cfg().keys.clone();
        let quick = match keys.quick_mod.as_str() {
            "Ctrl" => m.control && !m.alt && !m.shift && !m.platform,
            "Shift" => m.shift && !m.control && !m.alt && !m.platform,
            "Super" => m.platform && !m.control && !m.alt && !m.shift,
            _ => m.alt && !m.control && !m.shift && !m.platform,
        };
        let bare = !m.modified()
            && keys.bare_digits
            && self.mode == Mode::Snippets
            && self.input.read(cx).text().is_empty();
        if quick || bare {
            window.prevent_default();
            cx.stop_propagation();
            self.choose((d + 9) % 10, Xform::None, cx);
        }
    }

    fn theme(&self) -> Theme {
        theme::get(&self.shared.cfg().theme, self.os_dark)
    }

    fn render_row(&self, ix: usize, marks: &Marks, t: &Theme, fs: f32) -> gpui::Stateful<gpui::Div> {
        let r = &self.rows[ix];
        let no = if self.mode == Mode::Snippets && ix < 10 { format!("{}", (ix + 1) % 10) } else { String::new() };
        let mark = HighlightStyle { background_color: Some(rgb(t.mark).into()), ..Default::default() };
        let hl = |s: &str| StyledText::new(SharedString::from(s.to_string())).with_highlights(highlights(s, marks, mark));
        let row_h = if self.mode == Mode::Images { 48. } else { (fs * 1.4 + 10.).round() };
        div()
            .id(("row", ix))
            .h(px(row_h))
            .px(px(14.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .when(ix == self.sel, |d| d.bg(rgb(t.sel)))
            .on_click(cx_click(ix))
            .child(div().w(px(14.)).flex_none().text_size(px(11.)).text_color(rgb(t.sub)).child(no))
            .child(div().w(px(14.)).flex_none().text_size(px(11.)).child(if r.pinned { "📌" } else { "" }))
            .when_some(self.thumbs.get(&r.id).cloned().filter(|_| self.mode == Mode::Images), |d, im| {
                d.child(
                    div()
                        .flex_none()
                        .w(px(64.))
                        .h(px(40.))
                        .rounded(px(4.))
                        .overflow_hidden()
                        .bg(theme::alpha(t.fg, 0.06))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(img(im).max_w(px(64.)).max_h(px(40.)).object_fit(ObjectFit::Contain)),
                )
            })
            .when(!r.label.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .max_w(px(220.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(hl(&r.label)),
                )
            })
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(hl(&r.preview)))
            .child(div().flex_none().text_size(px(11.)).text_color(rgb(t.sub)).child(when(r.ts)))
    }

    fn hint(&self) -> String {
        let k = &self.shared.cfg().keys.clone();
        let first = |v: &Vec<String>| v.first().map(|s| config::label(s)).unwrap_or_default();
        let quick = format!("{}+{}", config::label(&k.quick_mod), self.shared.tr("hint.digit"));
        let mut s = self.shared.tr("hint");
        for (name, val) in [
            ("choose", first(&k.choose)),
            ("tab", first(&k.switch_tab)),
            ("quick", quick),
            ("pin", first(&k.pin)),
            ("delete", first(&k.delete)),
            ("trim", first(&k.paste_trim)),
            ("close", first(&k.close)),
        ] {
            s = s.replace(&format!("{{{name}}}"), &val);
        }
        s
    }
}

/// 一覧の行のクリック（その行を貼り付け）。processor の中では cx.listener が使えないので、
/// 行の id をイベントで窓に渡す代わりに、グローバルな関数経由で処理する
fn cx_click(ix: usize) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        if let Some(Some(p)) = window.root::<Popup>() {
            p.update(cx, |p, cx| p.choose(ix, Xform::None, cx));
        }
    }
}

impl Render for Popup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for im in self.to_drop.drain(..) {
            let _ = window.drop_image(im);
        }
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
        let t = self.theme();
        let cfg = self.shared.cfg().clone();
        let fs = cfg.font_size.clamp(10, 28) as f32;
        // すりガラスのときは背景を半透明にして、OS のぼかしを透かす
        let op = if cfg.glass { (100 - cfg.glass_transparency.min(80)) as f32 / 100. } else { 1. };
        let marks = self.marks.clone();
        let count = self.rows.len();
        let tab = |id: &'static str, key: &str, m: Mode, cx: &mut Context<Self>| {
            let on = self.mode == m;
            div()
                .id(id)
                .px(px(9.))
                .py(px(2.))
                .rounded(px(10.))
                .cursor_pointer()
                .when(on, |d| d.bg(rgb(t.accent)).text_color(rgb(t.accent_fg)))
                .when(!on, |d| d.text_color(rgb(t.sub)))
                .child(self.shared.tr(key))
                .on_click(cx.listener(move |this, _, _, cx| this.set_mode(m, cx)))
        };
        let tabs = div()
            .flex()
            .flex_row()
            .gap(px(2.))
            .text_size(px(12.))
            .child(tab("t-history", "tab.history", Mode::History, cx))
            .child(tab("t-images", "tab.images", Mode::Images, cx))
            .child(tab("t-snippets", "tab.snippets", Mode::Snippets, cx));
        // 窓を動かすつまみ（2 列 x 3 段の点）。OS にはタイトルバーとして見せる
        let dot = || div().size(px(3.)).rounded_full().bg(gpui::Rgba::from(rgb(t.sub)).opacity(0.6));
        let col = || div().flex().flex_col().gap(px(3.)).child(dot()).child(dot()).child(dot());
        let grip = div()
            .id("grip")
            .flex_none()
            .flex()
            .flex_row()
            .gap(px(3.))
            .px(px(4.))
            .py(px(4.))
            .rounded(px(4.))
            .hover(|d| d.bg(gpui::Rgba::from(rgb(t.sub)).opacity(0.15)))
            .window_control_area(gpui::WindowControlArea::Drag)
            .child(col())
            .child(col());
        let head = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .pl(px(6.))
            .pr(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(rgb(t.line))
            .child(grip)
            .child(self.input.clone())
            .when(self.shared.paused.load(Ordering::SeqCst), |d| {
                d.child(div().flex_none().text_size(px(11.)).text_color(rgb(t.accent)).child(self.shared.tr("paused")))
            })
            .child(tabs);

        let empty_key = match self.mode {
            Mode::History => "empty.history",
            Mode::Images => "empty.images",
            Mode::Snippets => "empty.snippets",
        };
        let list = if count == 0 {
            let msg = self.shared.tr(empty_key).replace(
                "{key}",
                &cfg.keys.edit_snippets.first().map(|s| config::label(s)).unwrap_or_default(),
            );
            div().size_full().p(px(24.)).flex().justify_center().text_color(rgb(t.sub)).child(msg).into_any_element()
        } else {
            uniform_list(
                "rows",
                count,
                cx.processor(move |this, range: Range<usize>, _, _| {
                    range.map(|ix| this.render_row(ix, &marks, &t, fs)).collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .size_full()
            .into_any_element()
        };

        let preview = div()
            .overflow_hidden()
            .font_family(theme::MONO_FONT)
            .text_size(px(12.))
            .text_color(rgb(t.sub));
        let preview = match &self.preview {
            Preview::None => preview,
            Preview::Text(s) => preview.px(px(14.)).py(px(8.)).child(styled_preview(s, t.accent, &self.marks, t.mark)),
            Preview::Image(im, text) => preview
                .p(px(8.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .bg(theme::alpha(t.fg, 0.03))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(img(im.clone()).max_w_full().max_h_full().object_fit(ObjectFit::Contain)),
                )
                // 読み取った文字（先頭の数行）。Shift+Enter で、この文字を貼り付けられる
                .when(!text.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .max_h(px(70.))
                            .overflow_hidden()
                            .pt(px(6.))
                            .border_t_1()
                            .border_color(rgb(t.line))
                            .text_size(px(12.))
                            .child(styled_preview(text, t.accent, &self.marks, t.mark)),
                    )
                }),
        };

        let body = if self.mode == Mode::Images {
            // 画像タブ: 左に一覧、右に大きなプレビュー
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_row()
                .child(div().w(px(330.)).flex_none().h_full().child(list))
                .child(preview.flex_1().h_full().border_l_1().border_color(rgb(t.line)))
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(div().flex_1().min_h_0().child(list))
                .child(preview.h(px(92.)).flex_none().border_t_1().border_color(rgb(t.line)))
        };

        let perf = format!(
            "{}  ·  {}",
            config::label(&self.shared.hotkey.lock().unwrap()),
            self.last_ms.map(|m| format!("{m:.0}ms")).unwrap_or("–".into())
        );
        div()
            .key_context("Clp")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::on_key))
            .on_action(cx.listener(|this, _: &Next, _, cx| {
                this.select((this.sel + 1).min(this.rows.len().saturating_sub(1)));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Prev, _, cx| {
                this.select(this.sel.saturating_sub(1));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Choose, _, cx| this.choose(this.sel, Xform::None, cx)))
            .on_action(cx.listener(|this, _: &PasteTrim, _, cx| this.choose(this.sel, Xform::Trim, cx)))
            .on_action(cx.listener(|this, _: &PasteOneLine, _, cx| this.choose(this.sel, Xform::OneLine, cx)))
            .on_action(cx.listener(|this, _: &PasteUpper, _, cx| this.choose(this.sel, Xform::Upper, cx)))
            .on_action(cx.listener(|this, _: &PasteLower, _, cx| this.choose(this.sel, Xform::Lower, cx)))
            .on_action(cx.listener(|this, _: &SwitchTab, _, cx| {
                let m = match this.mode {
                    Mode::History => Mode::Images,
                    Mode::Images => Mode::Snippets,
                    Mode::Snippets => Mode::History,
                };
                this.set_mode(m, cx);
            }))
            .on_action(cx.listener(|this, _: &Pin, _, cx| this.toggle_pin(cx)))
            .on_action(cx.listener(|this, _: &Delete, _, cx| this.delete(cx)))
            .on_action(cx.listener(|this, _: &EditSnippets, _, _| {
                if this.mode == Mode::Snippets {
                    os::open_text(&this.shared.snips.lock().unwrap().path);
                }
            }))
            .on_action(cx.listener(|this, _: &Close, _, cx| this.close(cx)))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::alpha(t.bg, op))
            .text_color(rgb(t.fg))
            .text_size(px(fs))
            .font_family(theme::UI_FONT)
            .child(head)
            .child(body)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(4.))
                    .border_t_1()
                    .border_color(rgb(t.line))
                    .text_size(px(11.))
                    .text_color(rgb(t.sub))
                    .whitespace_nowrap()
                    .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(self.hint()))
                    .child(div().flex_none().opacity(0.6).child(perf)),
            )
    }
}

impl Focusable for Popup {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn is_dark(a: WindowAppearance) -> bool {
    matches!(a, WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

fn decode_data_url(s: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let b64 = s.split_once(',')?.1;
    base64::engine::general_purpose::STANDARD.decode(b64).ok()
}

/// 一覧の日時（今日は時刻、それ以外は月/日）
fn when(ts: i64) -> String {
    use chrono::{Local, TimeZone};
    if ts == 0 {
        return String::new();
    }
    let Some(t) = Local.timestamp_millis_opt(ts).single() else { return String::new() };
    if t.date_naive() == Local::now().date_naive() {
        t.format("%H:%M").to_string()
    } else {
        t.format("%-m/%-d").to_string()
    }
}

/// 検索語に一致する部分（元の文字列のバイト範囲）。1文字ずつ正規化して対応をとる
fn highlights(text: &str, marks: &Marks, style: HighlightStyle) -> Vec<(Range<usize>, HighlightStyle)> {
    if marks.is_empty() {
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
    for r in marks.ranges(&norm) {
        for k in r {
            for b in map[k].clone() {
                hit[b] = true;
            }
        }
    }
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

/// プレビュー用に、見えない文字を記号にする（src/main.js の visible と同じ記号）
fn visible(t: &str) -> String {
    let t: String = t.chars().take(3000).collect();
    let mut out = String::new();
    for (i, line) in t.split('\n').enumerate() {
        if i > 0 {
            out.push_str("↵\n");
        }
        let (line, cr) = match line.strip_suffix('\r') {
            Some(l) => (l, true),
            None => (line, false),
        };
        let body = line.trim_end_matches(' ');
        for ch in body.chars() {
            let n = ch as u32;
            match ch {
                '\t' => out.push_str("→\t"),
                '\u{3000}' => out.push('□'),
                '\u{a0}' => out.push('⍽'),
                '\u{200b}'..='\u{200d}' | '\u{feff}' | '\u{2060}' => out.push('·'),
                _ if n < 0x20 => out.push(char::from_u32(0x2400 + n).unwrap_or('?')),
                '\u{7f}' => out.push('␡'),
                _ => out.push(ch),
            }
        }
        for _ in 0..(line.len() - body.len()).min(20) {
            out.push('·');
        }
        if cr {
            out.push('␍');
        }
    }
    out
}

/// プレビューが長い文章の途中の一致を見せられるよう、一致箇所の少し手前から表示する（先頭付近なら、そのまま）
fn focus(vis: &str, marks: &Marks) -> String {
    const LEAD: usize = 25; // 一致の手前に残す文字数
    const NEAR: usize = 50; // 先頭からこの文字数以内の一致は、切らずにそのまま見せる
    let dummy = HighlightStyle::default();
    let Some((r, _)) = highlights(vis, marks, dummy).into_iter().next() else { return vis.to_string() };
    let at = vis[..r.start].chars().count();
    if at <= NEAR {
        return vis.to_string();
    }
    let rest: String = vis.chars().skip(at - LEAD).collect();
    format!("…{rest}")
}

fn styled_preview(s: &str, accent: u32, marks: &Marks, mark: u32) -> StyledText {
    let mut color = rgb(accent);
    color.a = 0.75;
    let style = HighlightStyle { color: Some(color.into()), ..Default::default() };
    let mark = HighlightStyle { background_color: Some(rgb(mark).into()), ..Default::default() };
    // 検索語の一致を先に取り、その上に重なる見えない文字の記号は、一致の強調を優先する
    let hits = highlights(s, marks, mark);
    let overlaps = |a: &Range<usize>| hits.iter().any(|(h, _)| a.start < h.end && h.start < a.end);
    let mut hl: Vec<(Range<usize>, HighlightStyle)> = s
        .char_indices()
        .filter(|(_, ch)| matches!(ch, '↵' | '→' | '□' | '·' | '⍽' | '␍' | '␡') || ('\u{2400}'..='\u{241f}').contains(ch))
        .map(|(i, ch)| (i..i + ch.len_utf8(), style))
        .filter(|(r, _)| !overlaps(r))
        .collect();
    hl.extend(hits.iter().cloned());
    hl.sort_by_key(|(r, _)| r.start);
    StyledText::new(SharedString::from(s.to_string())).with_highlights(hl)
}

#[cfg(test)]
mod focus_tests {
    use super::*;

    #[test]
    fn focus_follows_match() {
        let terms = words(&["確認"]);
        let long = format!("{}確認{}", "あ".repeat(80), "い".repeat(40));
        let f = focus(&long, &terms);
        assert!(f.starts_with('…') && f.contains("確認") && f.chars().count() < 80);
        // 先頭付近の一致、語なし、一致なしは、そのまま
        assert_eq!(focus("確認 してください", &terms), "確認 してください");
        assert_eq!(focus(&long, &Marks::default()), long);
        assert_eq!(focus("abc", &terms), "abc");
    }

    #[test]
    fn highlights_cover_terms() {
        let r = highlights("ＦＯＯ bar foo", &words(&["foo"]), HighlightStyle::default());
        assert_eq!(r.len(), 2);
    }

    fn words(w: &[&str]) -> Marks {
        Marks { terms: w.iter().map(|s| s.to_string()).collect(), re: None }
    }

    fn regex(q: &str) -> Marks {
        crate::query::parse(q).marks()
    }

    /// 強調された部分の文字
    fn marked(text: &str, m: &Marks) -> Vec<String> {
        highlights(text, m, HighlightStyle::default()).into_iter().map(|(r, _)| text[r].to_string()).collect()
    }

    #[test]
    fn highlights_cover_regex() {
        // 正規化した本文（全角→半角・カタカナ→ひらがな）で一致を探し、元の文字に色を付ける
        assert_eq!(marked("注文 ＡＢ-１２３ と AB-45", &regex(r"re:ab-\d+")), ["ＡＢ-１２３", "AB-45"]);
        assert_eq!(marked("カタカナとかたかな", &regex("re:かた")), ["カタ", "かた"]);
        // 語と正規表現の両方
        assert_eq!(marked("foo 2026-12-18 bar", &regex(r"foo re:\d{4}-\d\d-\d\d")), ["foo", "2026-12-18"]);
        // 長さ 0 の一致は色を付けない。書き方が不正な正規表現も同じ
        assert!(marked("abc", &regex("re:^")).is_empty());
        assert!(marked("abc", &regex("re:x*")).is_empty());
        assert!(marked("a(b", &regex("re:(")).is_empty());
    }

    #[test]
    fn focus_follows_regex() {
        let long = format!("{}No.4567{}", "あ".repeat(80), "い".repeat(40));
        let f = focus(&long, &regex(r"re:no\.\d+"));
        assert!(f.starts_with('…') && f.contains("No.4567"));
    }
}
