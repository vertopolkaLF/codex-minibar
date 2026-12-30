//! Single-line text input for the GPUI windows.
//!
//! Adapted from GPUI's `input` example: platform IME through
//! [`EntityInputHandler`], grapheme-aware editing, selection, clipboard,
//! horizontal scrolling to keep the caret visible, and an optional
//! password mask. The box around the text (fill, focus underline) is drawn
//! by `kit::text_field`; this entity only owns the editable line.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, Hsla,
    KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad,
    Pixels, Point, ShapedLine, SharedString, Style, Subscription, TextRun, UTF16Selection,
    UnderlineStyle, Window, actions, div, fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

actions!(
    settings_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        SelectHome,
        SelectEnd,
        Paste,
        Cut,
        Copy,
        Submit,
    ]
);

const CONTEXT: &str = "SettingsInput";
const MASK: char = '\u{2022}';

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some(CONTEXT)),
        KeyBinding::new("delete", Delete, Some(CONTEXT)),
        KeyBinding::new("left", Left, Some(CONTEXT)),
        KeyBinding::new("right", Right, Some(CONTEXT)),
        KeyBinding::new("shift-left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("shift-right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("ctrl-a", SelectAll, Some(CONTEXT)),
        KeyBinding::new("ctrl-v", Paste, Some(CONTEXT)),
        KeyBinding::new("shift-insert", Paste, Some(CONTEXT)),
        KeyBinding::new("ctrl-c", Copy, Some(CONTEXT)),
        KeyBinding::new("ctrl-insert", Copy, Some(CONTEXT)),
        KeyBinding::new("ctrl-x", Cut, Some(CONTEXT)),
        KeyBinding::new("home", Home, Some(CONTEXT)),
        KeyBinding::new("end", End, Some(CONTEXT)),
        KeyBinding::new("shift-home", SelectHome, Some(CONTEXT)),
        KeyBinding::new("shift-end", SelectEnd, Some(CONTEXT)),
        KeyBinding::new("enter", Submit, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputEvent {
    /// The text changed by typing, pasting or IME composition.
    Changed,
    /// Enter was pressed.
    Submit,
    /// Focus left the field.
    Blur,
}

#[derive(Clone, Copy)]
pub(crate) struct InputColors {
    pub(crate) text: Hsla,
    pub(crate) placeholder: Hsla,
    pub(crate) caret: Hsla,
    pub(crate) selection: Hsla,
}

impl Default for InputColors {
    fn default() -> Self {
        Self {
            text: gpui::white(),
            placeholder: gpui::white().opacity(0.5),
            caret: gpui::white(),
            selection: gpui::blue().opacity(0.4),
        }
    }
}

/// Tracks the last applied value separately from in-progress edits.
#[derive(Default)]
struct InputSync {
    external: Option<String>,
    dirty: bool,
}

impl InputSync {
    fn adopt(&mut self, value: &str, focused: bool) -> bool {
        if self.external.as_deref() == Some(value) || (self.dirty && focused) {
            return false;
        }
        self.external = Some(value.to_owned());
        self.dirty = false;
        true
    }

    /// Enter may normalize back to the original value. Force a fresh
    /// comparison on the next frame, even while focus remains here.
    fn commit(&mut self) -> bool {
        if !self.dirty {
            return false;
        }
        *self = Self::default();
        true
    }
}

pub(crate) struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    pub(crate) placeholder: SharedString,
    pub(crate) password: bool,
    pub(crate) disabled: bool,
    /// Edits whose resulting text fails this check are dropped.
    pub(crate) accept: Option<fn(&str) -> bool>,
    pub(crate) colors: InputColors,
    sync: InputSync,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    scroll_x: Pixels,
    is_selecting: bool,
    _blur: Option<Subscription>,
}

impl EventEmitter<InputEvent> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInput {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let blur = cx.on_focus_out(&focus_handle, window, |this, _, _, cx| {
            this.selected_range = this.cursor_offset()..this.cursor_offset();
            this.scroll_x = px(0.0);
            cx.emit(InputEvent::Blur);
            cx.notify();
        });
        Self {
            focus_handle,
            content: SharedString::default(),
            placeholder: SharedString::default(),
            password: false,
            disabled: false,
            accept: None,
            colors: InputColors::default(),
            sync: InputSync::default(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            scroll_x: px(0.0),
            is_selecting: false,
            _blur: Some(blur),
        }
    }

    pub(crate) fn text(&self) -> String {
        self.content.to_string()
    }

    pub(crate) fn is_focused(&self, window: &Window) -> bool {
        self.focus_handle.is_focused(window)
    }

    /// Replace the text, keeping the caret at the end.
    pub(crate) fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let text: String = text.into();
        self.content = text.into();
        self.sync.dirty = false;
        self.last_layout = None;
        let end = self.content.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.notify();
    }

    /// Adopt a value stored elsewhere unless the user is editing this field.
    pub(crate) fn sync_external(&mut self, value: &str, window: &Window, cx: &mut Context<Self>) {
        let focused = self.is_focused(window);
        if self.sync.adopt(value, focused) && self.content.as_str() != value {
            self.set_text(value, cx);
        }
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx)
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), cx);
        } else {
            self.move_to(self.selected_range.end, cx)
        }
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.content.len(), cx)
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(InputEvent::Submit);
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        window.focus(&self.focus_handle, cx);
        self.is_selecting = true;
        if event.click_count >= 2 {
            self.move_to(0, cx);
            self.select_to(self.content.len(), cx);
            return;
        }
        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text, window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        // Never put a masked secret on the clipboard.
        if !self.password && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled || self.password || self.selected_range.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(
            self.content[self.selected_range.clone()].to_string(),
        ));
        self.replace_text_in_range(None, "", window, cx)
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    /// Text actually painted: the content, or bullets for a password.
    fn display_text(&self) -> SharedString {
        if self.password {
            MASK.to_string().repeat(self.content.chars().count()).into()
        } else {
            self.content.clone()
        }
    }

    fn content_to_display(&self, offset: usize) -> usize {
        if self.password {
            self.content[..offset.min(self.content.len())]
                .chars()
                .count()
                * MASK.len_utf8()
        } else {
            offset
        }
    }

    fn display_to_content(&self, offset: usize) -> usize {
        if self.password {
            let chars = offset / MASK.len_utf8();
            self.content
                .char_indices()
                .nth(chars)
                .map_or(self.content.len(), |(index, _)| index)
        } else {
            offset
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        if self.content.is_empty() {
            return 0;
        }
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref())
        else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        self.display_to_content(
            line.closest_index_for_x(position.x - bounds.left() + self.scroll_x),
        )
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        cx.notify()
    }

    fn offset_from_utf16(text: &str, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in text.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        Self::utf16_selection(&self.content, 0, range_utf16)
    }

    /// IME selection offsets are relative to the composition, even when
    /// the text preceding it has a different UTF-8/UTF-16 width.
    fn utf16_selection(text: &str, start: usize, range: &Range<usize>) -> Range<usize> {
        let from = Self::offset_from_utf16(text, range.start);
        let to = Self::offset_from_utf16(text, range.end);
        start + from.min(to)..start + from.max(to)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let new_text = new_text.replace(['\r', '\n'], "");
        let content =
            self.content[0..range.start].to_owned() + &new_text + &self.content[range.end..];
        if self.accept.is_some_and(|accept| !accept(&content)) {
            return;
        }
        self.content = content.into();
        self.sync.dirty = true;
        self.last_layout = None;
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        let content =
            self.content[0..range.start].to_owned() + new_text + &self.content[range.end..];
        if self.accept.is_some_and(|accept| !accept(&content)) {
            return;
        }
        self.content = content.into();
        self.sync.dirty = true;
        self.last_layout = None;
        self.marked_range =
            (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|selection| Self::utf16_selection(new_text, range.start, selection))
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let left = bounds.left() - self.scroll_x;
        Some(Bounds::from_corners(
            point(
                left + last_layout.x_for_index(self.content_to_display(range.start)),
                bounds.top(),
            ),
            point(
                left + last_layout.x_for_index(self.content_to_display(range.end)),
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;
        let index = last_layout.index_for_x(line_point.x + self.scroll_x)?;
        Some(self.offset_to_utf16(self.display_to_content(index)))
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    scroll_x: Pixels,
}

impl Element for TextElement {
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
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = input.display_text();
        let selected_range = input.content_to_display(input.selected_range.start)
            ..input.content_to_display(input.selected_range.end);
        let cursor = input.content_to_display(input.cursor_offset());
        let colors = input.colors;
        let style = window.text_style();
        let (display_text, text_color) = if content.is_empty() {
            (input.placeholder.clone(), colors.placeholder)
        } else {
            (content, colors.text)
        };
        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match input.marked_range.as_ref().filter(|_| !input.password) {
            Some(marked_range) if !input.content.is_empty() => vec![
                TextRun {
                    len: marked_range.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked_range.end - marked_range.start,
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: display_text.len() - marked_range.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect(),
            _ => vec![run],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        // Keep the caret inside the visible box.
        let width = bounds.size.width;
        let cursor_x = if input.content.is_empty() {
            px(0.0)
        } else {
            line.x_for_index(cursor)
        };
        let mut scroll_x = input.scroll_x;
        if cursor_x - scroll_x > width - px(2.0) {
            scroll_x = cursor_x - width + px(2.0);
        }
        if cursor_x < scroll_x {
            scroll_x = cursor_x;
        }
        let overflow = (line.width - width + px(2.0)).max(px(0.0));
        scroll_x = scroll_x.clamp(px(0.0), overflow);
        let left = bounds.left() - scroll_x;

        let (selection, cursor) = if selected_range.is_empty() || input.content.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(left + cursor_x, bounds.top() + px(1.0)),
                        size(px(1.0), bounds.size.height - px(2.0)),
                    ),
                    colors.caret,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(left + line.x_for_index(selected_range.start), bounds.top()),
                        point(left + line.x_for_index(selected_range.end), bounds.bottom()),
                    ),
                    colors.selection,
                )),
                None,
            )
        };
        PrepaintState {
            line: Some(line),
            cursor,
            selection,
            scroll_x,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        let scroll_x = prepaint.scroll_x;
        let line = prepaint.line.take().expect("text input line is shaped");
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(selection) = prepaint.selection.take() {
                window.paint_quad(selection)
            }
            let _ = line.paint(
                point(bounds.left() - scroll_x, bounds.top()),
                window.line_height(),
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            );
            if focus_handle.is_focused(window)
                && let Some(cursor) = prepaint.cursor.take()
            {
                window.paint_quad(cursor);
            }
        });
        self.input.update(cx, |input, _cx| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll_x = scroll_x;
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .w_full()
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle(cx))
            .cursor(if self.disabled {
                CursorStyle::Arrow
            } else {
                CursorStyle::IBeam
            })
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::submit))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(TextElement { input: cx.entity() })
    }
}

