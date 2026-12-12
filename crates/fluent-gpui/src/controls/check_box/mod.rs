use std::{cell::RefCell, time::Instant};

use gpui::{
    App, ElementId, FocusHandle, Font, FontFallbacks, IntoElement, MouseButton, PathBuilder, Rgba,
    Role, SharedString, Toggled, Window, canvas, div, font, point, prelude::*, px, rgb,
};

use crate::generated::check_box::{
    BOX_SIZE, FOCUS_MARGIN, GLYPH_SIZE, MIN_HEIGHT, MIN_WIDTH, PADDING, paint,
};
use crate::primitives::{control_chrome::focus_outline, interaction::InteractionVisualState};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CheckState {
    #[default]
    Unchecked,
    Checked,
    Indeterminate,
}

impl CheckState {
    fn toggled(self) -> Toggled {
        match self {
            Self::Unchecked => Toggled::False,
            Self::Checked => Toggled::True,
            Self::Indeterminate => Toggled::Mixed,
        }
    }

    pub fn next(self, three_state: bool) -> Self {
        match (self, three_state) {
            (Self::Unchecked, _) => Self::Checked,
            (Self::Checked, true) => Self::Indeterminate,
            _ => Self::Unchecked,
        }
    }
}

pub(crate) struct CheckPaint {
    pub outer: Rgba,
    pub outer_stroke: Rgba,
    pub fill: Rgba,
    pub stroke: Rgba,
    pub ink: Rgba,
    pub text: Rgba,
    pub mark: Option<&'static str>,
}

fn glyph(mark: &'static str, size: f32, ink: Rgba) -> impl IntoElement {
    let icons = Font {
        fallbacks: Some(FontFallbacks::from_fonts(vec!["Segoe MDL2 Assets".into()])),
        ..font("Segoe Fluent Icons")
    };
    div()
        .font(icons)
        .text_size(px(size))
        .line_height(px(size))
        .text_color(ink)
        .child(mark)
}

