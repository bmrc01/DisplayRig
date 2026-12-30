mod version_card;

use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;

use crate::app::DisplayPanel;
use crate::app::components::dropdown::Dropdown;
use crate::app::theme::{
    ICON_BRIGHTNESS, ICON_THEME, Theme, ThemeChoice, icon, page, section_title,
};
use crate::i18n::Language;
use crate::startup;
use anyhow::{Context as _, Result};
use gpui::{Context, Div, Window, prelude::*};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(in crate::app) struct AppSettings {
    pub restore_brightness: Option<std::collections::BTreeMap<String, u32>>,
    pub language: Language,
    pub show_brightness_flyout: bool,
    pub seen_welcome_tour: bool,
    pub seen_profile_tip: bool,
    pub seen_shortcuts_tip: bool,
    pub skip_power_off_confirm: bool,
    pub skip_power_off_all_confirm: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            restore_brightness: None,
            language: Language::default(),
            show_brightness_flyout: true,
            seen_welcome_tour: false,
            seen_profile_tip: false,
            seen_shortcuts_tip: false,
            skip_power_off_confirm: false,
            skip_power_off_all_confirm: false,
        }
    }
}

impl AppSettings {
    pub(in crate::app) fn load() -> Self {
        crate::data_dir()
            .ok()
            .map(|dir| Self::load_from(&dir.join("settings.json")))
            .unwrap_or_default()
    }

    fn load_from(path: &Path) -> Self {
        File::open(path)
            .ok()
            .and_then(|file| serde_json::from_reader(BufReader::new(file)).ok())
            .unwrap_or_default()
    }

    pub(in crate::app) fn save(&self) -> Result<()> {
        let dir = crate::data_dir()?;
        self.save_to(&dir.join("settings.json"))
    }

    fn save_to(&self, path: &Path) -> Result<()> {
        let result = || -> Result<()> {
            let dir = path.parent().context(tr!("missing_folder"))?;
            fs::create_dir_all(dir)?;
            let mut file = NamedTempFile::new_in(dir)?;
            serde_json::to_writer_pretty(file.as_file_mut(), &self)?;
            file.as_file().sync_all()?;
            file.persist(path)?;
            Ok(())
        };
        result().context(tr!("save_settings"))
    }
}

