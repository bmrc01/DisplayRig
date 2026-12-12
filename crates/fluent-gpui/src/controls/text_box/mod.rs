// Editing/input bridge adapted from gpui-pre 0.3.10 examples/input.rs.
// Copyright Zed Industries and contributors; Apache-2.0 (GPUI-LICENSE-APACHE.txt).
// Fluent chrome and editing policy are implemented in this crate.
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Rgba, ShapedLine,
    SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill,
    point, prelude::*, px, relative, rgb, size,
};
use std::ops::Range;
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation;

actions!(
    fluent_text_box,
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
        Paste,
        Cut,
        Copy,
        Undo,
        Redo,
    ]
);

type QueryHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct TextBox {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    header: SharedString,
    enabled: bool,
    read_only: bool,
    light: bool,
    accent: Rgba,
    selection_color: Rgba,
    hovered: bool,
    undo_stack: Vec<(SharedString, Range<usize>)>,
    redo_stack: Vec<(SharedString, Range<usize>)>,
    horizontal: Pixels,
    blink: Option<gpui::Task<()>>,
    caret_visible: bool,
    edit_epoch: u64,
    query: Option<QueryHandler>,
}

impl TextBox {
    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx)
        }
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx)
        }
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx)
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            if self.cursor_offset() == prev {
                window.play_system_bell();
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
                window.play_system_bell();
                return;
            }
            self.select_to(next, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = true;
        window.request_virtual_keyboard();

        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), window, cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace("\n", " "), window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.reset_caret();
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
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
        line.closest_index_for_x(position.x - bounds.left())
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
        self.reset_caret();
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;

        for ch in self.content.chars() {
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
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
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

impl EntityInputHandler for TextBox {
    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.enabled && !self.read_only
    }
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

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        self.reset_caret();
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.content.encode_utf16().count())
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

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        self.reset_caret();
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
        if !self.enabled || self.read_only {
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        let cleaned = new_text.replace(['\r', '\n'], " ");
        let new_text = cleaned.as_str();
        if self.marked_range.is_none() && self.content[range.clone()] != *new_text {
            self.remember();
        }
        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
        self.reset_caret();
        window.notify_text_input_changed(&self.focus_handle);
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
        if !self.enabled || self.read_only {
            return;
        }
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        if self.marked_range.is_none() && !new_text.is_empty() {
            self.remember();
        }
        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
        let insertion_start_utf16 = self.offset_to_utf16(range.start);
        let inserted_length_utf16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;

        self.reset_caret();
        window.notify_text_input_changed(&self.focus_handle);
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
        if last_layout.text != self.content {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(
                bounds.left() - self.horizontal + last_layout.x_for_index(range.start),
                bounds.top(),
            ),
            point(
                bounds.left() - self.horizontal + last_layout.x_for_index(range.end),
                bounds.bottom(),
            ),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;
        let last_layout = self.last_layout.as_ref()?;

        if last_layout.text != self.content {
            return None;
        }
        let utf8_index = last_layout.closest_index_for_x(line_point.x);
        Some(self.offset_to_utf16(utf8_index))
    }
}

struct TextElement {
    input: Entity<TextBox>,
    placeholder: Rgba,
    selection: Rgba,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
    offset: Pixels,
}

