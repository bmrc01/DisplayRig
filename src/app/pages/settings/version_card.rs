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
            tr!("store_version", version = env!("CARGO_PKG_VERSION"))
        } else {
            tr!("version", version = env!("CARGO_PKG_VERSION"))
        };
        let mut expander = fluent_gpui::SettingsExpander::new("about-settings", tr!("brand"))
            .bitmap_header_icon(img(APP_ICON.clone()).size(px(20.)).flex_shrink_0())
            .content(div().text_color(theme.secondary).child(version))
            .light_theme(theme.light)
            .default_expanded(true);

        if self.packaged {
            expander = expander
                .item(
                    fluent_gpui::SettingsCard::new("store-updates", tr!("store_managed"))
                        .description(tr!("store_auto"))
                        .content(theme.button(
                            "open-store",
                            tr!("open_store"),
                            true,
                            |_, _, cx| cx.open_url(STORE_PRODUCT_URL),
                        )),
                )
                .item(
                    fluent_gpui::SettingsCard::new("store-review", tr!("rate_displayrig"))
                        .description(tr!("store_review"))
                        .content(theme.button("rate-app", tr!("rate_app"), true, |_, _, cx| {
                            cx.open_url(STORE_REVIEW_URL)
                        })),
                );
        } else {
            expander = expander.item(self.velopack_updates_item(theme, cx));
        }

        expander = expander.item(
            fluent_gpui::SettingsCard::new("release-notes", tr!("whats_new"))
                .description(tr!("notes"))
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
            None => (tr!("updates"), Some(tr!("setup").into()), None),
            Some(State::Checking) => (tr!("checking_updates"), None, None),
            Some(State::Current) => (
                tr!("up_to_date"),
                None,
                Some((Action::Check, tr!("check_updates"))),
            ),
            Some(State::CheckFailed) => (
                tr!("check_failed"),
                Some(tr!("retry_online").into()),
                Some((Action::Check, tr!("retry"))),
            ),
            Some(State::Available { update, failed }) => {
                let version = &update.TargetFullRelease.Version;
                if *failed {
                    (
                        tr!("download_failed"),
                        Some(tr!("available_version", version = version).into()),
                        Some((Action::Download, tr!("retry_download"))),
                    )
                } else {
                    (
                        tr!("available"),
                        Some(tr!("available_version", version = version).into()),
                        Some((Action::Download, tr!("download"))),
                    )
                }
            }
            Some(State::Downloading { version, percent }) => {
                let detail = match percent {
                    Some(100) => tr!("verifying", version = version),
                    Some(percent) => tr!("download_progress", version = version, percent = percent),
                    None => tr!("starting_download", version = version),
                };
                (tr!("downloading"), Some(detail.into()), None)
            }
            Some(State::Ready { asset, failed }) => {
                let detail = if !can_restart {
                    tr!("finish_changes").into()
                } else if *failed {
                    tr!("restart_failed").into()
                } else {
                    tr!("next_launch", version = asset.Version)
                };
                (
                    tr!("ready"),
                    Some(detail.into()),
                    Some((Action::Restart, tr!("restart"))),
                )
            }
            Some(State::Restarting) => (tr!("restarting"), Some(tr!("reopen").into()), None),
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
                tr!("update_download"),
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
