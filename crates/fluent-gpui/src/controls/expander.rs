use crate::generated::control_resources::{
    EXPANDER_CHEVRON, EXPANDER_GLYPH, EXPANDER_H, EXPANDER_INSET, NORMAL_MS, expander_paint,
};
use crate::primitives::colors::primary;
use crate::primitives::control_chrome::focus_outline;
use crate::primitives::motion::Motion;
use gpui::{
    AnyElement, App, ElementId, FocusHandle, IntoElement, Rgba, Role, SharedString, Window, canvas,
    div, point, prelude::*, px,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

type Expanded = Box<dyn Fn(bool, &mut Window, &mut App)>;

/// Controlled downward disclosure. Content stays mounted for the exit transition.
#[derive(IntoElement)]
pub struct Expander {
    id: ElementId,
    title: SharedString,
    content: AnyElement,
    expanded: bool,
    light: bool,
    changed: Option<Expanded>,
}
impl Expander {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        content: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            content: content.into_any_element(),
            expanded: false,
            light: false,
            changed: None,
        }
    }
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
    pub fn light_theme(mut self, light: bool) -> Self {
        self.light = light;
        self
    }
    pub fn on_changed(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.changed = Some(Box::new(f));
        self
    }
}
pub(super) const EXPANDER_ASSET: &crate::primitives::animated_track::Asset =
    &crate::generated::animated_tracks::ANIMATED_CHEVRON_UP_DOWN_SMALL_VISUAL_SOURCE;

pub(super) fn expander_segment(expanded: bool) -> [f32; 2] {
    let names = if expanded {
        ("NormalOffToNormalOn_Start", "NormalOffToNormalOn_End")
    } else {
        ("NormalOnToNormalOff_Start", "NormalOnToNormalOff_End")
    };
    EXPANDER_ASSET
        .segment(names.0, names.1)
        .expect("generated Expander markers")
}

struct ExpanderState {
    focus: FocusHandle,
    height_motion: Motion,
    measured: Option<f32>,
    expanded: bool,
    chevron_since: Option<Instant>,
}

pub(super) fn expander_chevron(t: f32, ink: Rgba) -> impl IntoElement {
    let scale = EXPANDER_GLYPH / 48.;
    let angle = EXPANDER_ASSET
        .track("RotationAngleInDegreesScalarAnimation_180_to_180")
        .expect("generated Expander rotation")
        .sample(t)[0]
        .to_radians();
    let offset = EXPANDER_ASSET
        .track("OffsetVector2Animation")
        .expect("generated Expander offset")
        .sample(t);
    let points = EXPANDER_ASSET
        .polyline("Geometry")
        .expect("generated Expander shape")
        .points;
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let (sin, cos) = angle.sin_cos();
            let convert = |[x, y]: [f32; 2]| {
                bounds.origin
                    + point(
                        px((offset[0] + 4. * (x * cos - y * sin)) * scale),
                        px((offset[1] + 4. * (x * sin + y * cos)) * scale),
                    )
            };
            let mut pen = gpui::PathBuilder::stroke(px(4. * scale));
            if let Some((&first, rest)) = points.split_first() {
                pen.move_to(convert(first));
                for &vertex in rest {
                    pen.line_to(convert(vertex));
                }
                if let Ok(path) = pen.build() {
                    window.paint_path(path, ink);
                }
            }
        },
    )
    .w(px(EXPANDER_GLYPH))
    .h(px(EXPANDER_GLYPH))
}

impl RenderOnce for Expander {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| {
                Rc::new(RefCell::new(ExpanderState {
                    focus: cx.focus_handle().tab_stop(true),
                    height_motion: Motion::new(f32::from(self.expanded), Instant::now()),
                    measured: None,
                    expanded: self.expanded,
                    chevron_since: None,
                }))
            })
            .read(cx)
            .clone();
        let (focus, show, height, progress, chevron) = {
            let mut s = state.borrow_mut();
            let now = Instant::now();
            let reduced = cx.reduce_motion();
            let (progress, moving) =
                s.height_motion
                    .update(f32::from(self.expanded), now, NORMAL_MS, reduced);
            if s.expanded != self.expanded {
                s.expanded = self.expanded;
                s.chevron_since = (!reduced).then_some(now);
            }
            let [from, to] = expander_segment(self.expanded);
            let duration = (to - from) * EXPANDER_ASSET.duration();
            let t = s
                .chevron_since
                .filter(|_| !reduced)
                .map(|since| {
                    (now.saturating_duration_since(since).as_secs_f32() / duration).min(1.)
                })
                .unwrap_or(1.);
            if moving || t < 1. {
                window.request_animation_frame();
            }
            (
                s.focus.clone(),
                self.expanded || moving,
                s.measured,
                progress,
                from + (to - from) * t,
            )
        };
        let [header, body, border] = expander_paint(self.light);
        let show_focus = focus.is_focused(window) && window.last_input_was_keyboard();
        let expanded = self.expanded;
        let changed = self.changed;
        div()
            .id(self.id)
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("header")
                    .role(Role::Button)
                    .aria_label(self.title.clone())
                    .aria_expanded(expanded)
                    .relative()
                    .track_focus(&focus)
                    .tab_stop(true)
                    .flex()
                    .items_center()
                    .min_h(px(EXPANDER_H))
                    .rounded(px(4.))
                    .when(show, |e| e.rounded_b(px(0.)))
                    .border_1()
                    .border_color(border)
                    .bg(header)
                    .text_color(primary(self.light))
                    .pl(px(EXPANDER_INSET))
                    .pr(px(8.))
                    .when(show_focus, |el| el.child(focus_outline(self.light, 0., 0.)))
                    .child(div().flex_1().child(self.title))
                    .child(
                        div()
                            .w(px(EXPANDER_CHEVRON))
                            .h(px(EXPANDER_CHEVRON))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(expander_chevron(chevron, primary(self.light))),
                    )
                    .when_some(changed, |e, f| {
                        e.cursor_pointer()
                            .on_click(move |_, w, cx| f(!expanded, w, cx))
                    }),
            )
            .when(show, |el| {
                el.child(
                    div()
                        .overflow_hidden()
                        .w_full()
                        .h(px(height.unwrap_or(0.) * progress))
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .flex_shrink_0()
                                .rounded_b(px(4.))
                                .border_1()
                                .border_t_0()
                                .border_color(border)
                                .bg(body)
                                .p(px(EXPANDER_INSET))
                                .text_color(primary(self.light))
                                .child(self.content)
                                .child(
                                    canvas(
                                        move |bounds, w, _| {
                                            let height = f32::from(bounds.size.height);
                                            let mut s = state.borrow_mut();
                                            if s.measured != Some(height) {
                                                s.measured = Some(height);
                                                w.request_animation_frame();
                                            }
                                        },
                                        |_, (), _, _| {},
                                    )
                                    .absolute()
                                    .size_full()
                                    .top_0()
                                    .left_0(),
                                ),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expander_uses_source_tracks_for_both_directions() {
        let open = expander_segment(true);
        let close = expander_segment(false);
        let track = EXPANDER_ASSET
            .track("RotationAngleInDegreesScalarAnimation_180_to_180")
            .unwrap();
        assert_ne!(track.sample(open[0]), track.sample(open[1]));
        assert_ne!(track.sample(close[0]), track.sample(close[1]));
        assert!(EXPANDER_ASSET.polyline("Geometry").is_some());
    }
}
