//! Minimal editable text field (single- or multiline) adapted from gpui's
//! `input.rs` example. Click to focus; the owner reads/writes content via the
//! `Entity<TextEditor>` handle.

use std::ops::Range;

use gpui::{
    px, relative, rgba, App, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Focusable,
    GlobalElementId, MouseDownEvent, PaintQuad, Render, SharedString, Style, TextRun,
    UTF16Selection, Window,
};
use gpui::{div, hsla, prelude::*, KeyBinding, MouseButton};

gpui::actions!(
    text_field,
    [Backspace, Delete, Left, Right, Home, End, SelectAll, Paste, Copy, Commit, Blur, InsertNewline]
);

/// Keymap entries installing the field interactions in the "TextField" context.
pub fn field_keybindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("backspace", Backspace, Some("TextField")),
        KeyBinding::new("delete", Delete, Some("TextField")),
        KeyBinding::new("left", Left, Some("TextField")),
        KeyBinding::new("right", Right, Some("TextField")),
        KeyBinding::new("home", Home, Some("TextField")),
        KeyBinding::new("end", End, Some("TextField")),
        KeyBinding::new("ctrl-a", SelectAll, Some("TextField")),
        KeyBinding::new("ctrl-v", Paste, Some("TextField")),
        KeyBinding::new("ctrl-c", Copy, Some("TextField")),
        // Enter inserts a newline in multiline fields and commits single-line ones.
        KeyBinding::new("enter", InsertNewline, Some("Multi")),
        KeyBinding::new("enter", Commit, Some("Single")),
        KeyBinding::new("escape", Blur, Some("TextField")),
    ]
}

pub struct TextEditor {
    focus_handle: FocusHandle,
    pub content: String,
    pub multiline: bool,
    font: gpui::Font,
    font_size: gpui::Pixels,
    selected_range: Range<usize>,
    marked_range: Option<Range<usize>>,
    last_layout: Option<gpui::ShapedLine>,
    last_bounds: Option<gpui::Bounds<gpui::Pixels>>,
}

