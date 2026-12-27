use gpui::{Context, Div, SharedString, div, img, prelude::*, px};

use crate::updates::State;

use crate::app::theme::{ButtonStyle, Theme, icon};
use crate::app::{APP_ICON, DisplayPanel};

const STORE_PRODUCT_URL: &str = "ms-windows-store://pdp/?ProductId=9p0vgmpcnxvk";
const STORE_REVIEW_URL: &str = "ms-windows-store://review/?ProductId=9p0vgmpcnxvk";
const RELEASE_NOTES_URL: &str = concat!(
    env!("CARGO_PKG_REPOSITORY"),
    "/releases/tag/v",
    env!("CARGO_PKG_VERSION"),
);
const ICON_OPEN_EXTERNAL: &str = "\u{e8a7}";

#[derive(Clone, Copy)]
enum Action {
    Check,
    Download,
    Restart,
}

impl DisplayPanel {
    pub(in crate::app) fn version_card(&self, theme: Theme, cx: &Context<Self>) -> Div {
        let version = if self.packaged {
            concat!("Version ", env!("CARGO_PKG_VERSION"), " · Microsoft Store")
        } else {
            concat!("Version ", env!("CARGO_PKG_VERSION"))
        };
        let mut expander = fluent_gpui::SettingsExpander::new("about-settings", "DisplayRig")
            .bitmap_header_icon(img(APP_ICON.clone()).size(px(20.)).flex_shrink_0())
            .content(div().text_color(theme.secondary).child(version))
            .light_theme(theme.light)
            .default_expanded(true);

        if self.packaged {
            expander = expander
                .item(
                    fluent_gpui::SettingsCard::new("store-updates", "Managed by Microsoft Store")
                        .description("Updates are delivered automatically through Microsoft Store.")
                        .content(theme.button(
                            "open-store",
                            "Open Microsoft Store",
                            true,
                            |_, _, cx| cx.open_url(STORE_PRODUCT_URL),
                        )),
                )
                .item(
                    fluent_gpui::SettingsCard::new("store-review", "Rate DisplayRig")
                        .description("Leave a review on Microsoft Store.")
                        .content(theme.button("rate-app", "Rate app", true, |_, _, cx| {
                            cx.open_url(STORE_REVIEW_URL)
                        })),
                );
        } else {
            expander = expander.item(self.velopack_updates_item(theme, cx));
        }

        expander = expander.item(
            fluent_gpui::SettingsCard::new("release-notes", "What's new")
                .description("Read the release notes for this version.")
                .action_icon(icon(ICON_OPEN_EXTERNAL, 13.))
                .on_click(|_, _, cx| cx.open_url(RELEASE_NOTES_URL)),
        );

        div().w_full().child(expander)
    }

    fn velopack_updates_item(&self, theme: Theme, cx: &Context<Self>) -> fluent_gpui::SettingsCard {
        #[cfg(feature = "visual-tests")]
        let state = self
            .preview_update_state
            .as_ref()
            .or_else(|| self.updates.as_ref().map(|updates| &updates.read(cx).state));
        #[cfg(not(feature = "visual-tests"))]
        let state = self.updates.as_ref().map(|updates| &updates.read(cx).state);
        let can_restart = self.can_restart_for_update();
        let (title, detail, button): (&str, Option<SharedString>, _) = match state {
            None => (
                "App updates",
                Some("Install DisplayRig from Setup to receive updates.".into()),
                None,
            ),
            Some(State::Checking) => ("Checking for updates…", None, None),
            Some(State::Current) => (
                "You're up to date",
                None,
                Some((Action::Check, "Check for updates")),
            ),
            Some(State::CheckFailed) => (
                "Couldn't check for updates",
                Some("Try again when you're connected.".into()),
                Some((Action::Check, "Retry")),
            ),
            Some(State::Available { update, failed }) => {
                let version = &update.TargetFullRelease.Version;
                if *failed {
                    (
                        "Couldn't download the update",
                        Some(format!("DisplayRig {version} is available.").into()),
                        Some((Action::Download, "Retry download")),
                    )
                } else {
                    (
                        "Update available",
                        Some(format!("DisplayRig {version} is available.").into()),
                        Some((Action::Download, "Download")),
                    )
                }
            }
            Some(State::Downloading { version, percent }) => {
                let detail = match percent {
                    Some(100) => format!("Verifying DisplayRig {version}…"),
                    Some(percent) => format!("DisplayRig {version} · {percent}% downloaded"),
                    None => format!("Starting download of DisplayRig {version}…"),
                };
                ("Downloading update", Some(detail.into()), None)
            }
            Some(State::Ready { asset, failed }) => {
                let detail = if !can_restart {
                    "Finish the current display changes to restart.".into()
                } else if *failed {
                    "Couldn't restart for the update. Try again.".into()
                } else {
                    format!(
                        "DisplayRig {} will install the next time you launch the app.",
                        asset.Version
                    )
                };
                (
                    "Ready to install",
                    Some(detail.into()),
                    Some((Action::Restart, "Restart to update")),
                )
            }
            Some(State::Restarting) => (
                "Restarting to update…",
                Some("DisplayRig will reopen after the update is installed.".into()),
                None,
            ),
        };
        // SettingsExpander already aligns the item with the header text.
        let mut updates = fluent_gpui::SettingsCard::new("app-updates", title);
        if let Some(detail) = detail {
            updates = updates.description(detail);
        }
        if let Some((action, label)) = button {
            let (style, enabled) = match action {
                Action::Check => (ButtonStyle::Standard, true),
                Action::Download => (ButtonStyle::Accent, true),
                Action::Restart => (ButtonStyle::Accent, can_restart),
            };
            updates = updates.content(
                theme
                    .styled_button(
                        "app-update-action",
                        style,
                        enabled,
                        cx.listener(move |panel, _, _, cx| {
                            if matches!(action, Action::Restart) && !panel.can_restart_for_update()
                            {
                                return;
                            }
                            if let Some(updates) = &panel.updates {
                                updates.update(cx, |updates, cx| match action {
                                    Action::Check => updates.check(cx),
                                    Action::Download => updates.download(cx),
                                    Action::Restart => updates.restart(cx),
                                });
                            }
                        }),
                    )
                    .label(label),
            );
        }
        let progress = match state {
            Some(State::Downloading {
                percent: Some(percent),
                ..
            }) if *percent < 100 => Some(fluent_gpui::ProgressBar::new(
                "update-progress",
                "Update download",
                f32::from(*percent),
            )),
            Some(State::Checking | State::Downloading { .. } | State::Restarting) => Some(
                fluent_gpui::ProgressBar::indeterminate("update-working", title),
            ),
            _ => None,
        };
        if let Some(progress) = progress {
            updates = updates.footer(
                div()
                    .ml(px(58.))
                    .mr(px(44.))
                    .mb_3()
                    .child(progress.light_theme(theme.light).with_accent(theme.accent)),
            );
        }
        updates
    }

    fn can_restart_for_update(&self) -> bool {
        !self.switching && !self.busy && !self.brightness_in_flight() && !self.close_requested
    }
}
