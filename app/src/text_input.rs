//! A single line text field in our own look. GPUI has no ready made one.
//! Started from GPUI's own `examples/input.rs` (Apache-2.0); added: scrolling of long text, a blinking
//! caret, word and line movement, double and triple click, undo, and a `Changed` event.
//!
//! Typing, dead keys, emoji and input methods all arrive through `EntityInputHandler`, which macOS calls
//! because `paint` registers it with `window.handle_input`. Only editing keys are actions.

use crate::theme::{ActiveTheme, u};
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, GlobalElementId, InspectorElementId, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Role, ShapedLine, SharedString, Style,
    Subscription, Task, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, point,
    prelude::*, px, relative, size,
};
use std::{ops::Range, time::Duration};
use unicode_segmentation::UnicodeSegmentation;

actions!(
    text_input,
    [
        Backspace, Delete, DeleteWord, DeleteToStart, Left, Right, WordLeft, WordRight, Home, End, SelectLeft,
        SelectRight, SelectWordLeft, SelectWordRight, SelectHome, SelectEnd, SelectAll, Copy, Cut, Paste, Undo, Clear,
    ]
);

const CONTEXT: &str = "TextInput";
const BLINK: Duration = Duration::from_millis(530);

/// Call once at start. The context makes the keys work only while a text field has the focus.
pub fn bind_keys(cx: &mut App) {
    let here = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, here),
        KeyBinding::new("delete", Delete, here),
        KeyBinding::new("alt-backspace", DeleteWord, here),
        KeyBinding::new("cmd-backspace", DeleteToStart, here),
        KeyBinding::new("left", Left, here),
        KeyBinding::new("right", Right, here),
        KeyBinding::new("alt-left", WordLeft, here),
        KeyBinding::new("alt-right", WordRight, here),
        KeyBinding::new("cmd-left", Home, here),
        KeyBinding::new("cmd-right", End, here),
        KeyBinding::new("home", Home, here),
        KeyBinding::new("end", End, here),
        KeyBinding::new("shift-left", SelectLeft, here),
        KeyBinding::new("shift-right", SelectRight, here),
        KeyBinding::new("alt-shift-left", SelectWordLeft, here),
        KeyBinding::new("alt-shift-right", SelectWordRight, here),
        KeyBinding::new("cmd-shift-left", SelectHome, here),
        KeyBinding::new("cmd-shift-right", SelectEnd, here),
        KeyBinding::new("cmd-a", SelectAll, here),
        KeyBinding::new("cmd-c", Copy, here),
        KeyBinding::new("cmd-x", Cut, here),
        KeyBinding::new("cmd-v", Paste, here),
        KeyBinding::new("cmd-z", Undo, here),
        KeyBinding::new("escape", Clear, here),
    ]);
}

pub struct Changed;

pub struct TextInput {
    focus_handle: FocusHandle,
    text: SharedString,
    placeholder: SharedString,
    /// What a screen reader calls it. The placeholder is an example, not a name.
    name: Option<SharedString>,
    selection: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    undo: Vec<(SharedString, Range<usize>)>,
    /// Left edge of the visible part, for text longer than the field.
    scroll: Pixels,
    layout: Option<(ShapedLine, Bounds<Pixels>)>,
    selecting: bool,
    caret_on: bool,
    blink: Option<Task<()>>,
    _focus: [Subscription; 2],
}

impl EventEmitter<Changed> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInput {
    pub fn named(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle().tab_index(0).tab_stop(true);
        let _focus = [
            cx.on_focus(&focus_handle, window, |this, window, cx| this.restart_blink(window, cx)),
            cx.on_blur(&focus_handle, window, |this, _, cx| {
                this.blink = None;
                this.selection = this.cursor()..this.cursor();
                cx.notify();
            }),
        ];
        Self {
            focus_handle,
            text: "".into(),
            placeholder: placeholder.into(),
            name: None,
            selection: 0..0,
            reversed: false,
            marked: None,
            undo: Vec::new(),
            scroll: px(0.),
            layout: None,
            selecting: false,
            caret_on: true,
            blink: None,
            _focus,
        }
    }

    pub fn text(&self) -> &SharedString {
        &self.text
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    pub fn set_text(&mut self, text: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        self.text = text.into();
        self.selection = self.text.len()..self.text.len();
        self.marked = None;
        self.changed(window, cx);
    }

    // The caret blinks with a timer, not an animation, so a focused field costs two redraws a second.
    fn restart_blink(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.caret_on = true;
        cx.notify();
        if !self.focus_handle.is_focused(window) {
            return;
        }
        // Replacing the task drops the old one, which cancels it.
        self.blink = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(BLINK).await;
                let alive = this.update_in(cx, |this, window, cx| {
                    let on = !this.caret_on || !window.is_window_active();
                    if on != this.caret_on {
                        this.caret_on = on;
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        }));
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus_handle);
        self.restart_blink(window, cx);
        cx.emit(Changed);
    }

    // ---- moving