impl TextEditor {
    /// Constructor for use inside `cx.new(|cx| …)`.
    pub fn styled(
        content: String,
        multiline: bool,
        font: gpui::Font,
        font_size: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content,
            multiline,
            font,
            font_size,
            selected_range: 0..0,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
        }
    }

    pub fn set_content(&mut self, content: String, cx: &mut Context<Self>) {
        self.content = content;
        self.selected_range = self.content.len()..self.content.len();
        cx.notify();
    }

    fn cursor_offset(&self) -> usize {
        self.selected_range.end
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let start = self.content[..range.start].encode_utf16().count();
        let end = start + self.content[range.clone()].encode_utf16().count();
        start..end
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        let mut utf8_start = self.content.len();
        let mut utf8_end = self.content.len();
        let mut unit_count = 0;
        for (i, ch) in self.content.char_indices() {
            if unit_count >= range_utf16.start {
                utf8_start = utf8_start.min(i);
            }
            if unit_count >= range_utf16.end {
                utf8_end = utf8_end.min(i);
            }
            unit_count += ch.len_utf16();
        }
        if range_utf16.end == unit_count {
            utf8_end = self.content.len();
        }
        utf8_start..utf8_end
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        let end = self.selected_range.start;
        let prev = self.content[..end]
            .char_indices()
            .last()
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.selected_range = prev..prev;
        cx.notify();
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        let start = self.selected_range.end;
        let next = self.content[start..]
            .chars()
            .next()
            .map_or(start, |c| start + c.len_utf8());
        self.selected_range = next..next;
        cx.notify();
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.selected_range = 0..0;
        cx.notify();
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        let len = self.content.len();
        self.selected_range = len..len;
        cx.notify();
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected_range = 0..self.content.len();
        cx.notify();
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.end > self.selected_range.start {
            let range = self.selected_range.clone();
            self.insert_at(range, "");
        } else if let Some((i, _)) = self.content[..self.selected_range.start]
            .char_indices()
            .last()
        {
            self.insert_at(i..self.selected_range.start, "");
        }
        cx.notify();
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.end > self.selected_range.start {
            let range = self.selected_range.clone();
            self.insert_at(range, "");
        } else if let Some(c) = self.content[self.selected_range.end..].chars().next() {
            let end = self.selected_range.end + c.len_utf8();
            self.insert_at(self.selected_range.start..end, "");
        }
        cx.notify();
    }

    fn insert_newline(&mut self, _: &InsertNewline, _: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            let range = self.selected_range.clone();
            self.insert_at(range, "\n");
        }
        cx.notify();
    }

    fn commit(&mut self, _: &Commit, _: &mut Window, cx: &mut Context<Self>) {
        if !self.multiline {
            let len = self.content.len();
            self.selected_range = len..len;
        }
        cx.notify();
    }

    fn blur(&mut self, _: &Blur, window: &mut Window, cx: &mut Context<Self>) {
        window.blur();
        cx.notify();
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(clip) = cx.read_from_clipboard() {
            let text = clip.text().unwrap_or_default();
            let range = self.selected_range.clone();
            self.insert_at(range, &text);
        }
        cx.notify();
    }

    fn insert_at(&mut self, range: Range<usize>, text: &str) {
        let cleaned: String = if self.multiline {
            text.replace('\r', "")
        } else {
            text.chars().filter(|c| !c.is_control()).collect()
        };
        self.content =
            self.content[0..range.start].to_owned() + &cleaned + &self.content[range.end..];
        let caret = range.start + cleaned.len();
        self.selected_range = caret..caret;
        self.marked_range = None;
    }

    fn on_field_mouse_down(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bounds) = self.last_bounds else {
            return;
        };
        let local = e.position - bounds.origin;
        let click = self
            .last_layout
            .as_ref()
            .and_then(|line| line.index_for_x(local.x))
            .unwrap_or(0);
        self.selected_range = click..click;
        window.focus(&self.focus_handle.clone());
        cx.notify();
    }

    /// (line index, byte offset of that line's start) for a caret offset.
    fn line_for_offset(&self, offset: usize) -> (usize, usize) {
        let mut line = 0usize;
        let mut line_start = 0usize;
        for (i, ch) in self.content.char_indices() {
            if ch == '\n' && i < offset {
                line += 1;
                line_start = i + 1;
            }
        }
        (line, line_start)
    }

    /// Cursor/selection quads given the shaped lines and per-line y origins.
    fn cursor_and_selection(
        &self,
        lines: &[(usize, SharedString, gpui::ShapedLine)],
        line_h: gpui::Pixels,
        bounds: gpui::Bounds<gpui::Pixels>,
    ) -> (Option<PaintQuad>, Option<PaintQuad>) {
        let text_color_cursor = |x: gpui::Pixels, y: gpui::Pixels| {
            gpui::fill(
                gpui::Bounds::new(
                    gpui::point(bounds.left() + x, y + px(2.)),
                    gpui::size(px(2.), line_h - px(4.)),
                ),
                gpui::blue(),
            )
        };
        if self.selected_range.is_empty() {
            let (li, ls) = self.line_for_offset(self.cursor_offset());
            let Some((_, _, line)) = lines.get(li) else {
                return (None, None);
            };
            let x = line
                .x_for_index(self.cursor_offset().saturating_sub(ls));
            (Some(text_color_cursor(x, bounds.top() + line_h * li as f32)), None)
        } else {
            let (s1, ls1) = self.line_for_offset(self.selected_range.start);
            let (s2, ls2) = self.line_for_offset(self.selected_range.end);
            if s1 == s2 {
                if let Some((_, _, line)) = lines.get(s1) {
                    let x1 = line.x_for_index(self.selected_range.start.saturating_sub(ls1));
                    let x2 = line.x_for_index(self.selected_range.end.saturating_sub(ls2));
                    (
                        None,
                        Some(gpui::fill(
                            gpui::Bounds::from_corners(
                                gpui::point(bounds.left() + x1.min(x2), bounds.top() + line_h * s1 as f32 + px(2.)),
                                gpui::point(bounds.left() + x1.max(x2), bounds.top() + line_h * (s1 + 1) as f32 - px(2.)),
                            ),
                            rgba(0x3366ff40_u32),
                        )),
                    )
                } else {
                    (None, None)
                }
            } else {
                // multi-line selection: block-highlight whole line span
                (
                    None,
                    Some(gpui::fill(
                        gpui::Bounds::from_corners(
                            gpui::point(bounds.left(), bounds.top() + line_h * s1 as f32),
                            gpui::point(bounds.right(), bounds.top() + line_h * (s2 + 1) as f32),
                        ),
                        rgba(0x3366ff20_u32),
                    )),
                )
            }
        }
    }
}

