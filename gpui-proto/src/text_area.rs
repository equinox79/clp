//! 複数行のテキスト入力（定型文の本文用）。text_input.rs をもとに、改行・折り返し・上下移動を足した。
//! IME（日本語入力）の変換中文字列にも対応している。
use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, SharedString, Style, TextRun, UTF16Selection,
    UnderlineStyle, Window, WrappedLine, actions, div, fill, point, prelude::*, px, relative, rgb, rgba, size,
};
use unicode_segmentation::*;

use crate::text_input::InputEvent;

actions!(
    text_area,
    [
        Backspace, Delete, Left, Right, Up, Down, SelectLeft, SelectRight, SelectUp, SelectDown, SelectAll, Home, End,
        DocStart, DocEnd, Newline, Paste, Cut, Copy,
    ]
);

pub fn bind_keys(cx: &mut App) {
    macro_rules! m {
        ($k:literal) => {
            if cfg!(target_os = "macos") { concat!("cmd-", $k) } else { concat!("ctrl-", $k) }
        };
    }
    let ctx = Some("TextArea");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, ctx),
        KeyBinding::new("delete", Delete, ctx),
        KeyBinding::new("left", Left, ctx),
        KeyBinding::new("right", Right, ctx),
        KeyBinding::new("up", Up, ctx),
        KeyBinding::new("down", Down, ctx),
        KeyBinding::new("shift-left", SelectLeft, ctx),
        KeyBinding::new("shift-right", SelectRight, ctx),
        KeyBinding::new("shift-up", SelectUp, ctx),
        KeyBinding::new("shift-down", SelectDown, ctx),
        KeyBinding::new(m!("a"), SelectAll, ctx),
        KeyBinding::new(m!("v"), Paste, ctx),
        KeyBinding::new(m!("c"), Copy, ctx),
        KeyBinding::new(m!("x"), Cut, ctx),
        KeyBinding::new("home", Home, ctx),
        KeyBinding::new("end", End, ctx),
        KeyBinding::new(m!("home"), DocStart, ctx),
        KeyBinding::new(m!("end"), DocEnd, ctx),
        KeyBinding::new("enter", Newline, ctx),
        KeyBinding::new("shift-enter", Newline, ctx),
    ]);
}

pub struct TextArea {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    /// 前回の描画の行（1 要素 = 改行で区切った 1 行。折り返しを含む）と、その先頭の y・文字位置
    lines: Vec<(WrappedLine, Pixels, usize)>,
    line_height: Pixels,
    last_bounds: Option<Bounds<Pixels>>,
    /// 前回の幅（行数＝高さを決めるのに使う）
    last_width: Option<Pixels>,
    is_selecting: bool,
    /// 上下移動で保つ横位置
    goal_x: Option<Pixels>,
}

impl EventEmitter<InputEvent> for TextArea {}

impl TextArea {
    pub fn new(placeholder: &str, content: &str, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: content.to_string().into(),
            placeholder: placeholder.to_string().into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            lines: vec![],
            line_height: px(20.),
            last_bounds: None,
            last_width: None,
            is_selecting: false,
            goal_x: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// 中身を差し替える（Changed は出さない。読み込み用）
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.content = text.replace("\r\n", "\n").into();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.notify();
    }

