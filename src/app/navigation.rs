use super::dropdown::Dropdown;
use super::theme::{Theme, ThemeChoice, icon, page, section_title};
use super::{PAGE_PADDING, Panel};
use crate::startup;
use gpui::{Context, Div, Window, div, prelude::*, px};

pub(super) const COMPACT_PANE_WIDTH: f32 = 48.;
const DISPLAYRIG_OPEN_PANE_LENGTH: f32 = 200.;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(super) enum Page {
    #[default]
    Home,
    Shortcuts,
    Settings,
}

impl Panel {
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
                    None => self.home(theme, content_width, cx),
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

    fn settings_page(&self, theme: Theme, window: &Window, cx: &Context<Self>) -> Div {
        page("Settings")
            .child(section_title("Appearance & behavior").mb_2())
            .child(
                theme.control_card(
                    theme
                        .control_row(icon("\u{e790}", 20.), "App theme", None)
                        .child(self.theme_picker(theme, window, cx)),
                ),
            )
            .child(
                theme.control_card(
                    theme
                        .control_row(icon("\u{e7e8}", 20.), "Start with Windows", None)
                        .child(self.startup_switch(theme, cx)),
                ),
            )
            .when_some(self.startup_error.as_ref(), |el, error| {
                el.child(theme.muted().text_color(theme.error).child(error.clone()))
            })
            .child(section_title("About").mt_6().mb_2())
            .child(self.version_card(theme, cx))
    }

    fn theme_picker(&self, theme: Theme, _window: &Window, cx: &Context<Self>) -> Div {
        Dropdown {
            label: "App theme",
            value: self.theme_choice.label().into(),
            options: ThemeChoice::ALL
                .map(|choice| (choice.label().into(), choice))
                .into(),
            width: 166.,
            enabled: true,
        }
        .render(theme, cx, |panel, choice, _| {
            if panel.preview_mock {
                panel.theme_choice = choice;
                return;
            }
            if panel.theme_choice != choice {
                match choice.save() {
                    Ok(()) => panel.theme_choice = choice,
                    Err(error) => panel.report_error(error),
                }
            }
        })
    }

    fn startup_switch(&self, theme: Theme, cx: &Context<Self>) -> fluent_gpui::ToggleSwitch {
        let owner = cx.entity().downgrade();
        fluent_gpui::ToggleSwitch::new("start-with-windows", "Start with Windows")
            .state_labels("Off", "On")
            .on(self.startup_enabled.unwrap_or(false))
            .enabled(self.startup_enabled.is_some())
            .light_theme(theme.light)
            .with_accent(theme.accent)
            .on_changed(move |enabled, _, cx| {
                let _ = owner.update(cx, |panel, cx| {
                    if panel.preview_mock {
                        panel.startup_enabled = Some(enabled);
                        cx.notify();
                        return;
                    }
                    panel.startup_error = match startup::set_enabled(enabled) {
                        Ok(()) => {
                            panel.startup_enabled = Some(enabled);
                            None
                        }
                        Err(error) => {
                            Some(format!("Could not change the startup setting. {error:#}"))
                        }
                    };
                    cx.notify();
                });
            })
    }
}
