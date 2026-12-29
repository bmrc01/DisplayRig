mod theme;
pub use theme::ComboBoxTheme;

use crate::primitives::control_chrome::{ControlBorder, FocusVisual, control_chrome};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, ElementId, FocusHandle, MouseButton, Pixels, Role, ScrollHandle, SharedString,
    Window, anchored, canvas, deferred, div, point, prelude::*, px,
};

use crate::primitives::motion::bezier;

const TRIGGER_HEIGHT: f32 = 32.;
const ROW_HEIGHT: f32 = 32.;
const ROW_STRIDE: f32 = ROW_HEIGHT + 4.;
const POPUP_INSET: f32 = 5.;
const MAX_POPUP_HEIGHT: f32 = 490.;

pub struct ComboBoxItem<Id> {
    id: Id,
    label: SharedString,
}

impl<Id> ComboBoxItem<Id> {
    pub fn new(id: Id, label: impl Into<SharedString>) -> Self {
        Self {
            id,
            label: label.into(),
        }
    }
}

#[derive(Clone, Copy)]
struct PopupLayout {
    height: f32,
    top: f32,
    scroll: f32,
}

impl PopupLayout {
    fn new(count: usize, selected: usize, viewport: f32) -> Self {
        let full = count as f32 * ROW_STRIDE + POPUP_INSET * 2.;
        let height = full.min(MAX_POPUP_HEIGHT).min((viewport - 24.).max(1.));
        let row_center = POPUP_INSET + selected as f32 * ROW_STRIDE + 2. + ROW_HEIGHT / 2.;
        let scroll = if full > height {
            (height / 2. - row_center).clamp(height - full, 0.)
        } else {
            0.
        };
        Self {
            height,
            top: TRIGGER_HEIGHT / 2. - row_center - scroll,
            scroll,
        }
    }
}

/// WinUI SplitOpen/SplitClose clips a full-size popup around the selected row.
fn popup_clip(layout: PopupLayout, reveal: f32, opening: bool) -> (f32, f32) {
    let h = layout.height;
    let center = (TRIGGER_HEIGHT / 2. - layout.top).clamp(0., h);
    let from_center = (center - h / 2.).abs();
    let closed_ratio = if opening { 0.50 } else { 0.15 };
    let closed = (h * closed_ratio).max(h * (2. * closed_ratio - 1.) + 2. * from_center);
    let opened = h + 2. * from_center;
    let span = closed + (opened - closed) * reveal.clamp(0., 1.);
    let start = (center - span / 2.).max(0.);
    let end = (center + span / 2.).min(h);
    (start, (end - start).max(0.))
}

fn fluent_ease(progress: f32) -> f32 {
    bezier(progress, (0., 0.), (0., 1.))
}

struct PopupMotion {
    from: f32,
    open: bool,
    started: Instant,
}

impl PopupMotion {
    fn panel_opacity(&self, now: Instant) -> f32 {
        if self.open {
            return 1.;
        }
        let ms = now.saturating_duration_since(self.started).as_secs_f32() * 1000.;
        1. - ((ms - 84.) / 83.).clamp(0., 1.)
    }

    fn sample(&self, now: Instant) -> (f32, bool) {
        let target = if self.open { 1. } else { 0. };
        let duration = Duration::from_millis(if self.open { 250 } else { 167 });
        let t = (now.saturating_duration_since(self.started).as_secs_f32()
            / duration.as_secs_f32())
        .min(1.);
        (self.from + (target - self.from) * fluent_ease(t), t < 1.)
    }
}

use crate::generated::animated_tracks::ANIMATED_CHEVRON_DOWN_SMALL_VISUAL_SOURCE as CHEVRON;

// Project the WinUI 48-unit visual into the GPUI 12-DIP glyph slot.
fn chevron_offset(progress: f32) -> f32 {
    let value = CHEVRON
        .track("OffsetVector2Animation_0")
        .expect("generated chevron track")
        .sample(progress);
    (value[1] - 24.) / 4.
}

struct State {
    trigger_hovered: bool,
    trigger_pressed: bool,
    keyboard_pressed: bool,
    glyph_started: Option<Instant>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    open: bool,
    active: usize,
    layout: Option<PopupLayout>,
    motion: Option<PopupMotion>,
    press: Option<(usize, Instant)>,
    trigger_bounds: Option<Bounds<Pixels>>,
}

impl State {
    fn opacity(&self, now: Instant) -> (f32, bool) {
        self.motion
            .as_ref()
            .map_or((if self.open { 1. } else { 0. }, false), |m| m.sample(now))
    }

