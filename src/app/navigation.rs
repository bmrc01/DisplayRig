use super::DisplayPanel;
use super::theme::{Theme, icon};
use crate::startup;
use gpui::{Context, Window, div, prelude::*, px};

pub(super) const PAGE_PADDING: f32 = 24.;

pub(super) const COMPACT_PANE_WIDTH: f32 = 48.;
const DISPLAYRIG_OPEN_PANE_LENGTH: f32 = 200.;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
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
        if page == Page::Settings {
            self.settings_icon.invoke(cx);
        }
        if page == Page::Settings && !self.preview_mock {
            match startup::is_enabled() {
                Ok(enabled) => {
                    self.startup_enabled = Some(enabled);
                    self.startup_error = None;
                }
                Err(error) => {
                    self.startup_enabled = None;
                    self.startup_error =
                        Some(format!("Could not read the startup setting. {error:#}"));
                }
            }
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
        let content_width = f32::from(window.viewport_size().width)
            - self
                .navigation
                .content_inset_with_open_pane_length(DISPLAYRIG_OPEN_PANE_LENGTH);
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
        let body = scroll.wrap(div().id(id).p(px(PAGE_PADDING)).child(content), theme);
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
            item(Page::Home, "Home", "\u{e80f}"),
            item(Page::Shortcuts, "Shortcuts", "\u{e765}"),
        ])
        .footer_menu_items([NavigationViewItem::new(Page::Settings, "Settings").icon(gear)])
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