    /// カーソル位置に文字列を入れる（変数の挿入用）
    pub fn insert(&mut self, s: &str, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        self.replace_text_in_range(None, s, window, cx);
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed { self.selected_range.start } else { self.selected_range.end }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < offset).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).find_map(|(i, _)| (i > offset).then_some(i)).unwrap_or(self.content.len())
    }

    fn position_for(&self, offset: usize) -> Option<Point<Pixels>> {
        pos_in(&self.lines, self.line_height, offset)
    }

    fn index_for(&self, p: Point<Pixels>) -> usize {
        index_in(&self.lines, self.line_height, p)
    }

    fn index_for_mouse(&self, pos: Point<Pixels>) -> usize {
        let Some(b) = self.last_bounds else { return 0 };
        self.index_for(point(pos.x - b.left(), pos.y - b.top()))
    }

    /// 上下に 1 行動いた先の文字位置
    fn vertical(&mut self, dir: f32) -> usize {
        let cur = self.cursor_offset();
        let Some(p) = self.position_for(cur) else { return cur };
        let x = *self.goal_x.get_or_insert(p.x);
        let y = p.y + self.line_height * dir + self.line_height / 2.;
        if y < px(0.) {
            return 0;
        }
        let last_bottom = self.lines.last().map(|(l, y, _)| *y + l.size(self.line_height).height).unwrap_or_default();
        if y >= last_bottom {
            return self.content.len();
        }
        self.index_for(point(x, y))
    }

    fn line_start(&self, offset: usize) -> usize {
        self.content[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0)
    }

    fn line_end(&self, offset: usize) -> usize {
        self.content[offset..].find('\n').map(|i| offset + i).unwrap_or(self.content.len())
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx)
        }
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx)
        }
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(-1.);
        let g = self.goal_x;
        self.move_to(to, window, cx);
        self.goal_x = g;
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(1.);
        let g = self.goal_x;
        self.move_to(to, window, cx);
        self.goal_x = g;
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(-1.);
        self.select_to(to, window, cx);
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        let to = self.vertical(1.);
        self.select_to(to, window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx)
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.move_to(self.line_start(self.cursor_offset()), window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.move_to(self.line_end(self.cursor_offset()), window, cx);
    }

    fn doc_start(&mut self, _: &DocStart, window: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.move_to(0, window, cx);
    }

    fn doc_end(&mut self, _: &DocEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.move_to(self.content.len(), window, cx);
    }

    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_text_in_range(None, "\n", window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            if self.cursor_offset() == prev {
                return;
            }
            self.select_to(prev, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if self.cursor_offset() == next {
                return;
            }
            self.select_to(next, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace("\r\n", "\n").replace('\r', "\n"), window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected_range.clone()].to_string()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected_range.clone()].to_string()));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.is_selecting = true;
        self.goal_x = None;
        window.focus(&self.focus_handle, cx);
        let ix = self.index_for_mouse(event.position);
        if event.modifiers.shift {
            self.select_to(ix, window, cx);
        } else {
            self.move_to(ix, window, cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse(event.position), window, cx);
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8 = 0;
        let mut utf16 = 0;
        for ch in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16 = 0;
        let mut utf8 = 0;
        for ch in self.content.chars() {
            if utf8 >= offset {
                break;
            }
            utf8 += ch.len_utf8();
            utf16 += ch.len_utf16();
        }
        utf16
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(r.start)..self.offset_to_utf16(r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(r.start)..self.offset_from_utf16(r.end)
    }
}