    fn cursor(&self) -> usize {
        if self.reversed { self.selection.start } else { self.selection.end }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selection = offset..offset;
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        self.restart_blink(window, cx);
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.reversed { self.selection.start = offset } else { self.selection.end = offset }
        if self.selection.end < self.selection.start {
            self.reversed = !self.reversed;
            self.selection = self.selection.end..self.selection.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        self.restart_blink(window, cx);
    }

    fn grapheme_before(&self, offset: usize) -> usize {
        self.text[..offset].grapheme_indices(true).next_back().map_or(0, |(ix, _)| ix)
    }

    fn grapheme_after(&self, offset: usize) -> usize {
        self.text[offset..].graphemes(true).next().map_or(self.text.len(), |g| offset + g.len())
    }

    fn word_before(&self, offset: usize) -> usize {
        self.text[..offset].unicode_word_indices().next_back().map_or(0, |(ix, _)| ix)
    }

    fn word_after(&self, offset: usize) -> usize {
        self.text[offset..].unicode_word_indices().next().map_or(self.text.len(), |(ix, word)| offset + ix + word.len())
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let Some((line, bounds)) = &self.layout else { return 0 };
        if self.text.is_empty() { 0 } else { line.closest_index_for_x(position.x - bounds.left() + self.scroll) }
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selection.is_empty() { self.grapheme_before(self.cursor()) } else { self.selection.start };
        self.move_to(to, window, cx);
    }
    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selection.is_empty() { self.grapheme_after(self.cursor()) } else { self.selection.end };
        self.move_to(to, window, cx);
    }
    fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_before(self.cursor()), window, cx);
    }
    fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_after(self.cursor()), window, cx);
    }
    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }
    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.text.len(), window, cx);
    }
    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.grapheme_before(self.cursor()), window, cx);
    }
    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.grapheme_after(self.cursor()), window, cx);
    }
    fn select_word_left(&mut self, _: &SelectWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.word_before(self.cursor()), window, cx);
    }
    fn select_word_right(&mut self, _: &SelectWordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.word_after(self.cursor()), window, cx);
    }
    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, window, cx);
    }
    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.text.len(), window, cx);
    }
    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.selection = 0..0;
        self.reversed = false;
        self.select_to(self.text.len(), window, cx);
    }

    // ---- editing

    fn delete_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            if offset == self.cursor() {
                return;
            }
            self.select_to(offset, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }
    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.grapheme_before(self.cursor()), window, cx);
    }
    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.grapheme_after(self.cursor()), window, cx);
    }
    fn delete_word(&mut self, _: &DeleteWord, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.word_before(self.cursor()), window, cx);
    }
    fn delete_to_start(&mut self, _: &DeleteToStart, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(0, window, cx);
    }
    fn clear(&mut self, _: &Clear, window: &mut Window, cx: &mut Context<Self>) {
        if self.text.is_empty() {
            window.blur(cx);
        } else {
            self.undo.push((self.text.clone(), self.selection.clone()));
            self.set_text("", window, cx);
        }
    }
    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((text, selection)) = self.undo.pop() {
            self.text = text;
            self.selection = selection;
            self.reversed = false;
            self.changed(window, cx);
        }
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selection.clone()].to_string()));
        }
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, window, cx);
        self.delete_to(self.cursor(), window, cx);
    }
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace(['\n', '\r'], " "), window, cx);
        }
    }

    // ---- mouse

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        let at = self.index_at(event.position);
        match event.click_count {
            1 if event.modifiers.shift => self.select_to(at, window, cx),
            1 => self.move_to(at, window, cx),
            2 => {
                let word = self.text.unicode_word_indices().find(|(ix, word)| (*ix..=ix + word.len()).contains(&at));
                let range = word.map_or(at..at, |(ix, word)| ix..ix + word.len());
                self.move_to(range.start, window, cx);
                self.select_to(range.end, window, cx);
            }
            _ => self.select_all(&SelectAll, window, cx),
        }
        self.selecting = event.click_count == 1;
    }
    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && event.pressed_button == Some(MouseButton::Left) {
            self.select_to(self.index_at(event.position), window, cx);
        }
    }
    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    // ---- macOS counts text in UTF-16

    fn from_utf16(&self, target: usize) -> usize {
        let mut utf16 = 0;
        for (ix, ch) in self.text.char_indices() {
            if utf16 >= target {
                return ix;
            }
            utf16 += ch.len_utf16();
        }
        self.text.len()
    }
    fn to_utf16(&self, offset: usize) -> usize {
        self.text[..offset].encode_utf16().count()
    }
    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.from_utf16(range.start)..self.from_utf16(range.end)
    }
    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.to_utf16(range.start)..self.to_utf16(range.end)
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range);
        actual.replace(self.range_to_utf16(&range));
        Some(self.text[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selection), reversed: self.reversed })
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.selection = self.range_from_utf16(&range);
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to_utf16(self.text.len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    /// All typing lands here, and so do paste and every delete.
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Enter arrives here as a new line when nobody else wanted it, and one line cannot hold two.
        let one_line = new.trim_end_matches(['\n', '\r']).replace(['\n', '\r'], " ");
        if one_line.is_empty() && !new.is_empty() {
            return;
        }
        let new = one_line.as_str();
        let range = range
            .map(|range| self.range_from_utf16(&range))
            .or(self.marked.take())
            .unwrap_or(self.selection.clone());
        self.undo.push((self.text.clone(), self.selection.clone()));
        self.text = format!("{}{new}{}", &self.text[..range.start], &self.text[range.end..]).into();
        self.selection = range.start + new.len()..range.start + new.len();
        self.reversed = false;
        self.changed(window, cx);
    }

    /// Text that is still being composed, such as an accent or Japanese input.
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        new_selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.range_from_utf16(&range))
            .or(self.marked.clone())
            .unwrap_or(self.selection.clone());
        self.text = format!("{}{new}{}", &self.text[..range.start], &self.text[range.end..]).into();
        self.marked = (!new.is_empty()).then(|| range.start..range.start + new.len());
        let start = self.to_utf16(range.start);
        let length = new.encode_utf16().count();
        self.selection = new_selection
            .map(|sel| self.range_from_utf16(&(start + sel.start.min(length)..start + sel.end.min(length))))
            .unwrap_or(range.start + new.len()..range.start + new.len());
        self.reversed = false;
        self.changed(window, cx);
    }

    /// Where macOS puts the candidate window and the emoji picker.
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range);
        let (line, _) = self.layout.as_ref()?;
        let x = |ix| bounds.left() + line.x_for_index(ix) - self.scroll;
        Some(Bounds::from_corners(point(x(range.start), bounds.top()), point(x(range.end), bounds.bottom())))
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, bounds, window, cx).into_iter().collect()
    }

    fn character_index_for_point(&mut self, at: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to_utf16(self.index_at(at)))
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("field") // the role below needs an id
            .role(Role::TextInput)
            .aria_label(self.name.clone().unwrap_or_else(|| self.placeholder.clone()))
            .aria_value(self.text.clone())
            .flex_1()
            .min_w_0()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word))
            .on_action(cx.listener(Self::delete_to_start))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::clear))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .line_height(u(20.))
            .child(Line(cx.entity()))
    }
}

