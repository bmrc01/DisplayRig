use crate::generated::control_resources::{
    INFO_FONT_SIZE, INFO_GLYPH_BACKGROUND, INFO_GLYPH_SIZE, INFO_GLYPHS, INFO_ICON_GAP,
    INFO_ICON_TOP, INFO_LEFT, INFO_MIN_H, INFO_RIGHT, INFO_TEXT_GAP, INFO_TEXT_TOP,
    INFO_TEXT_WRAP_GAP, info_paint,
};
use crate::primitives::colors::{primary, system_fallback_accent};
use gpui::{
    AnyElement, App, ElementId, FontFallbacks, IntoElement, Rgba, Role, SharedString, Window, div,
    font, prelude::*, px, rgb,
};

/// Compact status surface for inline feedback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InfoSeverity {
    #[default]
    Informational,
    Success,
    Warning,
    Error,
}

#[derive(IntoElement)]
pub struct InfoBar {
    id: ElementId,
    title: SharedString,
    message: SharedString,
    severity: InfoSeverity,
    light: bool,
    accent: Option<Rgba>,
    system_accent: Option<Rgba>,
    icon_visible: bool,
    action: Option<AnyElement>,
    close: Option<Box<dyn Fn(&mut Window, &mut App)>>,
}
impl InfoBar {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        message: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            message: message.into(),
            severity: InfoSeverity::Informational,
            light: false,
            accent: None,
            system_accent: None,
            icon_visible: true,
            action: None,
            close: None,
        }
    }
    pub fn severity(mut self, severity: InfoSeverity) -> Self {
        self.severity = severity;
        self
    }
    pub fn icon_visible(mut self, visible: bool) -> Self {
        self.icon_visible = visible;
        self
    }
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }
    pub fn on_close(mut self, callback: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.close = Some(Box::new(callback));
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
impl InfoBar {
    pub fn with_system_accent(mut self, color: Rgba) -> Self {
        self.system_accent = Some(color);
        self
    }
}
// Neutral WinUI brushes are translucent. Composite them on the normal theme
// surface rather than letting wallpaper show through the app status banner.
fn on_surface(ink: Rgba, surface: Rgba) -> Rgba {
    let inv = 1. - ink.a;
    Rgba {
        r: ink.r * ink.a + surface.r * inv,
        g: ink.g * ink.a + surface.g * inv,
        b: ink.b * ink.a + surface.b * inv,
        a: 1.,
    }
}

impl RenderOnce for InfoBar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let accent = self
            .accent
            .unwrap_or_else(|| system_fallback_accent(self.light));
        let paint = info_paint(
            self.light,
            accent,
            self.system_accent.unwrap_or_else(|| rgb(0x0078d4)),
        );
        let (index, name, fallback) = match self.severity {
            InfoSeverity::Informational => (0, rust_i18n::t!("information").into_owned(), "i"),
            InfoSeverity::Success => (1, rust_i18n::t!("success").into_owned(), "✓"),
            InfoSeverity::Warning => (2, rust_i18n::t!("warning").into_owned(), "!"),
            InfoSeverity::Error => (3, rust_i18n::t!("error").into_owned(), "×"),
        };
        // WinUI InfoBarOpenedNotification announces the icon, title and message in order.
        let label = [name.as_str(), self.title.as_ref(), self.message.as_ref()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let ink = paint[index];
        const LINE_HEIGHT: f32 = 20.;
        let background = on_surface(
            paint[index + 4],
            crate::MaterialTokens::for_theme(self.light).base,
        );
        let symbol = |glyph: &'static str, color| {
            let mut font = font("Segoe Fluent Icons");
            font.fallbacks = Some(FontFallbacks::from_fonts(vec!["Segoe MDL2 Assets".into()]));
            div()
                .absolute()
                .inset_0()
                .font(font)
                .text_size(px(INFO_GLYPH_SIZE))
                .line_height(px(INFO_GLYPH_SIZE))
                .text_color(color)
                .child(glyph)
        };
        div()
            .id(self.id)
            .role(Role::Status)
            .aria_label(label)
            .rounded(px(4.))
            .border_1()
            .border_color(paint[9])
            .bg(background)
            .min_h(px(INFO_MIN_H))
            .pl(px(INFO_LEFT - 1.))
            .pr(px(if self.close.is_some() {
                4.
            } else {
                INFO_RIGHT - 1.
            }))
            .flex()
            .items_start()
            .gap(px(INFO_ICON_GAP))
            .text_size(px(INFO_FONT_SIZE))
            .line_height(px(LINE_HEIGHT))
            .text_color(primary(self.light))
            .when(self.icon_visible, |el| {
                el.child(
                    div()
                        .relative()
                        .mt(px(INFO_ICON_TOP - 1.))
                        .size(px(INFO_GLYPH_SIZE))
                        .flex_shrink_0()
                        .when(cfg!(windows), |el| {
                            el.child(symbol(INFO_GLYPH_BACKGROUND, ink))
                                .child(symbol(INFO_GLYPHS[index], paint[8]))
                        })
                        .when(!cfg!(windows), |el| {
                            el.rounded_full()
                                .bg(ink)
                                .text_color(paint[8])
                                .text_center()
                                .text_size(px(12.))
                                .line_height(px(INFO_GLYPH_SIZE))
                                .child(fallback)
                        }),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap_x(px(INFO_TEXT_GAP))
                    .gap_y(px(INFO_TEXT_WRAP_GAP))
                    .pt(px(INFO_TEXT_TOP - 1.))
                    .pb(px(INFO_MIN_H - INFO_TEXT_TOP - LINE_HEIGHT - 1.))
                    .when(!self.title.is_empty(), |el| {
                        el.child(
                            div()
                                .max_w_full()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(self.title),
                        )
                    })
                    .when(!self.message.is_empty(), |el| {
                        el.child(div().max_w_full().child(self.message))
                    })
                    .when_some(self.action, |el, action| {
                        el.child(div().w_full().child(action))
                    }),
            )
            .when_some(self.close, |el, close| {
                let theme = if self.light {
                    crate::ButtonTheme::light()
                } else {
                    crate::ButtonTheme::dark()
                };
                el.child(
                    crate::Button::new("close-info-bar", "")
                        .variant(crate::ButtonVariant::Subtle)
                        .theme(theme)
                        .customize(|e| {
                            e.w(px(38.))
                                .h(px(38.))
                                .p_0()
                                .mt(px(4.))
                                .aria_label(rust_i18n::t!("close").into_owned())
                        })
                        .icon(
                            div()
                                .font(font("Segoe Fluent Icons"))
                                .text_size(px(16.))
                                .child(if cfg!(windows) { "\u{e8bb}" } else { "x" }),
                        )
                        .on_click(move |_, window, cx| close(window, cx)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_composites_on_the_theme_without_affecting_opaque_severities() {
        let accent = rgb(0x0078d4);
        for light in [true, false] {
            let surface = crate::MaterialTokens::for_theme(light).base;
            let paint = info_paint(light, accent, accent);
            assert!(paint[4].a < 1.);
            assert_eq!(on_surface(paint[4], surface).a, 1.);
            for ink in &paint[5..8] {
                assert_eq!(*ink, on_surface(*ink, surface));
            }
        }
    }
}
