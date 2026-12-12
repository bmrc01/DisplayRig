use std::rc::Rc;

use gpui::{
    AnyElement, App, Font, FontFallbacks, Pixels, SharedString, TitlebarOptions, Window,
    WindowControlArea, div, font, prelude::*, px, rgb,
};

use crate::NavigationTheme;
use crate::generated::title_bar as metrics;

mod pane_toggle;

type Action = Rc<dyn Fn(&mut Window, &mut App)>;

/// Client-rendered title bar with native drag and Windows caption hit targets.
/// Pair it with `TitleBar::window_options` when opening the host window.
#[derive(IntoElement)]
pub struct TitleBar {
    title: SharedString,
    subtitle: Option<SharedString>,
    icon: Option<AnyElement>,
    left_header: Option<AnyElement>,
    right_header: Option<AnyElement>,
    content: Option<AnyElement>,
    force_expanded_height: bool,
    back_visible: bool,
    back_enabled: bool,
    pane_toggle_visible: bool,
    on_back_requested: Option<Action>,
    on_pane_toggle_requested: Option<Action>,
    custom_caption_glyphs: bool,
    theme: NavigationTheme,
}

impl TitleBar {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            icon: None,
            left_header: None,
            right_header: None,
            content: None,
            force_expanded_height: false,
            back_visible: false,
            back_enabled: true,
            pane_toggle_visible: false,
            on_back_requested: None,
            on_pane_toggle_requested: None,
            theme: NavigationTheme::dark(),
            custom_caption_glyphs: true,
        }
    }

    /// Ask GPUI to extend client rendering into the OS title bar area.
    pub fn window_options(title: impl Into<SharedString>) -> TitlebarOptions {
        TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            ..Default::default()
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(icon.into_any_element());
        self
    }

    /// Interactive content outside the drag region.
    pub fn left_header(mut self, content: impl IntoElement) -> Self {
        self.left_header = Some(content.into_any_element());
        self
    }

    /// Interactive content outside the drag region, before the caption buttons.
    pub fn right_header(mut self, content: impl IntoElement) -> Self {
        self.right_header = Some(content.into_any_element());
        self
    }

    /// Interactive central content, such as a search field.
    pub fn content(mut self, element: impl IntoElement) -> Self {
        self.content = Some(element.into_any_element());
        self
    }

    /// Center a bounded, interactive control and let the unused space around it drag the window.
    ///
    /// The four drag targets do not overlap the control. In particular this doesn't intercept
    /// text selection, pointer input, or caption button hit tests.
    pub fn content_with_drag_space(
        self,
        max_width: Pixels,
        control_height: Pixels,
        element: impl IntoElement,
    ) -> Self {
        let drag = |name: &'static str| {
            div()
                .id(name)
                .debug_selector(move || name.to_owned())
                .window_control_area(WindowControlArea::Drag)
                .flex_1()
                .min_w_0()
                .min_h_0()
        };
        self.content(
            div()
                .size_full()
                .min_w_0()
                .flex()
                .flex_col()
                .child(drag("title-content-drag-top").w_full())
                .child(
                    div()
                        .flex()
                        .w_full()
                        .h(control_height)
                        .flex_none()
                        .child(drag("title-content-drag-left").h_full())
                        .child(
                            div()
                                .w_full()
                                .max_w(max_width)
                                .min_w_0()
                                .h_full()
                                .child(element),
                        )
                        .child(drag("title-content-drag-right").h_full()),
                )
                .child(drag("title-content-drag-bottom").w_full()),
        )
    }

    /// Keep the expanded height even when none of the content slots are set.
    pub fn force_expanded_height(mut self, expanded: bool) -> Self {
        self.force_expanded_height = expanded;
        self
    }

    fn height(&self) -> f32 {
        if self.force_expanded_height
            || self.content.is_some()
            || self.left_header.is_some()
            || self.right_header.is_some()
        {
            metrics::EXPANDED_HEIGHT
        } else {
            metrics::COMPACT_HEIGHT
        }
    }

    pub fn is_back_button_visible(mut self, visible: bool) -> Self {
        self.back_visible = visible;
        self
    }

    pub fn is_back_button_enabled(mut self, enabled: bool) -> Self {
        self.back_enabled = enabled;
        self
    }

    pub fn is_pane_toggle_button_visible(mut self, visible: bool) -> Self {
        self.pane_toggle_visible = visible;
        self
    }

    pub fn on_back_requested(mut self, callback: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_back_requested = Some(Rc::new(callback));
        self
    }

    pub fn on_pane_toggle_requested(
        mut self,
        callback: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_pane_toggle_requested = Some(Rc::new(callback));
        self
    }

    /// Suppress custom glyphs when the extended DWM frame draws its own.
    /// Caption hit areas and layout remain in place.
    pub fn custom_caption_glyphs(mut self, draw: bool) -> Self {
        self.custom_caption_glyphs = draw;
        self
    }

    pub fn theme(mut self, theme: NavigationTheme) -> Self {
        self.theme = theme;
        self
    }
}