/// Lays out and paints the text, the selection and the caret.
struct Line(Entity<TextInput>);

struct Prepared {
    line: ShapedLine,
    quad: Option<PaintQuad>,
    scroll: Pixels,
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Prepared;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepared {
        let theme = *cx.theme();
        let input = self.0.read(cx);
        let style = window.text_style();
        let (text, color) = if input.text.is_empty() {
            (input.placeholder.clone(), theme.text_3)
        } else {
            (input.text.clone(), style.color)
        };
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match &input.marked {
            Some(marked) => [
                TextRun { len: marked.start, ..run.clone() },
                TextRun {
                    len: marked.len(),
                    underline: Some(UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false }),
                    ..run.clone()
                },
                TextRun { len: text.len() - marked.end, ..run },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect(),
            None => vec![run],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window.text_system().shape_line(text, font_size, &runs, None);

        // Scroll just enough to keep the caret inside.
        let caret = if input.text.is_empty() { px(0.) } else { line.x_for_index(input.cursor()) };
        // Never below zero, or a field squeezed to nothing would ask for an empty range.
        let room = (bounds.size.width - px(2.)).max(px(0.));
        let widest = if input.text.is_empty() { px(0.) } else { (line.width() - room).max(px(0.)) };
        let scroll = input.scroll.clamp((caret - room).max(px(0.)), caret.max(px(0.))).min(widest);

        let x = |ix| bounds.left() + line.x_for_index(ix) - scroll;
        let quad = if !input.focus_handle.is_focused(window) {
            None
        } else if !input.selection.is_empty() {
            Some(fill(
                Bounds::from_corners(
                    point(x(input.selection.start), bounds.top()),
                    point(x(input.selection.end), bounds.bottom()),
                ),
                theme.accent.opacity(0.35),
            ))
        } else if input.caret_on {
            let height = font_size * 1.25;
            let top = bounds.top() + (bounds.size.height - height) / 2.;
            Some(fill(Bounds::new(point(bounds.left() + caret - scroll, top), size(px(1.5), height)), theme.accent))
        } else {
            None
        };
        Prepared { line, quad, scroll }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepared: &mut Prepared,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus_handle.clone();
        // This is what makes macOS send text to this field.
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        window.with_content_mask(Some(gpui::ContentMask { bounds, ..Default::default() }), |window| {
            if let Some(quad) = prepared.quad.take() {
                window.paint_quad(quad);
            }
            let origin = point(bounds.left() - prepared.scroll, bounds.top());
            let line_height = window.line_height();
            prepared.line.paint(origin, line_height, TextAlign::Left, None, window, cx).ok();
        });
        let (line, scroll) = (prepared.line.clone(), prepared.scroll);
        self.0.update(cx, |input, _| {
            input.layout = Some((line, bounds));
            input.scroll = scroll;
        });
    }
}