impl Focusable for TextEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let contexts = if self.multiline {
            "TextField Multi"
        } else {
            "TextField Single"
        };
        div()
            .id("text-field")
            .key_context(contexts)
            .track_focus(&self.focus_handle(cx))
            .flex_1()
            .min_w(px(0.))
            .flex()
            .items_center()
            .bg(hsla(0., 0., 0.16, 1.))
            .border_1()
            .border_color(hsla(0., 0., 0.3, 1.))
            .rounded(px(4.))
            .px(px(6.))
            .py(px(4.))
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_field_mouse_down))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::commit))
            .on_action(cx.listener(Self::blur))
            .on_action(cx.listener(Self::insert_newline))
            .child(TextElement {
                editor: cx.entity(),
                font: self.font.clone(),
                font_size: self.font_size,
            })
    }
}



/// Element that paints the editor content and registers the input handler.
struct TextElement {
    editor: Entity<TextEditor>,
    font: gpui::Font,
    font_size: gpui::Pixels,
}

impl gpui::IntoElement for TextElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

struct TextElementPrepaint {
    /// (byte start, text, shaped line) per source line
    lines: Vec<(usize, SharedString, gpui::ShapedLine)>,
    line_h: gpui::Pixels,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<TextElementPrepaint>;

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
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (self.font_size * 1.2).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<gpui::Pixels>,
        _request: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let editor = self.editor.read(cx);
        let line_h = self.font_size * 1.35;
        let content = editor.content.clone();
        // split into (byte-start, line) pairs, keeping byte offsets stable
        let mut lines_src: Vec<(usize, String)> = Vec::new();
        let mut start = 0usize;
        for (i, ch) in content.char_indices() {
            if ch == '\n' {
                lines_src.push((start, content[start..i].to_string()));
                start = i + 1;
            }
        }
        lines_src.push((start, content[start..].to_string()));
        let ch_color = gpui::Hsla::from(rgba(0xd8d8e2ff_u32));
        let mut lines = Vec::new();
        for (b0, part) in &lines_src {
            let run = TextRun {
                len: part.len(),
                font: self.font.clone(),
                color: ch_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window.text_system().shape_line(
                SharedString::from(part.clone()),
                self.font_size,
                &[run],
                None,
            );
            lines.push((*b0, SharedString::from(part.clone()), line));
        }
        let (cursor, selection) =
            editor.cursor_and_selection(&lines, line_h, bounds);
        Some(TextElementPrepaint { lines, line_h, cursor, selection })
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<gpui::Pixels>,
        _request: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        if let Some(pre) = prepaint.take() {
            for (i, (_, _, line)) in pre.lines.iter().enumerate() {
                let _ = line.paint(
                    gpui::point(bounds.origin.x, bounds.origin.y + pre.line_h * i as f32),
                    self.font_size,
                    window,
                    cx,
                );
            }
            if focus_handle.is_focused(window) {
                if let Some(cursor) = pre.cursor {
                    window.paint_quad(cursor);
                } else if let Some(sel) = pre.selection {
                    window.paint_quad(sel);
                }
            }
            self.editor.update(cx, |ed, _| {
                ed.last_layout = if ed.multiline {
                    None
                } else {
                    pre.lines.first().map(|(_, _, l)| l.clone())
                };
                ed.last_bounds = Some(bounds);
            });
        }
    }
}

impl EntityInputHandler for TextEditor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        adjusted_range.replace(self.range_to_utf16(&range));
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
            reversed: false,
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
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.insert_at(range.clone(), new_text);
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
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .unwrap_or(self.selected_range.clone());
        self.insert_at(range.clone(), new_text);
        self.marked_range = Some(range.start..range.start + new_text.len());
        if let Some(sel) = new_selected_range_utf16 {
            let sel = self.range_from_utf16(&sel);
            self.selected_range = range.start + sel.start..range.start + sel.end;
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: gpui::Bounds<gpui::Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<gpui::Bounds<gpui::Pixels>> {
        let line = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        Some(gpui::Bounds::from_corners(
            gpui::point(bounds.left() + line.x_for_index(range.start), bounds.top()),
            gpui::point(bounds.left() + line.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<gpui::Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.last_bounds?;
        let local = gpui::point(point.x - bounds.left(), point.y - bounds.top());
        let line = self.last_layout.as_ref()?;
        line.index_for_x(local.x).map(|i| self.range_to_utf16(&(i..i)).start)
    }
}
