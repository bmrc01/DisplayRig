use crate::generated::control_resources::{PROGRESS_FILL_H, PROGRESS_TRACK_H, surfaces};
use crate::primitives::colors::system_fallback_accent;
use gpui::{App, ElementId, IntoElement, Rgba, Role, SharedString, Window, div, prelude::*, px};

use crate::generated::progress::{CYCLE, TRACKS};
use crate::primitives::motion::bezier;
use std::time::Instant;

fn indicators(seconds: f32) -> [(f32, f32); 2] {
    TRACKS.map(|(width, from, to, start, end, [x1, y1, x2, y2])| {
        let t = bezier(
            (seconds % CYCLE - start) / (end - start),
            (x1, y1),
            (x2, y2),
        );
        (width * (from + (to - from) * t), width)
    })
}

/// WinUI determinate and indeterminate progress, with a static reduced-motion state.
#[derive(IntoElement)]
pub struct ProgressBar {
    id: ElementId,
    label: SharedString,
    percent: Option<f32>,
    light: bool,
    accent: Option<Rgba>,
    paused: bool,
}
impl ProgressBar {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, percent: f32) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            percent: Some(percent),
            light: false,
            accent: None,
            paused: false,
        }
    }
    pub fn indeterminate(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            percent: None,
            ..Self::new(id, label, 0.)
        }
    }
    pub fn animation_paused(mut self, paused: bool) -> Self {
        self.paused = paused;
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
}
impl RenderOnce for ProgressBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let accent = self
            .accent
            .unwrap_or_else(|| system_fallback_accent(self.light));
        let Some(percent) = self.percent else {
            let seconds = if self.paused || cx.reduce_motion() {
                CYCLE * 0.375
            } else {
                let start = window.use_keyed_state(self.id.clone(), cx, |_, _| Instant::now());
                window.request_animation_frame();
                start.read(cx).elapsed().as_secs_f32()
            };
            return div()
                .id(self.id)
                .role(Role::ProgressIndicator)
                .aria_label(self.label)
                .relative()
                .overflow_hidden()
                .flex_shrink_0()
                .w_full()
                .h(px(PROGRESS_FILL_H))
                .children(indicators(seconds).map(|(left, width)| {
                    div()
                        .absolute()
                        .top_0()
                        .left(gpui::relative(left))
                        .w(gpui::relative(width))
                        .h_full()
                        .rounded_full()
                        .bg(accent)
                }));
        };
        let percent = if percent.is_finite() {
            percent.clamp(0., 100.)
        } else {
            0.
        };
        let [track, _, _, _] = surfaces(self.light);
        div()
            .id(self.id)
            .role(Role::ProgressIndicator)
            .aria_label(self.label)
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(100.)
            .aria_numeric_value(percent.into())
            .relative()
            .w_full()
            .h(px(PROGRESS_FILL_H))
            .flex_shrink_0()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px((PROGRESS_FILL_H - PROGRESS_TRACK_H) / 2.))
                    .h(px(PROGRESS_TRACK_H))
                    .rounded_full()
                    .bg(track),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h_full()
                    .rounded_full()
                    .w(gpui::relative(percent / 100.))
                    .bg(accent),
            )
    }
}

#[test]
fn staggered_tracks_loop_and_stay_within_their_keyframes() {
    assert_eq!(indicators(0.), indicators(CYCLE));
    let middle = indicators(0.75);
    assert!((middle[0].0 - 0.4).abs() < 0.001);
    assert_eq!(middle[1], indicators(0.)[1]);
    assert!(indicators(1.5)[0].0 >= 1.);
    assert!(indicators(1.5)[1].0 < 1.);
}