    fn set_open(&mut self, open: bool, reduce: bool, now: Instant) {
        if self.open == open {
            return;
        }
        let from = self.opacity(now).0;
        self.open = open;
        self.motion = (!reduce).then_some(PopupMotion {
            from,
            open,
            started: now,
        });
    }

    fn open_at(&mut self, count: usize, selected: usize, window: &mut Window, cx: &mut App) {
        let layout = PopupLayout::new(count, selected, f32::from(window.viewport_size().height));
        self.active = selected;
        self.press = None;
        self.layout = Some(layout);
        self.scroll.set_offset(point(px(0.), px(layout.scroll)));
        self.set_open(true, cx.reduce_motion(), Instant::now());
        window.focus(&self.focus, cx);
    }
}

type SelectHandler<Id> = Rc<dyn Fn(Id, &mut Window, &mut App)>;

/// Non-editable, controlled single selection. The app owns the selected ID.
#[derive(IntoElement)]
pub struct ComboBox<Id: Clone + Eq + 'static> {
    id: ElementId,
    header: SharedString,
    show_header: bool,
    items: Vec<ComboBoxItem<Id>>,
    selected: Option<Id>,
    placeholder: SharedString,
    width: Pixels,
    enabled: bool,
    theme: ComboBoxTheme,
    on_selection_changed: Option<SelectHandler<Id>>,
}

impl<Id: Clone + Eq + 'static> ComboBox<Id> {
    pub fn new(id: impl Into<ElementId>, header: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            header: header.into(),
            show_header: true,
            items: Vec::new(),
            selected: None,
            placeholder: rust_i18n::t!("select_an_option").into_owned().into(),
            width: px(200.),
            enabled: true,
            theme: ComboBoxTheme::dark(),
            on_selection_changed: None,
        }
    }

    pub fn show_header(mut self, visible: bool) -> Self {
        self.show_header = visible;
        self
    }

    pub fn items(mut self, items: impl IntoIterator<Item = ComboBoxItem<Id>>) -> Self {
        self.items.extend(items);
        self
    }

    pub fn selected(mut self, selected: Option<Id>) -> Self {
        self.selected = selected;
        self
    }

    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = width.max(px(64.));
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn theme(mut self, theme: ComboBoxTheme) -> Self {
        self.theme = theme;
        self
    }

    pub fn on_selection_changed(
        mut self,
        handler: impl Fn(Id, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_selection_changed = Some(Rc::new(handler));
        self
    }
}

