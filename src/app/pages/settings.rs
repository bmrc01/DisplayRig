mod version_card;

use crate::app::DisplayPanel;
use crate::app::components::dropdown::Dropdown;
use crate::app::theme::{Theme, ThemeChoice, icon, page, section_title};
use crate::startup;
use gpui::{Context, Div, Window, prelude::*};

impl DisplayPanel {
    pub(in crate::app) fn settings_page(
        &self,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        page("Settings")
            .child(section_title("Appearance & behavior").mb_1())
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
            .child(section_title("Display profiles").mt_5().mb_1())
            .child(
                theme.control_card(
                    theme
                        .control_row(
                            icon("\u{e8b7}", 20.),
                            "Transfer layouts",
                            Some("Import adds copies. Shortcuts stay on this PC.".into()),
                        )
                        .child(
                            gpui::div()
                                .flex()
                                .gap_2()
                                .child(theme.button(
                                    "profiles-import",
                                    "Import…",
                                    !self.busy && !self.switching,
                                    cx.listener(|panel, _, _, cx| {
                                        panel.transfer_profiles(true, cx)
                                    }),
                                ))
                                .child(
                                    theme.button(
                                        "profiles-export",
                                        "Export…",
                                        !self.busy
                                            && !self.switching
                                            && self
                                                .profiles
                                                .as_ref()
                                                .is_some_and(|p| !p.entries.is_empty()),
                                        cx.listener(|panel, _, _, cx| {
                                            panel.transfer_profiles(false, cx)
                                        }),
                                    ),
                                ),
                        ),
                ),
            )
            .child(section_title("About").mt_5().mb_1())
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

    pub(in crate::app) fn request_startup(
        &mut self,
        desired: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        if self.startup_pending {
            return;
        }
        self.startup_pending = true;
        self.startup_error = None;
        cx.notify();
        cx.spawn(async move |panel, cx| {
            let result = startup::update(desired).await;
            let _ = panel.update(cx, |panel, cx| {
                panel.startup_pending = false;
                match result {
                    Ok(enabled) => panel.startup_enabled = Some(enabled),
                    Err(error) if desired.is_some() => {
                        panel.startup_error =
                            Some(format!("Could not change the startup setting. {error:#}"));
                    }
                    Err(error) => {
                        panel.startup_enabled = None;
                        panel.startup_error =
                            Some(format!("Could not read the startup setting. {error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn startup_switch(&self, theme: Theme, cx: &Context<Self>) -> fluent_gpui::ToggleSwitch {
        let owner = cx.entity().downgrade();
        fluent_gpui::ToggleSwitch::new("start-with-windows", "Start with Windows")
            .state_labels("Off", "On")
            .on(self.startup_enabled.unwrap_or(false))
            .enabled(self.startup_enabled.is_some() && !self.startup_pending)
            .light_theme(theme.light)
            .with_accent(theme.accent)
            .on_changed(move |enabled, _, cx| {
                let _ = owner.update(cx, |panel, cx| {
                    if panel.preview_mock {
                        panel.startup_enabled = Some(enabled);
                        cx.notify();
                        return;
                    }
                    panel.request_startup(Some(enabled), cx);
                });
            })
    }
}
