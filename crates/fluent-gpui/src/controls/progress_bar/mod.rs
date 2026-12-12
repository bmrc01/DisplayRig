use crate::generated::control_resources::{PROGRESS_FILL_H, PROGRESS_TRACK_H, surfaces};
use crate::primitives::colors::system_fallback_accent;
use gpui::{App, ElementId, IntoElement, Rgba, Role, SharedString, Window, div, prelude::*, px};

/// Determinate progress, based on the default WinUI track/fill geometry.
#[derive(IntoElement)]
pub struct ProgressBar {
    id: ElementId,
    label: SharedString,
    percent: f32,
    light: bool,
    accent: Option<Rgba>,
}
impl ProgressBar {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, percent: f32) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            percent,
            light: false,
            accent: None,
        }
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
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let percent = if self.percent.is_finite() {
            self.percent.clamp(0., 100.)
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
                    .bg(self
                        .accent
                        .unwrap_or_else(|| system_fallback_accent(self.light))),
            )
    }
}
