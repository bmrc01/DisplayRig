use std::{cell::RefCell, rc::Rc, time::Instant};

use gpui::{
    App, ClickEvent, Div, ElementId, FocusHandle, IntoElement, MouseButton, Rgba, Role,
    SharedString, Toggled, Window, div, linear_color_stop, linear_gradient, prelude::*, px, rgb,
};

use crate::generated::radio_button::{GlyphStroke, RADIO_OUTER_SIZE};
use crate::primitives::{
    control_chrome::focus_outline,
    interaction::InteractionVisualState as V,
    motion::{Motion, MotionSpec},
};

type Changed = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type SelectionChanged = Rc<dyn Fn(usize, &mut Window, &mut App)>;

fn inner_glyph(size: f32, stroke: &GlyphStroke, fill: Rgba) -> Div {
    let offset = (RADIO_OUTER_SIZE - size) / 2.;
    let interior = (size - 2.).max(0.);
    // The inset fill must share the center of the gradient outline.
    div()
        .absolute()
        .top(px(offset))
        .left(px(offset))
        .size(px(size))
        .rounded(px(size / 2.))
        .bg(linear_gradient(
            180.,
            linear_color_stop(stroke.start, stroke.from),
            linear_color_stop(stroke.end, stroke.to),
        ))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .size(px(interior))
                .flex_none()
                .rounded(px(interior / 2.))
                .bg(fill),
        )
}

fn next_option(selected: usize, key: &str, count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match key {
        // Pinned RadioButtons.cpp uses MoveFocusPrevious/Next for Up/Down.
        // Focus remains at the ends; horizontal keys use FocusManager's spatial search.
        "up" if selected > 0 => selected - 1,
        "down" if selected + 1 < count => selected + 1,
        _ => return None,
    })
}

/// A controlled WinUI RadioButton. Place related options in a shared group and
/// keep exactly one option checked; group-level arrow navigation is provided by
/// the Gallery sample's `RadioButtons` wrapper.
#[derive(IntoElement)]
pub struct RadioButton {
    id: ElementId,
    label: SharedString,
    checked: bool,
    enabled: bool,
    light: bool,
    accent: Option<Rgba>,
    changed: Option<Changed>,
    group_focus: Option<(Rc<RefCell<Vec<Option<FocusHandle>>>>, usize, bool)>,
}

impl RadioButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked: false,
            enabled: true,
            light: false,
            accent: None,
            changed: None,
            group_focus: None,
        }
    }
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    pub fn light_theme(mut self, light: bool) -> Self {
        self.light = light;
        self
    }
    pub fn with_accent(mut self, accent: Rgba) -> Self {
        self.accent = Some(accent);
        self
    }
    pub fn on_click(
        mut self,
        changed: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.changed = Some(Box::new(changed));
        self
    }
}

struct Input {
    focus: FocusHandle,
    hover: bool,
    down: bool,
    glyph_size: Motion,
    pressed_size: Motion,
}