impl DisplayPanel {
    pub(in crate::app) fn settings_page(
        &self,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        page(tr!("settings"))
            .child(section_title(tr!("about")).mb_1())
            .child(self.version_card(theme, cx))
            .child(
                theme.control_card(
                    theme
                        .control_row(
                            icon("\u{e897}", 20.),
                            tr!("quick_guide"),
                            Some(tr!("quick_guide_hint").into()),
                        )
                        .child(theme.button(
                            "show-quick-guide",
                            tr!("show_tips"),
                            !self.busy && !self.switching && self.editor.is_none(),
                            cx.listener(|panel, _, _, cx| panel.show_quick_guide(cx)),
                        )),
                ),
            )
            .child(section_title(tr!("appearance")).mt_5().mb_1())
            .child(
                theme.control_card(
                    theme
                        .control_row(icon("\u{e8c1}", 20.), tr!("language"), None)
                        .child(self.language_picker(theme, cx)),
                ),
            )
            .child(
                theme.control_card(
                    theme
                        .control_row(icon(ICON_THEME, 20.), tr!("theme"), None)
                        .child(self.theme_picker(theme, window, cx)),
                ),
            )
            .child(
                theme.control_card(
                    theme
                        .control_row(
                            icon(ICON_BRIGHTNESS, 20.),
                            tr!("flyout"),
                            Some(tr!("flyout_hint").into()),
                        )
                        .toggle_switch(self.brightness_flyout_switch(theme, cx)),
                ),
            )
            .child(
                theme.control_card(
                    theme
                        .control_row(icon("\u{e7e8}", 20.), tr!("startup"), None)
                        .toggle_switch(self.startup_switch(theme, cx)),
                ),
            )
            .when_some(self.startup_error.as_ref(), |el, error| {
                el.child(theme.muted().text_color(theme.error).child(error.clone()))
            })
            .child(
                theme.control_card(
                    theme
                        .control_row(
                            icon("\u{e81c}", 20.), // History
                            tr!("restore_brightness"),
                            Some(tr!("restore_brightness_hint").into()),
                        )
                        .toggle_switch(self.restore_brightness_switch(theme, cx)),
                ),
            )
            .child(section_title(tr!("display_profiles")).mt_5().mb_1())
            .child(
                theme.control_card(
                    theme
                        .control_row(
                            icon("\u{e8b7}", 20.),
                            tr!("transfer"),
                            Some(tr!("import_hint").into()),
                        )
                        .child(
                            gpui::div()
                                .flex()
                                .gap_2()
                                .child(theme.button(
                                    "profiles-import",
                                    tr!("import"),
                                    !self.busy && !self.switching,
                                    cx.listener(|panel, _, _, cx| {
                                        panel.transfer_profiles(true, cx)
                                    }),
                                ))
                                .child(
                                    theme.button(
                                        "profiles-export",
                                        tr!("export"),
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
            .child(section_title(tr!("diagnostics")).mt_5().mb_1())
            .child(
                fluent_gpui::SettingsExpander::new("diagnostics", tr!("diagnostic_data"))
                    .header_icon(icon("\u{e9d9}", 20.))
                    .description(if self.store_screenshot {
                        tr!("sharing_hint")
                    } else if crate::analytics::is_preview() {
                        tr!("preview")
                    } else if crate::analytics::available() {
                        tr!("sharing_hint")
                    } else {
                        tr!("sharing_unavailable")
                    })
                    .toggle_switch(self.analytics_switch(theme, cx))
                    .item(
                        fluent_gpui::SettingsCard::new("session-log", tr!("save_diagnostics"))
                            .description(tr!("local_copy"))
                            .content(theme.button(
                                "export-diagnostics",
                                tr!("save_as"),
                                !self.busy,
                                cx.listener(|_, _, _, cx| Self::export_diagnostics(false, cx)),
                            )),
                    )
                    .light_theme(theme.light)
                    .default_expanded(true),
            )
            .child(
                theme.control_card(
                    theme
                        .control_row(
                            icon("\u{ebe8}", 20.),
                            tr!("report"),
                            Some(tr!("package_hint").into()),
                        )
                        .child(theme.button(
                            "export-package",
                            tr!("create_package"),
                            !self.busy,
                            cx.listener(|_, _, _, cx| Self::export_diagnostics(true, cx)),
                        )),
                ),
            )
            .child(section_title(tr!("related")).mt_5().mb_1())
            .child(
                gpui::div().flex().child(
                    fluent_gpui::HyperlinkButton::new("privacy-policy", tr!("privacy"))
                        .compact(true)
                        .light_theme(theme.light)
                        .with_accent(theme.accent)
                        .on_click(|_, _, cx| cx.open_url(crate::analytics::POLICY)),
                ),
            )
    }

    pub(in crate::app) fn update_app_settings(
        &mut self,
        update: impl FnOnce(&mut AppSettings),
        cx: &mut Context<Self>,
    ) -> bool {
        let mut next = self.app_settings.clone();
        update(&mut next);
        if next == self.app_settings {
            return true;
        }
        if !self.preview_mock
            && let Err(error) = next.save()
        {
            self.report_error(error);
            return false;
        }
        self.app_settings = next;
        cx.notify();
        true
    }

    fn language_picker(&self, theme: Theme, cx: &Context<Self>) -> Div {
        Dropdown {
            label: tr!("language"),
            value: self.app_settings.language.label().into(),
            options: [Language::System, Language::English, Language::Portuguese]
                .map(|language| (language.label().into(), language))
                .into(),
            width: 216.,
            enabled: !self.busy && !self.switching,
        }
        .render(theme, cx, Self::change_language)
    }

    pub(in crate::app) fn change_language(&mut self, language: Language, cx: &mut Context<Self>) {
        if self.app_settings.language == language {
            return;
        }
        let next = AppSettings {
            language,
            ..self.app_settings.clone()
        };
        if !self.preview_mock
            && let Err(error) = next.save()
        {
            self.report_error(error);
            return;
        }
        self.app_settings = next;
        language.apply();
        self.status.clear();
        self.shortcut_edit_error = None;
        if !self.preview_mock {
            self.sync_shortcuts();
            if self.shortcut_service_error.is_some() {
                self.shortcut_service_error = Some(tr!("no_shortcuts").into());
            }
            // A failed brightness probe may have cached an explanation in the old language.
            if self
                .displays
                .iter()
                .any(|display| display.brightness_error.is_some())
            {
                self.request_refresh(cx);
            }
            if self.startup_error.is_some() {
                self.request_startup(None, cx);
            }
        }
        cx.refresh_windows();
        cx.notify();
    }

    fn theme_picker(&self, theme: Theme, _window: &Window, cx: &Context<Self>) -> Div {
        Dropdown {
            label: tr!("theme"),
            value: self.theme_choice.label().into(),
            options: ThemeChoice::ALL
                .map(|choice| (choice.label().into(), choice))
                .into(),
            width: 216.,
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
                    Ok(enabled) => {
                        if desired.is_some() {
                            crate::analytics::capture(
                                "startup_setting_changed",
                                [("enabled", enabled.into())],
                            );
                        }
                        panel.startup_enabled = Some(enabled);
                    }
                    Err(error) if desired.is_some() => {
                        panel.startup_error =
                            Some(tr!("startup_change", error = format!("{error:#}")));
                    }
                    Err(error) => {
                        panel.startup_enabled = None;
                        panel.startup_error =
                            Some(tr!("startup_read", error = format!("{error:#}")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn brightness_flyout_switch(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> fluent_gpui::ToggleSwitch {
        let owner = cx.entity().downgrade();
        fluent_gpui::ToggleSwitch::new("show-brightness-flyout", tr!("flyout"))
            .state_labels(tr!("off"), tr!("on"))
            .on(self.app_settings.show_brightness_flyout)
            .light_theme(theme.light)
            .with_accent(theme.accent)
            .on_changed(move |enabled, _, cx| {
                let _ = owner.update(cx, |panel, cx| {
                    if panel.preview_mock {
                        panel.app_settings.show_brightness_flyout = enabled;
                        cx.notify();
                        return;
                    }
                    if panel.app_settings.show_brightness_flyout != enabled {
                        let mut next = panel.app_settings.clone();
                        next.show_brightness_flyout = enabled;
                        match next.save() {
                            Ok(()) => panel.app_settings = next,
                            Err(error) => panel.report_error(error),
                        }
                        cx.notify();
                    }
                });
            })
    }

    fn export_diagnostics(package: bool, cx: &mut Context<Self>) {
        let dir = std::env::var_os("USERPROFILE")
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        let path = cx.prompt_for_new_path(
            &dir,
            Some(if package {
                tr!("report_file")
            } else {
                tr!("diagnostics_file")
            }),
        );
        cx.spawn(async move |panel, cx| {
            let result = path.await;
            let _ = panel.update(cx, |panel, cx| {
                match result {
                    Ok(Ok(Some(path))) => panel.work(
                        tr!("saving_diagnostics"),
                        move || crate::logs::export(&path, package),
                        |panel, _, _| panel.status = tr!("diagnostics_saved").into(),
                        cx,
                    ),
                    Ok(Ok(None)) => return,
                    Ok(Err(error)) => panel.report_error(error),
                    Err(error) => panel.report_error(error.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn analytics_switch(&self, theme: Theme, cx: &Context<Self>) -> fluent_gpui::ToggleSwitch {
        let owner = cx.entity().downgrade();
        fluent_gpui::ToggleSwitch::new("analytics", tr!("diagnostic_data"))
            .state_labels(tr!("off"), tr!("on"))
            .on(!self.store_screenshot && crate::analytics::enabled())
            .enabled(
                self.store_screenshot
                    || (crate::analytics::available()
                        && (!self.preview_mock || crate::analytics::is_preview())),
            )
            .light_theme(theme.light)
            .with_accent(theme.accent)
            .on_changed(move |enabled, _, cx| {
                let _ = owner.update(cx, |panel, cx| {
                    if let Err(error) = crate::analytics::set_enabled(enabled) {
                        panel.report_error(error);
                    }
                    cx.refresh_windows();
                    cx.notify();
                });
            })
    }

    fn restore_brightness_switch(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> fluent_gpui::ToggleSwitch {
        let owner = cx.entity().downgrade();
        fluent_gpui::ToggleSwitch::new("restore-brightness", tr!("restore_brightness"))
            .state_labels(tr!("off"), tr!("on"))
            .on(self.app_settings.restore_brightness.is_some())
            .light_theme(theme.light)
            .with_accent(theme.accent)
            .on_changed(move |enabled, _, cx| {
                let _ = owner.update(cx, |panel, cx| {
                    let levels = enabled.then(|| {
                        panel
                            .active_displays()
                            .filter_map(|d| Some((d.id.clone(), d.brightness?)))
                            .collect()
                    });
                    if panel.update_app_settings(|s| s.restore_brightness = levels, cx) {
                        panel.pending_restore.clear();
                    }
                    cx.notify();
                });
            })
    }

    fn startup_switch(&self, theme: Theme, cx: &Context<Self>) -> fluent_gpui::ToggleSwitch {
        let owner = cx.entity().downgrade();
        fluent_gpui::ToggleSwitch::new("start-with-windows", tr!("startup"))
            .state_labels(tr!("off"), tr!("on"))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_preserves_legacy_preferences_and_roundtrips() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");
        assert_eq!(AppSettings::load_from(&path).language, Language::System);
        for json in [
            r#"{"show_brightness_flyout":false}"#,
            r#"{"show_brightness_flyout":false,"language":"fr"}"#,
        ] {
            fs::write(&path, json)?;
            let mut settings = AppSettings::load_from(&path);
            assert_eq!(settings.language, Language::System);
            assert!(settings.restore_brightness.is_none());
            assert!(!settings.show_brightness_flyout);
            for language in [Language::Portuguese, Language::English, Language::System] {
                settings.language = language;
                settings.save_to(&path)?;
                assert_eq!(AppSettings::load_from(&path), settings);
            }
        }
        Ok(())
    }

    #[test]
    fn brightness_flyout_setting_defaults_on_and_roundtrips() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");

        assert!(AppSettings::load_from(&path).show_brightness_flyout);

        let disabled = AppSettings {
            show_brightness_flyout: false,
            ..AppSettings::default()
        };
        disabled.save_to(&path)?;
        assert_eq!(AppSettings::load_from(&path), disabled);

        let enabled = AppSettings {
            show_brightness_flyout: true,
            ..AppSettings::default()
        };
        enabled.save_to(&path)?;
        assert_eq!(AppSettings::load_from(&path), enabled);

        let custom = AppSettings {
            restore_brightness: Some([("monitor".into(), 37)].into()),
            language: Language::Portuguese,
            show_brightness_flyout: false,
            seen_welcome_tour: true,
            seen_profile_tip: true,
            seen_shortcuts_tip: true,
            skip_power_off_confirm: true,
            skip_power_off_all_confirm: false,
        };
        custom.save_to(&path)?;
        assert_eq!(AppSettings::load_from(&path), custom);

        fs::write(&path, "not valid json")?;
        assert_eq!(AppSettings::load_from(&path), AppSettings::default());
        Ok(())
    }
}