#[cfg(target_os = "windows")]
fn captions(
    bar: gpui::Stateful<gpui::Div>,
    theme: NavigationTheme,
    window: &Window,
    glyphs: bool,
) -> gpui::Stateful<gpui::Div> {
    let button = |id: &'static str, label: &'static str, area, glyph: &'static str| {
        let caption_font = Font {
            fallbacks: Some(FontFallbacks::from_fonts(vec!["Segoe MDL2 Assets".into()])),
            ..font("Segoe Fluent Icons")
        };
        div()
            .id(id)
            .aria_label(label)
            .window_control_area(area)
            .w(px(46.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .hover(move |el| {
                if area == WindowControlArea::Close {
                    el.bg(rgb(0xe81123)).text_color(rgb(0xffffff))
                } else {
                    el.bg(theme.hover)
                }
            })
            .active(move |el| {
                if area == WindowControlArea::Close {
                    el.bg(rgb(0xa1261a)).text_color(rgb(0xffffff))
                } else {
                    el.bg(theme.selected)
                }
            })
            .when(glyphs, |e| {
                e.child(div().font(caption_font).text_size(px(10.)).child(glyph))
            })
    };
    let (max_label, max_icon) = if window.is_maximized() {
        ("Restore", "\u{e923}")
    } else {
        ("Maximize", "\u{e922}")
    };
    bar.child(button(
        "minimize",
        "Minimize",
        WindowControlArea::Min,
        "\u{e921}",
    ))
    .child(button(
        "maximize",
        max_label,
        WindowControlArea::Max,
        max_icon,
    ))
    .child(button(
        "close",
        "Close",
        WindowControlArea::Close,
        "\u{e8bb}",
    ))
}

#[cfg(not(target_os = "windows"))]
fn captions(
    bar: gpui::Stateful<gpui::Div>,
    _: NavigationTheme,
    _: &Window,
    _: bool,
) -> gpui::Stateful<gpui::Div> {
    bar
}

fn header_button(
    id: &'static str,
    label: &'static str,
    glyph: &'static str,
    fallback: &'static str,
    theme: NavigationTheme,
    action: Option<Action>,
    height: f32,
) -> impl IntoElement {
    let use_fluent_icons = cfg!(target_os = "windows");
    let enabled = action.is_some();
    let font = Font {
        fallbacks: Some(FontFallbacks::from_fonts(vec!["Segoe MDL2 Assets".into()])),
        ..font("Segoe Fluent Icons")
    };
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .m(px(metrics::BACK_MARGIN))
        .w(px(metrics::BACK_WIDTH))
        .h(px(height - 2. * metrics::BACK_MARGIN))
        .rounded(px(4.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .when(!enabled, |el| el.opacity(0.45))
        .when_some(action, |el, action| {
            el.tab_index(0)
                .hover(move |el| el.bg(theme.hover))
                .focus_visible(move |el| el.border_1().border_color(theme.text))
                .on_click(move |_, window, cx| action(window, cx))
        })
        .child(
            div()
                .text_size(px(16.))
                .when(use_fluent_icons, |el| el.font(font))
                .child(if use_fluent_icons { glyph } else { fallback }),
        )
}

impl RenderOnce for TitleBar {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let height = self.height();
        let Self {
            title,
            subtitle,
            icon,
            left_header,
            right_header,
            content,
            force_expanded_height: _,
            back_visible,
            back_enabled,
            pane_toggle_visible,
            on_back_requested,
            on_pane_toggle_requested,
            theme,
            custom_caption_glyphs,
        } = self;
        let has_content = content.is_some();
        let header_gap = if back_visible != pane_toggle_visible {
            metrics::SINGLE_NAV_HEADER_GAP
        } else {
            metrics::HEADER_GAP
        };
        let bar = div()
            .id("title-bar")
            .w_full()
            .h(px(height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(theme.pane)
            .text_color(theme.text)
            // GPUI draws its own right caption region; no second shell inset.
            .pl(px(if cfg!(target_os = "windows") {
                0.
            } else {
                metrics::LEFT_PAD
            }))
            .pr(px(metrics::RIGHT_PAD))
            .when(back_visible, |el| {
                el.child(header_button(
                    "go-back",
                    "Back",
                    "\u{e72b}",
                    "\u{2190}",
                    theme,
                    if back_enabled {
                        on_back_requested
                    } else {
                        None
                    },
                    height,
                ))
            })
            .when(pane_toggle_visible, |el| {
                el.child(pane_toggle::button(theme, on_pane_toggle_requested, height))
            })
            .when_some(left_header, |el, content| el.child(content))
            .child(
                div()
                    .id("drag-region")
                    .window_control_area(WindowControlArea::Drag)
                    .min_w_0()
                    .when(!has_content, |el| el.flex_1())
                    .h_full()
                    .flex()
                    .items_center()
                    .pl(px(header_gap))
                    .when_some(icon, |el, icon| {
                        el.child(
                            div()
                                .w(px(metrics::ICON_WIDTH))
                                .h(px(metrics::ICON_HEIGHT))
                                .mr(px(metrics::ICON_END_MARGIN))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .overflow_hidden()
                                .child(icon),
                        )
                    })
                    .when(!title.is_empty(), |el| {
                        el.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .mr(px(metrics::TITLE_END_MARGIN))
                                .text_size(px(12.))
                                .child(title),
                        )
                    })
                    .when_some(subtitle, |el, subtitle| {
                        el.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .mr(px(metrics::SUBTITLE_END_MARGIN))
                                .text_size(px(12.))
                                .text_color(theme.accent)
                                .child(subtitle),
                        )
                    }),
            )
            .when_some(content, |el, content| {
                el.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(content),
                )
            })
            .when_some(right_header, |el, content| el.child(content))
            .child(
                div()
                    .id("caption-drag-region")
                    .window_control_area(WindowControlArea::Drag)
                    .w(px(metrics::MIN_DRAG_WIDTH))
                    .h_full()
                    .flex_shrink_0(),
            );
        captions(bar, theme, window, custom_caption_glyphs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_bar_height_tracks_content_slots_unless_forced_expanded() {
        assert_eq!(TitleBar::new("Title").height(), 32.);
        assert_eq!(
            TitleBar::new("Title")
                .is_pane_toggle_button_visible(true)
                .height(),
            32.
        );
        assert_eq!(TitleBar::new("Title").content(div()).height(), 48.);
        assert_eq!(TitleBar::new("Title").left_header(div()).height(), 48.);
        assert_eq!(TitleBar::new("Title").right_header(div()).height(), 48.);
        assert_eq!(
            TitleBar::new("Title").force_expanded_height(true).height(),
            48.
        );
    }
}