impl RenderOnce for RadioButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| {
            RefCell::new(Input {
                focus: cx.focus_handle().tab_stop(true),
                hover: false,
                down: false,
                glyph_size: Motion::new(
                    crate::generated::radio_button::RADIO_GLYPH,
                    Instant::now(),
                ),
                pressed_size: Motion::new(4., Instant::now()),
            })
        });
        let selected_tab_stop = self
            .group_focus
            .as_ref()
            .map(|(_, _, selected)| *selected)
            .unwrap_or(true);
        if let Some((registry, index, _)) = &self.group_focus {
            if registry.borrow().len() <= *index {
                registry.borrow_mut().resize_with(*index + 1, || None);
            }
        }
        let (focus, hover, down, glyph_size, glyph_animating, pressed_size, pressed_animating) = {
            let mut input = state.read(cx).borrow_mut();
            if !self.enabled || !window.is_window_active() {
                input.hover = false;
                input.down = false;
            }
            let visual = if !self.enabled {
                V::Disabled
            } else if input.down {
                V::Pressed
            } else if input.hover {
                V::PointerOver
            } else {
                V::Normal
            };
            let target = match visual {
                V::Normal => crate::generated::radio_button::RADIO_GLYPH,
                V::PointerOver => crate::generated::radio_button::RADIO_GLYPH_HOVER_SIZE,
                V::Pressed => crate::generated::radio_button::RADIO_GLYPH_PRESSED_SIZE,
                V::Disabled => crate::generated::radio_button::RADIO_GLYPH_DISABLED_SIZE,
            };
            let duration = match visual {
                V::Normal => 0,
                V::PointerOver => crate::generated::radio_button::RADIO_GLYPH_HOVER_MS,
                V::Pressed => crate::generated::radio_button::RADIO_GLYPH_PRESSED_MS,
                V::Disabled => crate::generated::radio_button::RADIO_GLYPH_DISABLED_MS,
            };
            let spec = MotionSpec {
                target,
                duration_ms: duration,
                curve: crate::generated::radio_button::RADIO_CURVE,
            };
            let (glyph_size, glyph_animating) =
                input
                    .glyph_size
                    .apply(spec, Instant::now(), cx.reduce_motion());
            let pressed_spec = MotionSpec {
                target: if matches!(visual, V::Pressed) {
                    crate::generated::radio_button::RADIO_PRESSED_DOT_SIZE
                } else {
                    crate::generated::radio_button::RADIO_PRESSED_GLYPH_FROM
                },
                duration_ms: crate::generated::radio_button::RADIO_PRESSED_DOT_MS,
                curve: crate::generated::radio_button::RADIO_CURVE,
            };
            let (pressed_size, pressed_animating) =
                input
                    .pressed_size
                    .apply(pressed_spec, Instant::now(), cx.reduce_motion());
            (
                input.focus.clone(),
                input.hover,
                input.down,
                glyph_size,
                glyph_animating,
                pressed_size,
                pressed_animating,
            )
        };
        if glyph_animating || pressed_animating {
            window.request_animation_frame();
        }
        let visual = if !self.enabled {
            V::Disabled
        } else if down {
            V::Pressed
        } else if hover {
            V::PointerOver
        } else {
            V::Normal
        };
        let accent = self
            .accent
            .unwrap_or_else(|| rgb(if self.light { 0x005fb8 } else { 0x60cdff }));
        let paint = crate::generated::radio_button::paint(visual, self.light, accent);
        let focused = self.enabled && focus.is_focused(window) && window.last_input_was_keyboard();
        if let Some((registry, index, _)) = &self.group_focus {
            registry.borrow_mut()[*index] = Some(focus.clone());
        }
        let id = self.id;
        let hover_state = state.clone();
        let down_state = state.clone();
        let up_state = state.clone();
        let out_state = state;
        div()
            .id(id)
            .relative()
            .min_w(px(crate::generated::radio_button::RADIO_MIN_W))
            .min_h(px(crate::generated::radio_button::RADIO_ROW_H))
            .flex()
            .items_start()
            .bg(paint.background)
            .border_color(paint.border)
            .cursor_pointer()
            .role(Role::RadioButton)
            .aria_label(self.label.clone())
            .aria_toggled(if self.checked {
                Toggled::True
            } else {
                Toggled::False
            })
            .child(
                // WinUI anchors a 32-DIP glyph grid to the top of its row, and
                // centers the ellipse inside that grid. Label padding is independent.
                div()
                    .flex()
                    .items_center()
                    .h(px(crate::generated::radio_button::RADIO_ROW_H))
                    .flex_shrink_0()
                    .child(
                        div()
                            .relative()
                            .size(px(crate::generated::radio_button::RADIO_OUTER_SIZE))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .absolute()
                                    .size(px(crate::generated::radio_button::RADIO_OUTER_SIZE))
                                    .rounded(px(
                                        crate::generated::radio_button::RADIO_OUTER_SIZE / 2.
                                    ))
                                    .border_1()
                                    .border_color(paint.stroke)
                                    .bg(paint.fill),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .size(px(crate::generated::radio_button::RADIO_OUTER_SIZE))
                                    .rounded(px(
                                        crate::generated::radio_button::RADIO_OUTER_SIZE / 2.
                                    ))
                                    .border_1()
                                    .border_color(paint.checked_stroke)
                                    .bg(paint.checked_fill)
                                    .when(!self.checked, |el| el.opacity(0.)),
                            )
                            .when(self.checked, |el| {
                                el.child(inner_glyph(
                                    glyph_size,
                                    &paint.glyph_stroke,
                                    paint.glyph_fill,
                                ))
                            })
                            .when(matches!(visual, V::Pressed), |el| {
                                el.child(inner_glyph(
                                    pressed_size,
                                    &paint.glyph_stroke,
                                    paint.glyph_fill,
                                ))
                            }),
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .pl(px(crate::generated::radio_button::RADIO_PAD_LEFT))
                    .pt(px(crate::generated::radio_button::RADIO_PAD_TOP))
                    .font_family("Segoe UI Variable Text")
                    .text_size(px(crate::generated::radio_button::RADIO_FONT_SIZE))
                    .line_height(px(19.))
                    .text_color(paint.text)
                    .child(self.label),
            )
            .when(focused, |el| {
                el.child(focus_outline(
                    self.light,
                    crate::generated::radio_button::RADIO_FOCUS_X,
                    crate::generated::radio_button::RADIO_FOCUS_Y,
                ))
            })
            .when(self.enabled, |el| {
                el.track_focus(&focus)
                    .tab_stop(selected_tab_stop)
                    .on_hover(move |value, window, cx| {
                        hover_state.read(cx).borrow_mut().hover = *value;
                        window.refresh();
                    })
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        down_state.read(cx).borrow_mut().down = true;
                        window.refresh();
                    })
                    .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                        up_state.read(cx).borrow_mut().down = false;
                        window.refresh();
                    })
                    .on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
                        out_state.read(cx).borrow_mut().down = false;
                        window.refresh();
                    })
                    .when_some(self.changed, |el, changed| {
                        el.on_click(move |event, window, cx| changed(event, window, cx))
                    })
            })
    }
}