type CommitHandler<V> =
    std::rc::Rc<dyn Fn(&mut V, String, InputEvent, &mut Window, &mut Context<V>)>;

/// A window's persistent text inputs, keyed by field id.
pub(crate) struct Inputs<V: 'static> {
    entities: std::collections::HashMap<SharedString, Entity<TextInput>>,
    commits: std::collections::HashMap<SharedString, CommitHandler<V>>,
    subscriptions: std::collections::HashMap<SharedString, Subscription>,
}

impl<V: 'static> Default for Inputs<V> {
    fn default() -> Self {
        Self {
            entities: Default::default(),
            commits: Default::default(),
            subscriptions: Default::default(),
        }
    }
}

/// A window view that owns an [`Inputs`] registry.
pub(crate) trait HasInputs: Sized + 'static {
    fn inputs(&self) -> &Inputs<Self>;
    fn inputs_mut(&mut self) -> &mut Inputs<Self>;
}

impl<V: HasInputs> Inputs<V> {
    /// A persistent text input for `id`, synced to `value` when it changes
    /// elsewhere. `on_commit` runs on Enter ([`InputEvent::Submit`]) and when
    /// focus leaves ([`InputEvent::Blur`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn input(
        this: &mut V,
        id: SharedString,
        value: &str,
        draft: bool,
        placeholder: SharedString,
        password: bool,
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<V>,
        on_commit: impl Fn(&mut V, String, InputEvent, &mut Window, &mut Context<V>) + 'static,
    ) -> Entity<TextInput> {
        let entity = match this.inputs_mut().entities.get(&id) {
            Some(entity) => entity.clone(),
            None => {
                let entity = cx.new(|cx| TextInput::new(window, cx));
                let sub_id = id.clone();
                let subscription = cx.subscribe_in(
                    &entity,
                    window,
                    move |this: &mut V, input, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::Submit | InputEvent::Blur)
                            && let Some(commit) = this.inputs_mut().commits.get(&sub_id).cloned()
                        {
                            // Dialog drafts survive blur and validation errors. For
                            // settings, reread the normalized value even if it did
                            // not change, and never write back an untouched field.
                            if draft || input.update(cx, |field, _| field.sync.commit()) {
                                cx.notify();
                                let text = input.read(cx).text();
                                commit(this, text, *event, window, cx);
                            }
                        }
                    },
                );
                let inputs = this.inputs_mut();
                inputs.subscriptions.insert(id.clone(), subscription);
                inputs.entities.insert(id.clone(), entity.clone());
                entity
            }
        };
        entity.update(cx, |input, cx| {
            input.placeholder = placeholder;
            input.password = password;
            input.disabled = disabled;
            input.sync_external(value, window, cx);
        });
        this.inputs_mut()
            .commits
            .insert(id, std::rc::Rc::new(on_commit));
        entity
    }
}

