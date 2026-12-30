use super::DisplayPanel;
use super::theme::{Theme, icon};
use gpui::{Context, Window, div, prelude::*, px};

pub(super) const PAGE_PADDING: f32 = 24.;
const PAGE_MAX_WIDTH: f32 = 1000.;

pub(super) const COMPACT_PANE_WIDTH: f32 = 48.;
const DISPLAYRIG_OPEN_PANE_LENGTH: f32 = 200.;

fn clamped_content_width(viewport_width: f32, nav_inset: f32) -> f32 {
    (viewport_width - nav_inset).min(PAGE_MAX_WIDTH + 2. * PAGE_PADDING)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Page {
    #[default]
    Home,
    Shortcuts,
    Settings,
}

impl DisplayPanel {
    pub(super) fn navigate(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        self.shortcut_capture = None;
        self.navigation.dismiss_overlay();
        self.handle_navigation_overlays(page, cx);
        if page == Page::Settings {
            self.settings_icon.invoke(cx);
        }
        if page == Page::Settings && !self.preview_mock {
            self.request_startup(None, cx);
        }
        cx.notify();
    }

    pub(super) fn navigation_view(
        &mut self,
        theme: Theme,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        use fluent_gpui::{NavigationFrame, NavigationView, NavigationViewItem};
        let nav_theme = theme.navigation_theme();
        let gear = self.settings_icon.icon(nav_theme, window, cx);
        let content_width = clamped_content_width(
            f32::from(window.viewport_size().width),
            self.navigation
                .content_inset_with_open_pane_length(DISPLAYRIG_OPEN_PANE_LENGTH),
        );
        let (id, scroll, content) = match self.page {
            Page::Home => (
                "home-page",
                &self.home_scroll,
                match &self.editor {
                    Some(editor) => self.editor_page(editor, content_width, theme, window, cx),
                    None => self.home_page(theme, content_width, cx),
                },
            ),
            Page::Shortcuts => (
                "shortcuts-page",
                &self.shortcuts_scroll,
                self.shortcuts_page(theme, window, cx),
            ),
            Page::Settings => (
                "settings-page",
                &self.settings_scroll,
                self.settings_page(theme, window, cx),
            ),
        };
        let owner = cx.entity().downgrade();
        let pane_owner = owner.clone();
        let item = |page, name, glyph| NavigationViewItem::new(page, name).icon(icon(glyph, 16.));
        let body = scroll.wrap(
            div()
                .id(id)
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .p(px(PAGE_PADDING))
                .child(div().w_full().max_w(px(PAGE_MAX_WIDTH)).child(content)),
            theme,
        );
        NavigationView::new(
            "displayrig-navigation",
            NavigationFrame::new("displayrig-page", self.page, body),
        )
        .theme(nav_theme)
        .fluent_item_colors(theme.light)
        .open_pane_length(DISPLAYRIG_OPEN_PANE_LENGTH)
        .pane_open(Some(self.navigation.is_open()))
        .is_pane_toggle_button_visible(false)
        .menu_items([
            item(Page::Home, tr!("home"), "\u{e80f}"),
            item(Page::Shortcuts, tr!("shortcuts"), "\u{e765}"),
        ])
        .footer_menu_items([NavigationViewItem::new(Page::Settings, tr!("settings")).icon(gear)])
        .selected(Some(self.page))
        .on_item_invoked(move |page, _, cx| {
            let _ = owner.update(cx, |panel, cx| panel.navigate(page, cx));
        })
        .on_pane_toggle(move |open, _, cx| {
            let _ = pane_owner.update(cx, |panel, cx| {
                if open != panel.navigation.is_open() {
                    if open {
                        panel.navigation.toggle();
                    } else {
                        panel.navigation.dismiss_overlay();
                    }
                    cx.notify();
                }
            });
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_width_is_clamped_to_page_max_width_plus_padding() {
        assert_eq!(clamped_content_width(748., 48.), 700.);
        assert_eq!(
            clamped_content_width(1920., 200.),
            PAGE_MAX_WIDTH + 2. * PAGE_PADDING
        );
    }
}