impl IntoElement for TextElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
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
        let content = input.content.clone();
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let style = window.text_style();

        let (display_text, text_color) = if content.is_empty() {
            (input.placeholder.clone(), self.placeholder.into())
        } else {
            (content, style.color)
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if let Some(marked_range) = input.marked_range.as_ref() {
            vec![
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
            .collect()
        } else {
            vec![run]
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(display_text, font_size, &runs, None);

        let cursor_pos = line.x_for_index(cursor);
        let visible = bounds.size.width.max(px(1.));
        let max_offset = (line.width - visible + px(1.)).max(px(0.));
        let offset = if input.content.is_empty() {
            px(0.)
        } else {
            input
                .horizontal
                .clamp(
                    (cursor_pos - visible + px(1.)).max(px(0.)),
                    cursor_pos.max(px(0.)),
                )
                .min(max_offset)
        };
        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        point(bounds.left() + cursor_pos - offset, bounds.top()),
                        size(px(1.), bounds.bottom() - bounds.top()),
                    ),
                    style.color,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(
                            bounds.left() + line.x_for_index(selected_range.start) - offset,
                            bounds.top(),
                        ),
                        point(
                            bounds.left() + line.x_for_index(selected_range.end) - offset,
                            bounds.bottom(),
                        ),
                    ),
                    self.selection,
                )),
                None,
            )
        };
        PrepaintState {
            line: Some(line),
            cursor,
            selection,
            offset,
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
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection)
        }
        let line = prepaint.line.take().unwrap();
        line.paint(
            bounds.origin - point(prepaint.offset, px(0.)),
            window.line_height(),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        )
        .unwrap();

        if focus_handle.is_focused(window)
            && window.is_window_active()
            && self.input.read(cx).caret_visible
            && !self.input.read(cx).read_only
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }

        self.input.update(cx, |input, _cx| {
            input.last_layout = Some(line);
            input.last_bounds = Some(Bounds::new(
                bounds.origin - point(prepaint.offset, px(0.)),
                bounds.size,
            ));
            input.horizontal = prepaint.offset;
        });
    }
}

