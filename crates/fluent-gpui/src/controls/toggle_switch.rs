use crate::generated::control_resources::{
    FAST_MS, SWITCH_GAP, SWITCH_H, SWITCH_KNOB, SWITCH_TRAVEL, SWITCH_W, toggle_knob_motion,
    toggle_paint,
};
use crate::primitives::colors::primary;
use crate::primitives::colors::system_fallback_accent;
use crate::primitives::control_chrome::focus_outline;
use crate::primitives::interaction::Pointer;
use crate::primitives::motion::Motion;
use gpui::{
    App, DispatchPhase, ElementId, IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent, Rgba,
    Role, SharedString, Toggled, Window, canvas, div, prelude::*, px, rgba,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

fn switch_position(on: bool, horizontal_delta: f32) -> f32 {
    (f32::from(on) + horizontal_delta / SWITCH_TRAVEL).clamp(0., 1.)
}

fn switch_crossed_midpoint(on: bool, position: f32) -> bool {
    if on { position <= 0.5 } else { position >= 0.5 }
}

type OnToggle = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Controlled Fluent switch, with source-generated geometry and brush states.
#[derive(IntoElement)]
pub struct ToggleSwitch {
    id: ElementId,
    label: SharedString,
    label_first: bool,
    state_labels: Option<[SharedString; 2]>,
    on: bool,
    enabled: bool,
    light: bool,
    accent: Option<Rgba>,
    changed: Option<OnToggle>,
}

impl ToggleSwitch {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            label_first: false,
            state_labels: None,
            on: false,
            enabled: true,
            light: false,
            accent: None,
            changed: None,
        }
    }
    pub(super) fn label_first(mut self) -> Self {
        self.label_first = true;
        self
    }
    pub fn state_labels(
        mut self,
        off: impl Into<SharedString>,
        on: impl Into<SharedString>,
    ) -> Self {
        self.state_labels = Some([off.into(), on.into()]);
        self
    }
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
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
    pub fn on_changed(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.changed = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for ToggleSwitch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let on = self.on;
        let state = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| {
                Rc::new(RefCell::new(Pointer::new(
                    cx.focus_handle().tab_stop(true),
                    f32::from(on),
                    SWITCH_KNOB,
                )))
            })
            .read(cx)
            .clone();
        let (focus, visual, position, width, height, moving) = {
            let mut input = state.borrow_mut();
            if !self.enabled || !window.is_window_active() {
                input.hovered = false;
                input.pressed = false;
                input.switch_start = None;
                input.switch_drag = None;
            }
            let visual = input.visual(self.enabled);
            let [width_motion, height_motion] = toggle_knob_motion(visual);
            let now = Instant::now();
            let (p, a) = if let Some(dragged) = input.switch_drag {
                (dragged, false)
            } else {
                input
                    .position
                    .update(f32::from(on), now, FAST_MS, cx.reduce_motion())
            };
            let (w, b) = input.width.apply(width_motion, now, cx.reduce_motion());
            let (h, c) = input.height.apply(height_motion, now, cx.reduce_motion());
            (input.focus.clone(), visual, p, w, h, a || b || c)
        };
        if moving {
            window.request_animation_frame();
        }
        let [fill, stroke, ink] = toggle_paint(
            on,
            visual,
            self.light,
            self.accent
                .unwrap_or_else(|| system_fallback_accent(self.light)),
        );
        let focused = self.enabled && focus.is_focused(window) && window.last_input_was_keyboard();
        let over = state.clone();
        let down = state.clone();
        let up = state.clone();
        let out = state.clone();
        let click = state.clone();
        let measure = state.clone();
        let drag = state;
        let drag_changed = self.changed.clone();
        div()
            .id(self.id)
            .role(Role::Switch)
            .aria_label(self.label.clone())
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .relative()
            .flex()
            .items_center()
            .when(self.label_first, |row| row.flex_row_reverse())
            .gap(px(SWITCH_GAP))
            .min_h(px(32.))
            .text_size(px(14.))
            .text_color(if self.enabled {
                primary(self.light)
            } else if self.light {
                rgba(0x0000005c)
            } else {
                rgba(0xffffff5d)
            })
            .child(
                div()
                    .relative()
                    .w(px(SWITCH_W))
                    .h(px(SWITCH_H))
                    .rounded(px(SWITCH_H / 2.))
                    .border_1()
                    .border_color(stroke)
                    .bg(fill)
                    .flex_shrink_0()
                    .child(
                        div()
                            .absolute()
                            .left(px(9.5 + (SWITCH_TRAVEL + 1.) * position - width / 2. - 1.))
                            .top(px((SWITCH_H - height) / 2. - 1.))
                            .w(px(width))
                            .h(px(height))
                            .rounded(px(height / 2.))
                            .bg(ink),
                    )
                    .child(
                        canvas(
                            move |bounds, _, _| measure.borrow_mut().bounds = Some(bounds),
                            move |_, (), window, _| {
                                if drag.borrow().switch_start.is_none() {
                                    return;
                                }
                                let moved = drag.clone();
                                let released = drag.clone();
                                let changed = drag_changed.clone();
                                window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, _| {
                                    if phase != DispatchPhase::Capture {
                                        return;
                                    }
                                    let mut input = moved.borrow_mut();
                                    if let Some(start) = input.switch_start {
                                        let dx = f32::from(e.position.x - start);
                                        if dx != 0. || input.switch_drag.is_some() {
                                            input.switch_drag = Some(switch_position(on, dx));
                                            w.refresh();
                                        }
                                    }
                                });
                                window.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
                                    if phase != DispatchPhase::Capture
                                        || e.button != MouseButton::Left
                                    {
                                        return;
                                    }
                                    let toggled = {
                                        let mut input = released.borrow_mut();
                                        input.switch_start = None;
                                        input.pressed = false;
                                        input.switch_drag.take().is_some_and(|value| {
                                            input.suppress_switch_click = true;
                                            input.position = Motion::new(value, Instant::now());
                                            switch_crossed_midpoint(on, value)
                                        })
                                    };
                                    if toggled && let Some(f) = &changed {
                                        f(!on, w, cx);
                                    }
                                    w.refresh();
                                });
                            },
                        )
                        .absolute()
                        .inset_0(),
                    ),
            )
            .child(
                self.state_labels
                    .map_or(self.label, |labels| labels[usize::from(on)].clone()),
            )
            .when(focused, |el| el.child(focus_outline(self.light, -3., -3.)))
            .when(self.enabled, |el| {
                el.track_focus(&focus)
                    .tab_stop(true)
                    .on_hover(move |b, w, _| {
                        over.borrow_mut().hovered = *b;
                        w.refresh();
                    })
                    .on_mouse_down(MouseButton::Left, move |e, w, _| {
                        let mut input = down.borrow_mut();
                        input.pressed = true;
                        input.suppress_switch_click = false;
                        if input.bounds.is_some_and(|b| b.contains(&e.position)) {
                            input.switch_start = Some(e.position.x);
                        }
                        w.refresh();
                    })
                    .on_mouse_up(MouseButton::Left, move |_, w, _| {
                        up.borrow_mut().pressed = false;
                        w.refresh();
                    })
                    .on_mouse_up_out(MouseButton::Left, move |_, w, _| {
                        out.borrow_mut().pressed = false;
                        w.refresh();
                    })
                    .when_some(self.changed, |el, f| {
                        el.on_click(move |event, w, cx| {
                            let skip = matches!(event, gpui::ClickEvent::Mouse(_))
                                && click.borrow().suppress_switch_click;
                            if !skip {
                                f(!on, w, cx);
                            }
                        })
                    })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated::control_resources::{info_paint, slider_paint};
    use crate::primitives::interaction::InteractionVisualState as V;
    use gpui::rgb;
    #[test]
    fn switch_preserves_non_square_pressed_shape_and_theme_accent_is_not_collapsed() {
        let [width, height] = toggle_knob_motion(V::Pressed);
        assert_eq!((width.target, height.target), (17., 14.));
        assert_eq!(width.duration_ms, 83);
        assert_eq!(toggle_knob_motion(V::Disabled)[0].duration_ms, 250);
        let toned = rgb(0x123456);
        let raw = rgb(0x654321);
        assert_eq!(info_paint(false, toned, raw)[0], toned);
        assert_eq!(info_paint(true, toned, raw)[0], raw);
    }

    #[test]
    fn switch_drag_uses_the_upstream_midpoint_in_both_directions() {
        assert!(!switch_crossed_midpoint(false, switch_position(false, 9.)));
        assert!(switch_crossed_midpoint(false, switch_position(false, 10.)));
        assert!(!switch_crossed_midpoint(true, switch_position(true, -9.)));
        assert!(switch_crossed_midpoint(true, switch_position(true, -10.)));
        assert_eq!(switch_position(true, -500.), 0.);
    }

    #[test]
    fn source_paint_is_theme_and_state_specific() {
        let a = rgb(0x123456);
        assert_eq!(toggle_paint(true, V::Normal, true, a)[0], a);
        assert_ne!(
            toggle_paint(false, V::Normal, true, a)[1],
            toggle_paint(false, V::Normal, false, a)[1]
        );
        assert_ne!(
            slider_paint(V::Normal, false, a)[1],
            slider_paint(V::Disabled, false, a)[1]
        );
    }
}