impl<Id: Clone + Eq + 'static> RenderOnce for ComboBox<Id> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            header,
            show_header,
            items,
            selected,
            placeholder,
            width,
            enabled,
            theme,
            on_selection_changed,
        } = self;
        let count = items.len();
        let enabled = enabled && count > 0;
        let selected = items
            .iter()
            .position(|item| selected.as_ref() == Some(&item.id));
        let initial = selected.unwrap_or(0);
        let value = selected.map_or(placeholder, |i| items[i].label.clone());
        let ids: Vec<_> = items.iter().map(|item| item.id.clone()).collect();
        let state = window.use_keyed_state(id.clone(), cx, |_, cx| {
            Rc::new(RefCell::new(State {
                focus: cx.focus_handle().tab_stop(true),
                glyph_started: None,
                trigger_hovered: false,
                trigger_pressed: false,
                keyboard_pressed: false,
                scroll: ScrollHandle::new(),
                open: false,
                active: 0,
                layout: None,
                motion: None,
                press: None,
                trigger_bounds: None,
            }))
        });
        let now = Instant::now();
        let reduce = cx.reduce_motion();
        let (open, active, layout, alpha, focus, scroll, press, chevron_y, panel_opacity) = {
            let mut state = state.read(cx).borrow_mut();
            if !enabled {
                state.open = false;
                state.motion = None;
                state.press = None;
            }
            if reduce {
                state.motion = None;
                state.press = None;
            }
            let chevron_y = if enabled && !reduce {
                state.glyph_started.map_or(0., |start| {
                    let t = now.saturating_duration_since(start).as_secs_f32() / CHEVRON.duration();
                    if t < 1. {
                        window.request_animation_frame();
                    }
                    chevron_offset(t)
                })
            } else {
                0.
            };
            let (alpha, moving) = state.opacity(now);
            if moving {
                window.request_animation_frame();
            }
            if !state.open && !moving {
                state.layout = None;
            }
            let press = state.press.map(|(row, since)| {
                (
                    row,
                    (now.saturating_duration_since(since).as_secs_f32() / 0.167).min(1.),
                )
            });
            if press.is_some_and(|(_, t)| t < 1.) && state.layout.is_some() {
                window.request_animation_frame();
            }
            (
                state.open,
                state.active,
                state.layout,
                alpha,
                state.focus.clone(),
                state.scroll.clone(),
                press,
                chevron_y,
                state
                    .motion
                    .as_ref()
                    .map_or(1., |motion| motion.panel_opacity(now)),
            )
        };
        let (field_background, field_border, field_text, keyboard_focus) = {
            let mut state = state.read(cx).borrow_mut();
            let focused = state.focus.is_focused(window);
            if !focused {
                state.keyboard_pressed = false;
            }
            if !enabled || !window.is_window_active() {
                state.trigger_hovered = false;
                state.trigger_pressed = false;
                state.keyboard_pressed = false;
            }
            let keyboard_focus = enabled && focused && window.last_input_was_keyboard() && !open;
            let pressed =
                state.keyboard_pressed || (state.trigger_pressed && state.trigger_hovered);
            let bg = if !enabled {
                theme.field_disabled
            } else if pressed {
                theme.field_pressed
            } else if state.trigger_hovered {
                theme.field_hover
            } else {
                theme.field
            };
            let border = if !enabled || pressed {
                ControlBorder::Solid(theme.field_border)
            } else {
                ControlBorder::Elevation {
                    base: theme.field_border,
                    edge: theme.field_border_emphasis,
                    from_bottom: theme.field_elevation_bottom,
                }
            };
            let fg = if !enabled {
                theme.text_disabled
            } else if pressed && !keyboard_focus && selected.is_none() {
                theme.text_tertiary
            } else if selected.is_none() || (pressed && !keyboard_focus) {
                theme.text_secondary
            } else {
                theme.text
            };
            (bg, border, fg, keyboard_focus)
        };
        let focus_visual = keyboard_focus.then_some(FocusVisual {
            primary: theme.focus,
            secondary: None,
            radius: Some(7.),
            margin: -4.,
        });
        let pointer_hover = state.clone();
        let pointer_down = state.clone();
        let pointer_up = state.clone();
        let pointer_up_out = state.clone();
        let key_release = state.clone();
        let toggle_state = state.clone();
        let keyboard_state = state.clone();
        let bounds_state = state.clone();
        let selection_handler = on_selection_changed.clone();
        let trigger = div()
            .id("combobox-trigger")
            .role(Role::ComboBox)
            .aria_label(header.clone())
            .aria_expanded(open)
            .relative()
            .w(width)
            .h(px(TRIGGER_HEIGHT))
            .rounded(px(4.))
            .border_1()
            .border_color(gpui::rgba(0))
            .text_color(field_text)
            .flex()
            .items_center()
            .justify_between()
            .pl(px(11.))
            .pr(px(14.))
            .gap(px(8.))
            .text_size(px(14.))
            .child(control_chrome(
                field_background,
                field_border,
                4.,
                focus_visual,
            ))
            .when(keyboard_focus && selected.is_some(), |el| {
                el.child(
                    div()
                        .absolute()
                        .left(px(1.))
                        .top(px(8.))
                        .w(px(3.))
                        .h(px(16.))
                        .rounded(px(1.5))
                        .bg(theme.accent),
                )
            })
            .child(div().min_w_0().truncate().child(value))
            .child(
                div()
                    .relative()
                    .top(px(chevron_y))
                    .text_size(px(12.))
                    .child(if cfg!(target_os = "windows") {
                        gpui::div()
                            .font_family("Segoe Fluent Icons")
                            .child("\u{e70d}")
                            .into_any_element()
                    } else {
                        div().child("\u{2304}").into_any_element()
                    }),
            )
            .child(
                canvas(
                    move |bounds, _, cx| {
                        bounds_state.read(cx).borrow_mut().trigger_bounds = Some(bounds);
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .when(enabled, |el| {
                el.track_focus(&focus)
                    .tab_stop(true)
                    .on_hover(move |hovered, window, cx| {
                        pointer_hover.read(cx).borrow_mut().trigger_hovered = *hovered;
                        window.refresh();
                    })
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        let mut state = pointer_down.read(cx).borrow_mut();
                        state.trigger_pressed = true;
                        state.trigger_hovered = true;
                        window.refresh();
                    })
                    .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                        pointer_up.read(cx).borrow_mut().trigger_pressed = false;
                        window.refresh();
                    })
                    .on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
                        pointer_up_out.read(cx).borrow_mut().trigger_pressed = false;
                        window.refresh();
                    })
                    .on_key_up(move |event, window, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            key_release.read(cx).borrow_mut().keyboard_pressed = false;
                            window.refresh();
                        }
                    })
                    .on_click(move |event, window, cx| {
                        let choice = {
                            let shared = toggle_state.read(cx).clone();
                            let mut state = shared.borrow_mut();
                            state.glyph_started = (!cx.reduce_motion()).then(Instant::now);
                            if state.open {
                                let choice = if matches!(event, gpui::ClickEvent::Keyboard(_))
                                    && Some(state.active) != selected
                                {
                                    ids.get(state.active).cloned()
                                } else {
                                    None
                                };
                                state.set_open(false, cx.reduce_motion(), Instant::now());
                                choice
                            } else {
                                state.open_at(count, initial, window, cx);
                                None
                            }
                        };
                        if let (Some(choice), Some(handler)) = (choice, &selection_handler) {
                            handler(choice, window, cx);
                        }
                        window.refresh();
                    })
                    .on_key_down(move |event, window, cx| {
                        let shared = keyboard_state.read(cx).clone();
                        let mut state = shared.borrow_mut();
                        match event.keystroke.key.as_str() {
                            "enter" | "space" => {
                                state.keyboard_pressed = true;
                            }
                            "escape" | "tab" if state.open => {
                                state.set_open(false, cx.reduce_motion(), Instant::now());
                                if event.keystroke.key.as_str() == "escape" {
                                    cx.stop_propagation();
                                }
                            }
                            "up" | "down" | "home" | "end" => {
                                if !state.open {
                                    state.open_at(count, initial, window, cx);
                                } else {
                                    state.active = match event.keystroke.key.as_str() {
                                        "up" => state.active.saturating_sub(1),
                                        "down" => (state.active + 1).min(count - 1),
                                        "home" => 0,
                                        _ => count - 1,
                                    };
                                    state.scroll.scroll_to_item(state.active);
                                }
                                cx.stop_propagation();
                            }
                            _ => return,
                        }
                        window.refresh();
                    })
            });
        let control = div()
            .id((id, "combo"))
            .relative()
            .flex()
            .child(trigger)
            .when_some(layout, |el, layout| {
                let dismiss_state = state.clone();
                let mut rows = div()
                    .id("combobox-options")
                    .flex()
                    .flex_col()
                    .py(px(4.))
                    .overflow_y_scroll()
                    .track_scroll(&scroll);
                for (i, item) in items.into_iter().enumerate() {
                    let selected = selected == Some(i);
                    let pick = on_selection_changed.clone();
                    let choose_state = state.clone();
                    let press_state = state.clone();
                    let pill = press
                        .filter(|(row, _)| *row == i)
                        .map_or(16., |(_, progress)| {
                            16. * (1. - 0.375 * fluent_ease(progress))
                        });
                    rows = rows.child(
                        div()
                            .id(("combobox-row", i))
                            .role(Role::ListBoxOption)
                            .aria_label(item.label.clone())
                            .aria_selected(selected)
                            .relative()
                            .h(px(ROW_HEIGHT))
                            .mx(px(5.))
                            .my(px(2.))
                            .flex_shrink_0()
                            .rounded(px(3.))
                            .flex()
                            .items_center()
                            .px(px(11.))
                            .when((open && i == active) || selected, |el| {
                                el.bg(theme.option_hover)
                            })
                            .when(selected, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .top(px((ROW_HEIGHT - pill) / 2.))
                                        .w(px(3.))
                                        .h(px(pill))
                                        .rounded(px(1.5))
                                        .bg(theme.accent),
                                )
                            })
                            .when(open, |el| {
                                el.hover(move |el| {
                                    el.bg(if selected {
                                        theme.option_pressed
                                    } else {
                                        theme.option_hover
                                    })
                                })
                                .active(move |el| {
                                    el.bg(if selected {
                                        theme.option_hover
                                    } else {
                                        theme.option_pressed
                                    })
                                    .text_color(theme.text_secondary)
                                })
                                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                    if !cx.reduce_motion() {
                                        press_state.read(cx).borrow_mut().press =
                                            Some((i, Instant::now()));
                                        window.refresh();
                                    }
                                })
                                .on_click(move |_, window, cx| {
                                    choose_state.read(cx).borrow_mut().set_open(
                                        false,
                                        cx.reduce_motion(),
                                        Instant::now(),
                                    );
                                    if !selected && let Some(handler) = &pick {
                                        handler(item.id.clone(), window, cx);
                                    }
                                    window.refresh();
                                })
                            })
                            .child(div().truncate().child(item.label)),
                    );
                }
                let (clip_top, clip_height) = popup_clip(layout, alpha, open);
                let popup = div()
                    .id("combobox-popup")
                    .role(Role::ListBox)
                    .w(width)
                    .absolute()
                    .top(px(clip_top))
                    .left_0()
                    .h(px(clip_height))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme.popup_border)
                    .bg(theme.popup)
                    .text_color(theme.text)
                    .text_size(px(14.))
                    .overflow_hidden()
                    .shadow_md()
                    .opacity(panel_opacity)
                    .when(open, |el| {
                        el.occlude().on_mouse_down_out(move |event, window, cx| {
                            let mut state = dismiss_state.read(cx).borrow_mut();
                            if state
                                .trigger_bounds
                                .is_some_and(|bounds| bounds.contains(&event.position))
                            {
                                return;
                            }
                            state.set_open(false, cx.reduce_motion(), Instant::now());
                            window.refresh();
                        })
                    })
                    .child(
                        div()
                            .absolute()
                            .top(px(-clip_top))
                            .left_0()
                            .w_full()
                            .h(px(layout.height))
                            .child(rows.size_full()),
                    );
                let slot = div().relative().w(width).h(px(layout.height)).child(popup);
                el.child(deferred(
                    anchored()
                        .offset(point(px(0.), px(layout.top)))
                        .snap_to_window_with_margin(px(8.))
                        .child(slot),
                ))
            });
        div()
            .w(width)
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_color(theme.text)
            .text_size(px(14.))
            .when(show_header && !header.is_empty(), |el| el.child(header))
            .child(control)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_aligns_selected_row_and_keeps_long_lists_bounded() {
        let layout = PopupLayout::new(3, 1, 620.);
        assert_eq!(
            layout.top + POPUP_INSET + ROW_STRIDE + 2. + ROW_HEIGHT / 2.,
            16.
        );
        let tall = PopupLayout::new(40, 30, 340.);
        assert_eq!(tall.height, 316.);
        assert!(tall.scroll < 0.);
    }

    #[test]
    fn chevron_returns_to_rest_after_passing_both_keyframes() {
        assert_eq!(chevron_offset(0.), 0.);
        assert!((chevron_offset(10. / 29.) - 1.875).abs() < 0.001);
        assert!((chevron_offset(15. / 29.) + 0.75).abs() < 0.001);
        assert_eq!(chevron_offset(1.), 0.);
    }

    #[test]
    fn popup_reveals_from_selected_row_without_resizing_options() {
        let centered = PopupLayout {
            height: 120.,
            top: -44.,
            scroll: 0.,
        };
        assert_eq!(popup_clip(centered, 0., true), (30., 60.));
        assert_eq!(popup_clip(centered, 1., true), (0., 120.));
        let near_top = PopupLayout {
            height: 120.,
            top: -7.,
            scroll: 0.,
        };
        let (start, height) = popup_clip(near_top, 0., true);
        assert_eq!(start, 0.);
        assert!(height > 23. && height < 120.);
        let (start, height) = popup_clip(near_top, 0., false);
        assert!(start < 23. && start + height > 23.);
    }

    #[test]
    fn close_fade_only_starts_after_the_clip_has_started_to_contract() {
        let now = Instant::now();
        let close = PopupMotion {
            from: 1.,
            open: false,
            started: now,
        };
        assert_eq!(close.panel_opacity(now + Duration::from_millis(80)), 1.);
        assert!(close.panel_opacity(now + Duration::from_millis(125)) < 1.);
        assert_eq!(close.panel_opacity(now + Duration::from_millis(167)), 0.);
    }

    #[test]
    fn popup_opens_in_250ms_and_closes_in_167ms() {
        let now = Instant::now();
        let open = PopupMotion {
            from: 0.,
            open: true,
            started: now,
        };
        assert_eq!(open.sample(now), (0., true));
        assert_eq!(open.sample(now + Duration::from_millis(250)), (1., false));
        let close = PopupMotion {
            from: 1.,
            open: false,
            started: now,
        };
        assert_eq!(close.sample(now + Duration::from_millis(167)), (0., false));
    }
}