impl Render for TextBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::generated::control_resources::*;
        let focus = self.focus_handle.clone();
        let focused = self.enabled && focus.is_focused(window) && window.is_window_active();
        let delay = if focused && !self.read_only && !cx.reduce_motion() {
            blink_interval()
        } else {
            None
        };
        if let Some(delay) = delay {
            if self.blink.is_none() {
                let mut epoch = self.edit_epoch;
                self.blink = Some(cx.spawn(async move |entity, cx| {
                    loop {
                        cx.background_executor().timer(delay).await;
                        if entity
                            .update(cx, |this, cx| {
                                if epoch == this.edit_epoch {
                                    this.caret_visible = !this.caret_visible;
                                } else {
                                    epoch = this.edit_epoch;
                                }
                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                }));
            }
        } else {
            self.blink = None;
            self.caret_visible = true;
        }
        let state = if !self.enabled {
            3
        } else if focused {
            2
        } else if self.hovered {
            1
        } else {
            0
        };
        let [bg, fg, placeholder] = textbox_paint(self.light).map(|paint| paint[state]);
        let [border, hover, pressed, clear_fg, clear_pressed] = textbox_edge(self.light);
        let show_clear = focused && !self.read_only && !self.content.is_empty();
        let accent = self.accent;

        let selection = self.selection_color;
        let end_padding = if show_clear || self.query.is_some() {
            0.
        } else {
            TEXTBOX_RIGHT
        };
        let background = if self.enabled && !focused {
            let borders = textbox_borders(self.light);
            crate::primitives::control_chrome::control_chrome(
                bg,
                borders[usize::from(self.hovered)],
                4.,
                None,
            )
            .into_any_element()
        } else {
            div()
                .absolute()
                .inset_0()
                .rounded(px(4.))
                .bg(bg)
                .border_1()
                .border_color(border)
                .when(focused, |el| {
                    el.border_b(px(TEXTBOX_FOCUS_BOTTOM))
                        .border_color(border)
                        .child(
                            div()
                                .absolute()
                                .bottom(px(-TEXTBOX_FOCUS_BOTTOM))
                                .left(px(-1.))
                                .right(px(-1.))
                                .h(px(TEXTBOX_FOCUS_BOTTOM))
                                .rounded_b(px(4.))
                                .bg(accent),
                        )
                })
                .into_any_element()
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .text_size(px(14.))
            .text_color(fg)
            .when(!self.header.is_empty(), |el| el.child(self.header.clone()))
            .child(
                div()
                    .id("textbox")
                    .role(gpui::Role::TextInput)
                    .aria_label(if self.header.is_empty() {
                        self.placeholder.clone()
                    } else {
                        self.header.clone()
                    })
                    .aria_value(self.content.clone())
                    .relative()
                    .w_full()
                    .min_h(px(32.))
                    .flex()
                    .items_center()
                    .key_context("FluentTextBox")
                    .line_height(px(19.))
                    .child(background)
                    .when(self.enabled, |el| {
                        el.track_focus(&focus)
                            .tab_stop(true)
                            .cursor(CursorStyle::IBeam)
                            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                this.hovered = *hovered;
                                cx.notify();
                            }))
                            .on_action(cx.listener(Self::backspace))
                            .on_action(cx.listener(Self::delete))
                            .on_action(cx.listener(Self::left))
                            .on_action(cx.listener(Self::right))
                            .on_action(cx.listener(Self::select_left))
                            .on_action(cx.listener(Self::select_right))
                            .on_action(cx.listener(Self::select_all))
                            .on_action(cx.listener(Self::home))
                            .on_action(cx.listener(Self::end))
                            .on_action(cx.listener(Self::paste))
                            .on_action(cx.listener(Self::cut))
                            .on_action(cx.listener(Self::copy))
                            .on_action(cx.listener(Self::undo))
                            .on_action(cx.listener(Self::redo))
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
                            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
                            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
                            .on_mouse_move(cx.listener(Self::on_mouse_move))
                    })
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .pl(px(TEXTBOX_LEFT + 1.))
                            .pr(px(end_padding + 1.))
                            .pt(px(TEXTBOX_TOP))
                            .pb(px(TEXTBOX_BOTTOM))
                            .child(TextElement {
                                input: cx.entity(),
                                placeholder,
                                selection,
                            }),
                    )
                    .when(show_clear, |el| {
                        let clear = cx.listener(|this, _: &gpui::ClickEvent, window, cx| {
                            this.focus_handle.focus(window, cx);
                            let len = this.content.encode_utf16().count();
                            this.replace_text_in_range(Some(0..len), "", window, cx);
                        });
                        el.child(
                            div()
                                .id("clear")
                                .role(gpui::Role::Button)
                                .aria_label("Clear text")
                                .relative()
                                .w(px(TEXTBOX_CLEAR_W - TEXTBOX_CLEAR_INSET))
                                .h(px(24.))
                                .mr(px(TEXTBOX_CLEAR_INSET))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .text_color(clear_fg)
                                .text_size(px(TEXTBOX_CLEAR_ICON))
                                .font(gpui::Font {
                                    fallbacks: Some(gpui::FontFallbacks::from_fonts(vec![
                                        "Segoe MDL2 Assets".into(),
                                    ])),
                                    ..gpui::font("Segoe Fluent Icons")
                                })
                                .cursor_pointer()
                                .hover(move |style| style.bg(hover))
                                .active(move |style| style.bg(pressed).text_color(clear_pressed))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(clear)
                                .child(TEXTBOX_CLEAR_GLYPH),
                        )
                    })
                    .when_some(self.query.clone(), |el, query| {
                        // WinUI AutoSuggestBox QueryButton: 32 × 28 DIP with a
                        // 12 DIP Find glyph and a 2 DIP gap after the editor.
                        el.child(
                            div()
                                .id("query")
                                .role(gpui::Role::Button)
                                .aria_label("Search")
                                .relative()
                                .ml(px(2.))
                                .mr(px(1.))
                                .w(px(32.))
                                .h(px(28.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_default()
                                .rounded(px(4.))
                                .text_color(clear_fg)
                                .text_size(px(12.))
                                .font(gpui::Font {
                                    fallbacks: Some(gpui::FontFallbacks::from_fonts(vec![
                                        "Segoe MDL2 Assets".into(),
                                    ])),
                                    ..gpui::font("Segoe Fluent Icons")
                                })
                                .when(self.enabled, |button| {
                                    button
                                        .hover(move |style| style.bg(hover))
                                        .active(move |style| {
                                            style.bg(pressed).text_color(clear_pressed)
                                        })
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(move |_, window, cx| query(window, cx))
                                })
                                .child("\u{e721}"),
                        )
                    }),
            )
    }
}

