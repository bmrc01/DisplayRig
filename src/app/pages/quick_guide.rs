use crate::app::theme::{ButtonStyle, Theme, icon};
use crate::app::{DisplayPanel, Page};
use gpui::{Context, Div, div, point, prelude::*, px};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GuideTip {
    Brightness,
    Profiles,
    Shortcuts,
}

#[derive(Default)]
pub(in crate::app) struct QuickGuide(Vec<GuideTip>);

impl QuickGuide {
    pub(in crate::app) fn enabled() -> Self {
        Self(vec![
            GuideTip::Brightness,
            GuideTip::Profiles,
            GuideTip::Shortcuts,
        ])
    }
}

impl DisplayPanel {
    pub(super) fn show_quick_guide(&mut self, cx: &mut Context<Self>) {
        self.quick_guide = QuickGuide::enabled();
        self.home_scroll.scroll.set_offset(point(px(0.), px(0.)));
        self.shortcuts_scroll
            .scroll
            .set_offset(point(px(0.), px(0.)));
        let page = if self.editor.is_some() {
            Page::Shortcuts
        } else {
            Page::Home
        };
        self.navigate(page, cx);
    }

    pub(super) fn guide_tip(&self, tip: GuideTip, theme: Theme, cx: &Context<Self>) -> Option<Div> {
        if !self.quick_guide.0.contains(&tip) {
            return None;
        }
        let (id, title, text) = match tip {
            GuideTip::Brightness => (
                "brightness-tip",
                tr!("brightness_tip_title"),
                tr!("brightness_tip_body"),
            ),
            GuideTip::Profiles => (
                "profiles-tip",
                tr!("profiles_tip_title"),
                tr!("profiles_tip_body"),
            ),
            GuideTip::Shortcuts => (
                "shortcuts-tip",
                tr!("shortcuts_tip_title"),
                tr!("shortcuts_tip_body"),
            ),
        };
        Some(
            theme
                .card()
                .flex_row()
                .items_start()
                .gap_3()
                .border_color(theme.accent)
                .child(icon("\u{e946}", 18.).text_color(theme.accent))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                        .child(div().text_color(theme.secondary).child(text)),
                )
                .child(
                    theme
                        .styled_button(
                            id,
                            ButtonStyle::Subtle,
                            true,
                            cx.listener(move |panel, _, _, cx| {
                                panel.quick_guide.0.retain(|visible| *visible != tip);
                                cx.notify();
                            }),
                        )
                        .icon(icon("\u{e711}", 12.))
                        .customize(move |el| {
                            el.w(px(32.))
                                .px_0()
                                .flex_shrink_0()
                                .aria_label(tr!("dismiss_tip", title = title))
                        }),
                ),
        )
    }
}
