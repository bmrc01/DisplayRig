use crate::generated::control_resources::TOOLTIP_W;
use crate::primitives::colors::primary;
use gpui::{IntoElement, Role, SharedString, Window, div, prelude::*, px, rgba};

/// A tooltip surface for GPUI's existing placement and hover handling.
pub struct FluentTooltip {
    label: SharedString,
    light: bool,
}
impl FluentTooltip {
    pub fn new(label: impl Into<SharedString>, light: bool) -> Self {
        Self {
            label: label.into(),
            light,
        }
    }
}
impl Render for FluentTooltip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .id("fluent-tooltip")
            .role(Role::Tooltip)
            .max_w(px(TOOLTIP_W))
            .text_size(px(12.))
            .px(px(8.))
            .py(px(5.))
            .rounded(px(4.))
            .border_1()
            .border_color(if self.light {
                rgba(0x00000020)
            } else {
                rgba(0xffffff22)
            })
            .bg(crate::MaterialTokens::for_theme(self.light)
                .tooltip
                .fallback)
            .text_color(primary(self.light))
            .shadow_md()
            .child(self.label.clone())
    }
}