/// A roving-focus single-selection group. Up/Down move focus and selection as
/// in the pinned vertical WinUI RadioButtons sample. The host remains the source of truth.
#[derive(IntoElement)]
pub struct RadioButtons {
    id: ElementId,
    label: SharedString,
    options: Vec<SharedString>,
    selected: Option<usize>,
    max_columns: usize,
    enabled: bool,
    light: bool,
    accent: Option<Rgba>,
    changed: Option<SelectionChanged>,
}

impl RadioButtons {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        options: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            options: options.into_iter().map(Into::into).collect(),
            selected: Some(0),
            max_columns: 1,
            enabled: true,
            light: false,
            accent: None,
            changed: None,
        }
    }
    pub fn selected(self, selected: usize) -> Self {
        self.selected_option(Some(selected))
    }
    pub fn selected_option(mut self, selected: Option<usize>) -> Self {
        self.selected = selected;
        self
    }
    pub fn max_columns(mut self, columns: usize) -> Self {
        self.max_columns = columns.max(1);
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    pub fn light_theme(mut self, light: bool) -> Self {
        self.light = light;
        self
    }
    pub fn with_accent(mut self, accent: Rgba) -> Self {
        self.accent = Some(accent);
        self
    }
    pub fn on_selection_changed(
        mut self,
        changed: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.changed = Some(Rc::new(changed));
        self
    }
}