fn animated_tick(reveal: f32, size: f32, color: Rgba) -> impl IntoElement {
    use crate::generated::animated_tracks::ANIMATED_ACCEPT_VISUAL_SOURCE as ASSET;
    use crate::primitives::animated_track::trimmed_polyline;
    let shape = ASSET
        .polyline("Geometry_1")
        .expect("generated tick geometry");
    let points = trimmed_polyline(shape.points, reveal);
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let center = point(
                bounds.origin.x + bounds.size.width / 2.,
                bounds.origin.y + bounds.size.height / 2.,
            );
            let scale = size / 48.;
            let convert = |[x, y]: [f32; 2]| {
                point(
                    center.x + px(x * 0.735 * scale),
                    center.y + px((y * 0.735 - 1.05) * scale),
                )
            };
            if let [first, rest @ ..] = points.as_slice() {
                if rest.is_empty() {
                    return;
                }
                let mut pen = PathBuilder::stroke(px(4. * 0.735 * scale));
                pen.move_to(convert(*first));
                for &vertex in rest {
                    pen.line_to(convert(vertex));
                }
                if let Ok(path) = pen.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .size(px(size))
}

fn tick_progress(elapsed_seconds: f32) -> (f32, bool) {
    use crate::generated::animated_tracks::ANIMATED_ACCEPT_VISUAL_SOURCE as ASSET;
    let [start, end] = ASSET
        .segment("NormalOffToNormalOn_Start", "NormalOffToNormalOn_End")
        .expect("generated tick transition");
    let raw = start + elapsed_seconds / ASSET.duration();
    let track = ASSET
        .track("TrimEndScalarAnimation_0_to_1_4")
        .expect("generated trim track");
    (track.sample(raw.min(end))[0], raw < end)
}

fn tick_frame(started: &mut Option<Instant>, animate: bool, now: Instant) -> (f32, bool) {
    if animate && let Some(start) = *started {
        let frame = tick_progress(now.duration_since(start).as_secs_f32());
        if frame.1 {
            return frame;
        }
    }
    *started = None;
    (1., false)
}

struct Input {
    focus: FocusHandle,
    hover: bool,
    down: bool,
    key_down: bool,
    last_state: CheckState,
    tick_started: Option<Instant>,
}

type Changed = Box<dyn Fn(CheckState, &mut Window, &mut App)>;

/// Controlled two-state or three-state checkbox with an animated check mark.
#[derive(IntoElement)]
pub struct CheckBox {
    id: ElementId,
    label: SharedString,
    state: CheckState,
    three_state: bool,
    enabled: bool,
    light: bool,
    accent: Option<Rgba>,
    changed: Option<Changed>,
}

impl CheckBox {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            state: CheckState::Unchecked,
            three_state: false,
            enabled: true,
            light: false,
            accent: None,
            changed: None,
        }
    }

    pub fn state(mut self, state: CheckState) -> Self {
        self.state = state;
        self
    }
    pub fn three_state(mut self, enabled: bool) -> Self {
        self.three_state = enabled;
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
    pub fn on_state_changed(
        mut self,
        changed: impl Fn(CheckState, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.changed = Some(Box::new(changed));
        self
    }
}

impl RenderOnce for CheckBox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let entity = window.use_keyed_state(self.id.clone(), cx, |_, cx| {
            RefCell::new(Input {
                focus: cx.focus_handle().tab_stop(true),
                hover: false,
                down: false,
                key_down: false,
                last_state: self.state,
                tick_started: None,
            })
        });
        let (visual, focus, reveal, animating) = {
            let mut input = entity.read(cx).borrow_mut();
            if !self.enabled || !window.is_window_active() {
                input.hover = false;
                input.down = false;
                input.key_down = false;
            }
            if !input.focus.is_focused(window) {
                input.key_down = false;
            }
            let visual = if !self.enabled {
                InteractionVisualState::Disabled
            } else if input.key_down || (input.hover && input.down) {
                InteractionVisualState::Pressed
            } else if input.hover {
                InteractionVisualState::PointerOver
            } else {
                InteractionVisualState::Normal
            };
            let now = Instant::now();
            if input.last_state != self.state {
                input.last_state = self.state;
                input.tick_started = (self.state == CheckState::Checked).then_some(now);
            }
            let (reveal, animating) = tick_frame(
                &mut input.tick_started,
                self.enabled && !cx.reduce_motion(),
                now,
            );
            (visual, input.focus.clone(), reveal, animating)
        };
        if animating {
            window.request_animation_frame();
        }
        let focused = self.enabled && focus.is_focused(window) && window.last_input_was_keyboard();
        let accent = self
            .accent
            .unwrap_or_else(|| rgb(if self.light { 0x005fb8 } else { 0x60cdff }));
        let paint = paint(self.state, visual, self.light, accent);
        let [left, top, right, bottom] = PADDING;
        let view = div()
            .id(self.id)
            .role(Role::CheckBox)
            .aria_label(self.label.clone())
            .aria_toggled(self.state.toggled())
            .relative()
            .min_w(px(MIN_WIDTH))
            .min_h(px(MIN_HEIGHT))
            .flex()
            .items_center()
            .bg(paint.outer)
            .border_color(paint.outer_stroke)
            .text_size(px(14.))
            .line_height(px(19.))
            .child(
                div()
                    .size(px(BOX_SIZE))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(paint.stroke)
                    .bg(paint.fill)
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(paint.mark, |el, mark| {
                        if self.state == CheckState::Checked {
                            el.child(animated_tick(reveal, BOX_SIZE, paint.ink))
                        } else {
                            el.child(glyph(mark, GLYPH_SIZE, paint.ink))
                        }
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .pl(px(left))
                    .pt(px(top))
                    .pr(px(right))
                    .pb(px(bottom))
                    .text_color(paint.text)
                    .child(self.label),
            )
            .when(focused, |el| {
                el.child(focus_outline(self.light, FOCUS_MARGIN[0], FOCUS_MARGIN[1]))
            });
        let next = self.state.next(self.three_state);
        let hover = entity.clone();
        let down = entity.clone();
        let up = entity.clone();
        let out = entity.clone();
        let key_down = entity.clone();
        let key_up = entity;
        view.when(self.enabled, |el| {
            el.track_focus(&focus)
                .tab_stop(true)
                .cursor_pointer()
                .on_hover(move |value, window, cx| {
                    hover.read(cx).borrow_mut().hover = *value;
                    window.refresh();
                })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    let mut state = down.read(cx).borrow_mut();
                    state.down = true;
                    state.hover = true;
                    window.refresh();
                })
                .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                    up.read(cx).borrow_mut().down = false;
                    window.refresh();
                })
                .on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
                    out.read(cx).borrow_mut().down = false;
                    window.refresh();
                })
                .on_key_down(move |event, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "space" | "enter") {
                        key_down.read(cx).borrow_mut().key_down = true;
                        window.refresh();
                    }
                })
                .on_key_up(move |event, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "space" | "enter") {
                        key_up.read(cx).borrow_mut().key_down = false;
                        window.refresh();
                    }
                })
                .when_some(self.changed, |el, changed| {
                    el.on_click(move |_, window, cx| changed(next, window, cx))
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_like_winui_toggle_button() {
        let u = CheckState::Unchecked;
        let c = CheckState::Checked;
        let i = CheckState::Indeterminate;
        assert_eq!([u.next(true), c.next(true), i.next(true)], [c, i, u]);
        assert_eq!([u.next(false), c.next(false), i.next(false)], [c, u, u]);
    }

    #[test]
    fn accessibility_tracks_all_three_states() {
        assert!(matches!(CheckState::Unchecked.toggled(), Toggled::False));
        assert!(matches!(CheckState::Checked.toggled(), Toggled::True));
        assert!(matches!(
            CheckState::Indeterminate.toggled(),
            Toggled::Mixed
        ));
    }

    #[test]
    fn checked_entry_finishes_and_reduced_motion_cancels_in_flight() {
        let now = Instant::now();
        let mut start = Some(now);
        let (initial, running) = tick_frame(&mut start, true, now);
        assert!(running && initial < 1.);
        assert_eq!(tick_frame(&mut start, false, now), (1., false));
        assert!(start.is_none());
        assert_eq!(tick_frame(&mut start, true, now), (1., false));
        start = Some(now);
        assert_eq!(
            tick_frame(&mut start, true, now + std::time::Duration::from_secs(2)),
            (1., false)
        );
        assert!(start.is_none());
    }

    #[test]
    fn states_have_distinct_marks_and_native_pressed_fill() {
        use crate::primitives::colors::accent_opacity;
        let accent = rgb(0x123456);
        for light in [false, true] {
            let u = paint(
                CheckState::Unchecked,
                InteractionVisualState::Normal,
                light,
                accent,
            );
            let c = paint(
                CheckState::Checked,
                InteractionVisualState::Pressed,
                light,
                accent,
            );
            let i = paint(
                CheckState::Indeterminate,
                InteractionVisualState::Normal,
                light,
                accent,
            );
            assert!(u.mark.is_none());
            assert!(c.mark.is_some() && i.mark.is_some());
            assert_ne!(c.mark, i.mark);
            assert_eq!(c.fill, accent_opacity(accent, 0.8));
        }
    }
}
