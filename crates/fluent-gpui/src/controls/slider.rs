use crate::generated::control_resources::{
    SLIDER_CORE, SLIDER_H, SLIDER_POST, SLIDER_PRE, SLIDER_THUMB, SLIDER_THUMB_MARGIN,
    SLIDER_THUMB_RADIUS, SLIDER_TRACK, SLIDER_TRACK_RADIUS, slider_paint, slider_thumb_motion,
};
use crate::primitives::colors::system_fallback_accent;
use crate::primitives::control_chrome::focus_outline;
use crate::primitives::interaction::InteractionVisualState as V;
use crate::primitives::interaction::Pointer;
use gpui::{
    App, Bounds, DispatchPhase, ElementId, IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent,
    Pixels, Rgba, Role, SharedString, Window, canvas, div, fill, point, prelude::*, px, size,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

type OnValue = Rc<dyn Fn(f32, &mut Window, &mut App)>;

#[derive(Clone, Copy)]
struct Range {
    min: f32,
    max: f32,
    step: f32,
}
impl Range {
    fn new(min: f32, max: f32, step: f32) -> Self {
        let min = if min.is_finite() { min } else { 0. };
        let max = if max.is_finite() { max.max(min) } else { min };
        let step = if step.is_finite() && step > 0. {
            step
        } else {
            1.
        };
        Self { min, max, step }
    }
    fn snap(self, x: f32) -> f32 {
        if !x.is_finite() {
            return self.min;
        }
        if x <= self.min {
            return self.min;
        }
        if x >= self.max {
            return self.max;
        }
        (self.min + ((x - self.min) / self.step).round() * self.step).clamp(self.min, self.max)
    }
    fn fraction(self, value: f32) -> f32 {
        if self.max > self.min {
            (self.snap(value) - self.min) / (self.max - self.min)
        } else {
            0.
        }
    }
    fn changed_at(
        self,
        x: Pixels,
        bounds: Bounds<Pixels>,
        last: &Cell<Option<f32>>,
    ) -> Option<f32> {
        let next = self.at(x, bounds);
        (last.replace(Some(next)) != Some(next)).then_some(next)
    }
    fn at(self, x: Pixels, bounds: Bounds<Pixels>) -> f32 {
        let thumb_half = SLIDER_THUMB / 2.;
        let travel = (f32::from(bounds.size.width) - SLIDER_THUMB).max(1.);
        let t = ((f32::from(x - bounds.origin.x) - thumb_half) / travel).clamp(0., 1.);
        self.snap(self.min + t * (self.max - self.min))
    }
}

/// Controlled horizontal slider. The consumer decides what a change does.
#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    label: SharedString,
    range: Range,
    value: f32,
    enabled: bool,
    light: bool,
    accent: Option<Rgba>,
    changed: Option<OnValue>,
    drag_value: Option<OnValue>,
    drag_changed: Option<Rc<dyn Fn(bool, &mut Window, &mut App)>>,
    fill: bool,
    keyboard_step: Option<f32>,
}
impl Slider {
    /// Read-only hardware indicator using the same rail and fill as a resting slider.
    pub fn level_bar(fraction: f32, light: bool, accent: Rgba) -> gpui::Div {
        let [track, selected, _] = slider_paint(V::Normal, light, accent);
        div()
            .relative()
            .w_full()
            .h(px(SLIDER_TRACK))
            .rounded(px(SLIDER_TRACK_RADIUS))
            .bg(track)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .w(gpui::relative(fraction.clamp(0., 1.)))
                    .rounded(px(SLIDER_TRACK_RADIUS))
                    .bg(selected),
            )
    }

    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            range: Range::new(0., 100., 1.),
            value: 0.,
            enabled: true,
            light: false,
            accent: None,
            changed: None,
            drag_value: None,
            drag_changed: None,
            fill: false,
            keyboard_step: None,
        }
    }
    pub fn range(mut self, min: f32, max: f32, step: f32) -> Self {
        self.range = Range::new(min, max, step);
        self
    }
    pub fn value(mut self, value: f32) -> Self {
        self.value = value;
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
    pub fn fill_width(mut self) -> Self {
        self.fill = true;
        self
    }
    pub fn keyboard_step(mut self, step: f32) -> Self {
        self.keyboard_step = Some(step);
        self
    }
    /// Override on_changed for pointer motion and the final release position.
    pub fn on_drag_value(mut self, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.drag_value = Some(Rc::new(f));
        self
    }
    pub fn on_drag_changed(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.drag_changed = Some(Rc::new(f));
        self
    }
    pub fn on_changed(mut self, changed: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.changed = Some(Rc::new(changed));
        self
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (state, last_pointer) = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| {
                (
                    Rc::new(RefCell::new(Pointer::new(
                        cx.focus_handle().tab_stop(true),
                        0.,
                        SLIDER_CORE
                            * slider_thumb_motion(if self.enabled {
                                V::Normal
                            } else {
                                V::Disabled
                            })
                            .target,
                    ))),
                    Rc::new(Cell::new(None::<f32>)),
                )
            })
            .read(cx)
            .clone();
        let (focus, visual, core, moving) = {
            let mut input = state.borrow_mut();
            if !self.enabled || !window.is_window_active() {
                input.dragging = false;
                input.hovered = false;
            }
            let visual = input.visual(self.enabled);
            let mut motion = slider_thumb_motion(visual);
            motion.target *= SLIDER_CORE;
            let (core, moving) = input
                .width
                .apply(motion, Instant::now(), cx.reduce_motion());
            (input.focus.clone(), visual, core, moving)
        };
        if moving {
            window.request_animation_frame();
        }
        let [track, selected, outer] = slider_paint(
            visual,
            self.light,
            self.accent
                .unwrap_or_else(|| system_fallback_accent(self.light)),
        );
        let range = self.range;
        debug_assert_eq!(SLIDER_H, SLIDER_PRE + SLIDER_TRACK + SLIDER_POST);
        let value = range.snap(self.value);
        let ratio = range.fraction(value);
        let focused = self.enabled && focus.is_focused(window) && window.last_input_was_keyboard();
        let enabled = self.enabled;
        let hover = state.clone();
        let pressed = state.clone();
        let start_cb = self.changed.clone();
        let drag_cb = self.drag_value.or_else(|| self.changed.clone());
        let start_value = last_pointer.clone();
        let keys = self.changed;
        let drag_start = self.drag_changed.clone();
        let drag_end = self.drag_changed;
        let keyboard_step = self.keyboard_step.unwrap_or(range.step);
        let down_focus = focus.clone();
        let recorder = state.clone();
        div()
            .id(self.id)
            .role(Role::Slider)
            .aria_label(self.label)
            .aria_min_numeric_value(range.min.into())
            .aria_max_numeric_value(range.max.into())
            .aria_numeric_value_step(range.step.into())
            .aria_numeric_value(value.into())
            .relative()
            .w(px(240.))
            .when(self.fill, |el| el.w_full())
            .h(px(SLIDER_H))
            .flex_shrink_0()
            .when(focused, |el| el.child(focus_outline(self.light, -14., -6.)))
            .when(enabled, |el| {
                el.track_focus(&focus)
                    .tab_stop(true)
                    .on_hover(move |b, w, _| {
                        hover.borrow_mut().hovered = *b;
                        w.refresh();
                    })
                    .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                        let bounds = {
                            let mut s = pressed.borrow_mut();
                            s.dragging = true;
                            s.bounds
                        };
                        down_focus.focus(w, cx);
                        if let Some(f) = &drag_start {
                            f(true, w, cx);
                        }
                        if let (Some(bounds), Some(cb)) = (bounds, &start_cb) {
                            let next = range.at(e.position.x, bounds);
                            start_value.set(Some(next));
                            cb(next, w, cx);
                        }
                        w.refresh();
                    })
                    .on_key_down(move |e, w, cx| {
                        let amount = match e.keystroke.key.as_str() {
                            "left" | "down" => value - keyboard_step,
                            "right" | "up" => value + keyboard_step,
                            "home" => range.min,
                            "end" => range.max,
                            "pageup" => value + 10. * range.step,
                            "pagedown" => value - 10. * range.step,
                            _ => return,
                        };
                        if let Some(f) = &keys {
                            f(range.snap(amount), w, cx);
                        }
                        cx.stop_propagation();
                    })
            })
            .child(
                canvas(
                    move |bounds, _, _| recorder.borrow_mut().bounds = Some(bounds),
                    move |bounds, (), window, _| {
                        let y = bounds.origin.y + bounds.size.height / 2.;
                        let track_width = f32::from(bounds.size.width);
                        let start = bounds.origin.x;
                        let thumb_travel = (track_width - SLIDER_THUMB).max(0.);
                        let thumb_start = start + px(SLIDER_THUMB / 2.);
                        let thumb_extent = SLIDER_THUMB - 2. * SLIDER_THUMB_MARGIN;
                        let paint =
                            |w: &mut Window, x, y, width: f32, height: f32, color, radius| {
                                if width > 0. {
                                    w.paint_quad(
                                        fill(
                                            Bounds::new(point(x, y), size(px(width), px(height))),
                                            color,
                                        )
                                        .corner_radii(px(radius)),
                                    );
                                }
                            };
                        paint(
                            window,
                            start,
                            y - px(SLIDER_TRACK / 2.),
                            track_width,
                            SLIDER_TRACK,
                            track,
                            SLIDER_TRACK_RADIUS,
                        );
                        paint(
                            window,
                            start,
                            y - px(SLIDER_TRACK / 2.),
                            f32::from(thumb_start - start) + thumb_travel * ratio,
                            SLIDER_TRACK,
                            selected,
                            SLIDER_TRACK_RADIUS,
                        );
                        let thumb = thumb_start + px(thumb_travel * ratio);
                        paint(
                            window,
                            thumb - px(thumb_extent / 2.),
                            y - px(thumb_extent / 2.),
                            thumb_extent,
                            thumb_extent,
                            outer,
                            SLIDER_THUMB_RADIUS,
                        );
                        paint(
                            window,
                            thumb - px(core / 2.),
                            y - px(core / 2.),
                            core,
                            core,
                            selected,
                            core / 2.,
                        );
                        if enabled {
                            let pointer = state.clone();
                            let cb = drag_cb.clone();
                            let last = last_pointer.clone();
                            let end = drag_end.clone();
                            let track =
                                move |x: Pixels, released: bool, w: &mut Window, cx: &mut App| {
                                    let bounds = {
                                        let mut input = pointer.borrow_mut();
                                        if !input.dragging {
                                            return;
                                        }
                                        input.dragging = !released;
                                        input.bounds
                                    };
                                    if let (Some(bounds), Some(cb)) = (bounds, &cb)
                                        && let Some(next) = range.changed_at(x, bounds, &last)
                                    {
                                        cb(next, w, cx);
                                    }
                                    if released {
                                        if let Some(f) = &end {
                                            f(false, w, cx);
                                        }
                                        w.refresh();
                                    }
                                };
                            let motion = track.clone();
                            window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                                if phase == DispatchPhase::Capture {
                                    motion(
                                        e.position.x,
                                        e.pressed_button != Some(MouseButton::Left),
                                        w,
                                        cx,
                                    );
                                }
                            });
                            window.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
                                if phase == DispatchPhase::Capture && e.button == MouseButton::Left
                                {
                                    track(e.position.x, true, w, cx);
                                }
                            });
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::motion::Motion;
    #[test]
    fn generated_slider_states_keep_target_timing_and_easing() {
        let specs = [V::Normal, V::PointerOver, V::Pressed, V::Disabled].map(slider_thumb_motion);
        assert_eq!(specs.map(|s| s.target), [0.86, 1.167, 0.71, 1.167]);
        assert_eq!(specs.map(|s| s.duration_ms), [167, 250, 250, 167]);
        assert!(specs.iter().all(|s| s.curve == ((0., 0.), (0., 1.))));
        let t = Instant::now();
        let mut motion = Motion::new(specs[0].target, t);
        assert_eq!(motion.apply(specs[1], t, false), (0.86, true));
        let mid = t + std::time::Duration::from_millis(120);
        let presented = motion.value(mid).0;
        assert_eq!(motion.apply(specs[2], mid, false), (presented, true));
        assert!(motion.value(mid + std::time::Duration::from_millis(249)).1);
        assert_eq!(
            motion.value(mid + std::time::Duration::from_millis(250)),
            (0.71, false)
        );
    }

    #[test]
    fn slider_clamps_and_snaps_with_nonzero_minimum() {
        let r = Range::new(10., 90., 5.);
        assert_eq!(r.snap(13.), 15.);
        assert_eq!(r.snap(-10.), 10.);
        assert_eq!(r.snap(92.), 90.);
        assert_eq!(r.fraction(50.), 0.5);
        let b = Bounds::new(point(px(5.), px(0.)), size(px(118.), px(32.)));
        assert_eq!(r.at(px(64.), b), 50.);
        assert_eq!(r.at(px(114.), b), 90.);
    }

    #[test]
    fn release_uses_the_last_emitted_position_even_before_a_repaint() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(SLIDER_H)));
        let range = Range::new(0., 100., 1.);
        let last = Cell::new(Some(50.));
        assert_eq!(range.changed_at(px(100.), bounds, &last), None);
        assert_eq!(range.changed_at(px(300.), bounds, &last), Some(100.));
        assert_eq!(range.changed_at(px(200.), bounds, &last), None);
        assert_eq!(range.changed_at(px(100.), bounds, &last), Some(50.));
    }

    #[test]
    fn slider_track_and_thumb_geometry_match_the_winui_template() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(SLIDER_H)));
        let range = Range::new(0., 100., 1.);
        assert_eq!(range.at(px(SLIDER_THUMB / 2.), bounds), 0.);
        assert_eq!(range.at(px(100.), bounds), 50.);
        assert_eq!(range.at(px(200. - SLIDER_THUMB / 2.), bounds), 100.);
        assert_eq!(SLIDER_PRE, 14.); // Vertical row spacers, not horizontal insets.
        assert_eq!(SLIDER_POST, 14.);
        assert_eq!(SLIDER_THUMB / 2., 9.);
        assert_eq!(200. - SLIDER_THUMB / 2., 191.);
        assert_eq!(SLIDER_THUMB - 2. * SLIDER_THUMB_MARGIN, 22.);
        assert_eq!(SLIDER_THUMB_RADIUS, 10.);
        assert_eq!(SLIDER_TRACK_RADIUS, 2.);
    }
}