impl TextBox {
    pub fn new(value: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle().tab_stop(true),
            content: value.into(),
            placeholder: "".into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            is_selecting: false,
            header: "".into(),
            enabled: true,
            read_only: false,
            light: false,
            accent: rgb(0x60cdff),
            selection_color: rgb(0x0078d4),
            hovered: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            horizontal: px(0.),
            blink: None,
            caret_visible: true,
            edit_epoch: 0,
            query: None,
        }
    }

    pub fn header(mut self, label: impl Into<SharedString>) -> Self {
        self.header = label.into();
        self
    }
    pub fn placeholder(mut self, label: impl Into<SharedString>) -> Self {
        self.placeholder = label.into();
        self
    }
    /// Add an inset Find button, as used by the WinUI AutoSuggestBox.
    pub fn query_button(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.query = Some(Rc::new(handler));
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }
    pub fn text(&self) -> &str {
        self.content.as_ref()
    }
    pub fn set_theme(
        &mut self,
        light: bool,
        accent: Rgba,
        selection: Rgba,
        cx: &mut Context<Self>,
    ) {
        if (self.light, self.accent, self.selection_color) != (light, accent, selection) {
            self.light = light;
            self.accent = accent;
            self.selection_color = selection;
            cx.notify();
        }
    }

    fn reset_caret(&mut self) {
        self.caret_visible = true;
        self.edit_epoch = self.edit_epoch.wrapping_add(1);
    }
    fn remember(&mut self) {
        if self.undo_stack.len() == 100 {
            self.undo_stack.remove(0);
        }
        self.undo_stack
            .push((self.content.clone(), self.selected_range.clone()));
        self.redo_stack.clear();
    }
    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some((text, range)) = self.undo_stack.pop() {
            self.redo_stack
                .push((self.content.clone(), self.selected_range.clone()));
            self.restore(text, range, window, cx);
        }
    }
    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        if let Some((text, range)) = self.redo_stack.pop() {
            self.undo_stack
                .push((self.content.clone(), self.selected_range.clone()));
            self.restore(text, range, window, cx);
        }
    }
    fn restore(
        &mut self,
        text: SharedString,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.content = text;
        self.selected_range = range;
        self.selection_reversed = false;
        self.marked_range = None;
        self.reset_caret();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }
}

pub fn bind_text_box_keys(cx: &mut App) {
    let scope = Some("FluentTextBox");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, scope),
        KeyBinding::new("delete", Delete, scope),
        KeyBinding::new("left", Left, scope),
        KeyBinding::new("right", Right, scope),
        KeyBinding::new("shift-left", SelectLeft, scope),
        KeyBinding::new("shift-right", SelectRight, scope),
        KeyBinding::new("home", Home, scope),
        KeyBinding::new("end", End, scope),
        KeyBinding::new("ctrl-a", SelectAll, scope),
        KeyBinding::new("ctrl-c", Copy, scope),
        KeyBinding::new("ctrl-x", Cut, scope),
        KeyBinding::new("ctrl-v", Paste, scope),
        KeyBinding::new("ctrl-z", Undo, scope),
        KeyBinding::new("ctrl-y", Redo, scope),
    ]);
}

impl Focusable for TextBox {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn blink_interval() -> Option<std::time::Duration> {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetCaretBlinkTime() -> u32;
        }
        // Windows reports INFINITE when caret blinking is disabled.
        let ms = unsafe { GetCaretBlinkTime() };
        if ms == u32::MAX {
            return None;
        }
        Some(std::time::Duration::from_millis(if ms == 0 {
            530
        } else {
            u64::from(ms)
        }))
    }
    #[cfg(not(windows))]
    {
        Some(std::time::Duration::from_millis(530))
    }
}