impl RenderOnce for RadioButtons {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let count = self.options.len();
        let selected = self.selected.filter(|&index| index < count);
        let focus_index = selected.unwrap_or(0);
        let columns = self.max_columns;
        let enabled = self.enabled;
        let registry = Rc::new(RefCell::new(vec![None; count]));
        let key_registry = registry.clone();
        let on_selection = self.changed.clone();
        let mut root = div()
            .id(self.id.clone())
            .role(Role::RadioGroup)
            .aria_label(self.label)
            .flex()
            .flex_col()
            .gap(px(crate::generated::radio_button::RADIO_GROUP_ROW_SPACING));
        let mut options = self.options.into_iter().enumerate().peekable();
        while options.peek().is_some() {
            let mut row = div()
                .flex()
                .flex_wrap()
                .gap(px(crate::generated::radio_button::RADIO_GROUP_ROW_SPACING));
            for (index, option) in options.by_ref().take(columns) {
                let mut button = RadioButton::new(format!("{}-{index}", self.id), option)
                    .checked(Some(index) == selected)
                    .enabled(self.enabled)
                    .light_theme(self.light)
                    .with_accent(
                        self.accent
                            .unwrap_or_else(|| rgb(if self.light { 0x005fb8 } else { 0x60cdff })),
                    )
                    .group_focus(registry.clone(), index, index == focus_index);
                if let Some(changed) = self.changed.clone() {
                    button = button.on_click(move |_, window, cx| changed(index, window, cx));
                }
                row = row.child(button);
            }
            root = root.child(row);
        }
        root.on_key_down(move |event, window, cx| {
            if count == 0 || !enabled {
                return;
            }
            let key = event.keystroke.key.as_str();
            let next = if columns == 1 {
                next_option(focus_index, key, count)
            } else {
                match key {
                    "left" if focus_index % columns != 0 => Some(focus_index - 1),
                    "right" if focus_index % columns + 1 < columns && focus_index + 1 < count => {
                        Some(focus_index + 1)
                    }
                    "up" if focus_index >= columns => Some(focus_index - columns),
                    "down" if focus_index + columns < count => Some(focus_index + columns),
                    _ => None,
                }
            };
            let Some(next) = next else {
                return;
            };
            if let Some(Some(focus)) = key_registry.borrow().get(next) {
                focus.focus(window, cx);
            }
            if let Some(changed) = &on_selection {
                changed(next, window, cx);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::next_option;

    #[test]
    fn radio_group_vertical_focus_and_empty_behavior() {
        assert_eq!(next_option(1, "up", 3), Some(0));
        assert_eq!(next_option(1, "down", 3), Some(2));
        assert_eq!(next_option(0, "up", 3), None);
        assert_eq!(next_option(2, "down", 3), None);
        assert_eq!(next_option(0, "escape", 3), None);
        assert_eq!(next_option(0, "home", 3), None);
        assert_eq!(next_option(0, "right", 3), None);
        assert_eq!(next_option(0, "right", 0), None);
    }

    #[test]
    fn generated_radio_paint_covers_light_dark_and_interaction_states() {
        use crate::{
            generated::radio_button::paint, primitives::interaction::InteractionVisualState as V,
        };
        let accent = gpui::rgb(0x345678);
        for light in [false, true] {
            for state in [V::Normal, V::PointerOver, V::Pressed, V::Disabled] {
                let paint = paint(state, light, accent);
                assert!(paint.text.a > 0.);
                assert!(paint.stroke.a > 0.);
            }
            assert_eq!(paint(V::Normal, light, accent).checked_fill, accent);
        }
        use crate::generated::radio_button as source;
        assert_eq!(
            (
                source::RADIO_GLYPH_HOVER_SIZE,
                source::RADIO_GLYPH_PRESSED_SIZE,
                source::RADIO_GLYPH_DISABLED_SIZE
            ),
            (14., 10., 14.)
        );
        assert_eq!(
            (
                source::RADIO_GLYPH_HOVER_MS,
                source::RADIO_GLYPH_PRESSED_MS,
                source::RADIO_GLYPH_DISABLED_MS
            ),
            (250, 250, 167)
        );
    }
}

impl RadioButton {
    fn group_focus(
        mut self,
        registry: Rc<RefCell<Vec<Option<FocusHandle>>>>,
        index: usize,
        selected: bool,
    ) -> Self {
        self.group_focus = Some((registry, index, selected));
        self
    }
}