impl EntityInputHandler for TextArea {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected_range), reversed: self.selection_reversed })
    }

    fn set_selected_text_range(&mut self, range_utf16: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.content = (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..]).into();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
        self.goal_x = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.content = (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..]).into();
        self.marked_range = (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        let start16 = self.offset_to_utf16(range.start);
        let len16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|s| self.range_from_utf16(&(start16 + s.start.min(len16)..start16 + s.end.min(len16))))
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        let a = self.position_for(range.start)?;
        let b = self.position_for(range.end).unwrap_or(a);
        let right = if b.y == a.y { b.x } else { a.x + px(1.) };
        Some(Bounds::from_corners(
            point(bounds.left() + a.x, bounds.top() + a.y),
            point(bounds.left() + right, bounds.top() + a.y + self.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let b = self.last_bounds?;
        let ix = self.index_for(point(p.x - b.left(), p.y - b.top()));
        Some(self.offset_to_utf16(ix))
    }
}

type Lines = Vec<(WrappedLine, Pixels, usize)>;

/// 文字位置 → 要素内の座標（行の上端）
fn pos_in(lines: &Lines, lh: Pixels, offset: usize) -> Option<Point<Pixels>> {
    let (line, y, start) = lines.iter().rev().find(|(_, _, s)| *s <= offset)?;
    let local = (offset - start).min(line.len());
    let p = line.position_for_index(local, lh)?;
    Some(point(p.x, *y + p.y))
}

/// 要素内の座標 → 文字位置
fn index_in(lines: &Lines, lh: Pixels, p: Point<Pixels>) -> usize {
    if lines.is_empty() {
        return 0;
    }
    let i = lines.iter().rposition(|(_, y, _)| *y <= p.y).unwrap_or(0);
    let (line, y, start) = &lines[i];
    let local = point(p.x.max(px(0.)), (p.y - *y).max(px(0.)));
    let ix = match line.closest_index_for_position(local, lh) {
        Ok(ix) | Err(ix) => ix,
    };
    start + ix.min(line.len())
}

struct AreaElement {
    input: Entity<TextArea>,
}

struct PrepaintState {
    lines: Vec<(WrappedLine, Pixels, usize)>,
    cursor: Option<PaintQuad>,
    selection: Vec<PaintQuad>,
    placeholder: bool,
}

/// 文字列を（改行ごとに）折り返して形を作る。各行の (形, 上端 y, 先頭の文字位置)
fn shape(
    text: &SharedString,
    runs: &[TextRun],
    width: Pixels,
    line_height: Pixels,
    window: &mut Window,
) -> Vec<(WrappedLine, Pixels, usize)> {
    let font_size = window.text_style().font_size.to_pixels(window.rem_size());
    let shaped = window.text_system().shape_text(text.clone(), font_size, runs, Some(width), None).unwrap_or_default();
    let mut out = vec![];
    let (mut y, mut start) = (px(0.), 0);
    for l in shaped {
        let h = l.size(line_height).height;
        let len = l.len();
        out.push((l, y, start));
        y += h;
        start += len + 1;
    }
    out
}

impl Element for AreaElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        // 高さは前回の幅で折り返したときの行数から決める（初回は 1 行あたり 1 行として数える）
        let input = self.input.read(cx);
        let lh = window.line_height();
        let rows = match input.last_width {
            Some(w) => {
                let text = input.content.clone();
                let run = TextRun {
                    len: text.len(),
                    font: window.text_style().font(),
                    color: window.text_style().color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let lines = shape(&text, &[run], w, lh, window);
                lines.last().map(|(l, y, _)| (*y + l.size(lh).height) / lh).unwrap_or(1.)
            }
            None => input.content.split('\n').count() as f32,
        };
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (lh * rows.max(1.)).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> PrepaintState {
        let input = self.input.read(cx);
        let content = input.content.clone();
        let selected = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let style = window.text_style();
        let lh = window.line_height();
        let placeholder = content.is_empty();
        let (text, color) =
            if placeholder { (input.placeholder.clone(), style.color.opacity(0.45)) } else { (content, style.color) };
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match input.marked_range.as_ref().filter(|_| !placeholder) {
            Some(m) => vec![
                TextRun { len: m.start, ..run.clone() },
                TextRun {
                    len: m.end - m.start,
                    underline: Some(UnderlineStyle { color: Some(run.color), thickness: px(1.), wavy: false }),
                    ..run.clone()
                },
                TextRun { len: text.len() - m.end, ..run },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect(),
            None => vec![run],
        };
        let lines = shape(&text, &runs, bounds.size.width, lh, window);
        self.input.update(cx, |i, _| {
            i.line_height = lh;
            i.last_width = Some(bounds.size.width);
        });
        let at = |o: usize| if placeholder { Point::default() } else { pos_in(&lines, lh, o).unwrap_or_default() };
        let cursor_q = selected.is_empty().then(|| {
            let p = at(cursor);
            fill(Bounds::new(point(bounds.left() + p.x, bounds.top() + p.y), size(px(2.), lh)), rgb(0x6cb6ff))
        });
        let mut selection = vec![];
        if !selected.is_empty() {
            // 行ごとに選択範囲の帯を作る
            let (a, b) = (at(selected.start), at(selected.end));
            let mut y = a.y;
            while y <= b.y {
                let x0 = if y == a.y { a.x } else { px(0.) };
                let x1 = if y == b.y { b.x } else { bounds.size.width };
                selection.push(fill(
                    Bounds::from_corners(
                        point(bounds.left() + x0, bounds.top() + y),
                        point(bounds.left() + x1.max(x0 + px(4.)), bounds.top() + y + lh),
                    ),
                    rgba(0x3d7eff60),
                ));
                y += lh;
            }
        }
        PrepaintState { lines, cursor: cursor_q, selection, placeholder }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(&focus_handle, ElementInputHandler::new(bounds, self.input.clone()), cx);
        for q in prepaint.selection.drain(..) {
            window.paint_quad(q);
        }
        let lh = window.line_height();
        for (line, y, _) in &prepaint.lines {
            let _ = line.paint(point(bounds.left(), bounds.top() + *y), lh, gpui::TextAlign::Left, Some(bounds), window, cx);
        }
        if focus_handle.is_focused(window)
            && let Some(c) = prepaint.cursor.take()
        {
            window.paint_quad(c);
        }
        // 行は、クリック位置や上下移動の計算のために TextArea へ渡す（プレースホルダのときは空）
        let lines = std::mem::take(&mut prepaint.lines);
        let placeholder = prepaint.placeholder;
        self.input.update(cx, |i, _| {
            i.last_bounds = Some(bounds);
            i.lines = if placeholder { vec![] } else { lines };
        });
    }
}

impl Render for TextArea {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("TextArea")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::doc_start))
            .on_action(cx.listener(Self::doc_end))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .w_full()
            // 文字のない下の余白をクリックしても入力できるように、枠いっぱいに広げる
            .min_h_full()
            .child(AreaElement { input: cx.entity() })
    }
}

impl Focusable for TextArea {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