impl<V: 'static> Inputs<V> {
    /// The live input for `id`, if it has been built.
    pub(crate) fn get(&self, id: &str) -> Option<Entity<TextInput>> {
        self.entities.get(id).cloned()
    }

    /// Drop inputs whose id starts with `prefix`.
    pub(crate) fn remove_prefixed(&mut self, prefix: &str) {
        self.entities.retain(|id, _| !id.starts_with(prefix));
        self.commits.retain(|id, _| !id.starts_with(prefix));
        self.subscriptions.retain(|id, _| !id.starts_with(prefix));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_resyncs_normalized_value_without_a_second_write_on_blur() {
        let mut sync = InputSync::default();
        assert!(sync.adopt("ABC", false));
        sync.dirty = true;
        assert!(!sync.adopt("external", true));
        assert!(sync.commit());
        assert!(sync.adopt("ABC", true));
        assert!(sync.adopt("external", true));
        assert!(!sync.commit());
    }

    #[test]
    fn composition_selection_uses_inserted_text_and_clamps_to_boundaries() {
        assert_eq!(TextInput::utf16_selection("中", 1, &(1..1)), 4..4);
        let prefix = "前".len();
        let range = TextInput::utf16_selection("😀é", prefix, &(1..99));
        assert_eq!(&"前😀é後"[range], "é");
        assert_eq!(
            TextInput::utf16_selection("", prefix, &(1..1)),
            prefix..prefix
        );
    }
}
