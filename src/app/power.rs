use anyhow::Result;
use gpui::{Context, FocusHandle, Window};

use super::DisplayPanel;
use crate::analytics::diagnostics::{FailureInfo, classify_anyhow};
use crate::displays::PowerControl;

/// Snapshot of eligible display IDs captured when opening a power-off confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct PowerConfirmTarget {
    pub ids: Vec<String>,
    pub display_name: Option<String>,
    pub all_displays: bool,
    pub has_internal: bool,
}

pub(in crate::app) struct PowerConfirmState {
    pub target: PowerConfirmTarget,
    pub dont_ask_again: bool,
    pub cancel_focus: FocusHandle,
    pub return_focus: Option<FocusHandle>,
}

fn power_failures<T>(
    items: Vec<(String, T)>,
    mut off: impl FnMut(T) -> Result<()>,
) -> (Vec<String>, Option<FailureInfo>) {
    let mut messages = Vec::new();
    let mut first_failure = None;
    for (name, target) in items {
        if let Err(error) = off(target) {
            if first_failure.is_none() {
                first_failure = Some(classify_anyhow(&error));
            }
            messages.push(format!("{name}: {error:#}"));
        }
    }
    (messages, first_failure)
}

impl DisplayPanel {
    pub(super) fn power_ready(&self) -> bool {
        !self.busy && !self.switching && !self.brightness_in_flight()
    }

    pub(in crate::app) fn needs_power_confirm(&self, all_displays: bool) -> bool {
        if all_displays {
            !self.app_settings.skip_power_off_all_confirm
        } else {
            !self.app_settings.skip_power_off_confirm
        }
    }

    pub(in crate::app) fn snapshot_power_targets(
        &self,
        target: Option<&str>,
    ) -> Option<PowerConfirmTarget> {
        let selected: Vec<_> = self
            .active_displays()
            .filter(|d| d.can_power_off() && target.is_none_or(|id| id == d.id))
            .collect();
        if selected.is_empty() {
            return None;
        }
        let all_displays = target.is_none();
        let display_name = (!all_displays).then(|| selected[0].name.clone());
        let has_internal = self.active_displays().any(|d| d.is_internal);
        Some(PowerConfirmTarget {
            ids: selected.into_iter().map(|d| d.id.clone()).collect(),
            display_name,
            all_displays,
            has_internal,
        })
    }

    pub(in crate::app) fn request_home_power_off(
        &mut self,
        id: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.preview_mock || !self.power_ready() {
            return;
        }
        if !self.needs_power_confirm(false) {
            self.power_off(Some(id), cx);
            return;
        }
        if let Some(target) = self.snapshot_power_targets(Some(&id)) {
            let return_focus = window.focused(cx);
            self.dismiss_transient_overlays();
            self.home_power_confirm = Some(PowerConfirmState {
                target,
                dont_ask_again: false,
                cancel_focus: cx.focus_handle().tab_stop(true),
                return_focus,
            });
            cx.notify();
        }
    }

    pub(in crate::app) fn confirm_power_off(
        &mut self,
        target: PowerConfirmTarget,
        dont_ask_again: bool,
        cx: &mut Context<Self>,
    ) {
        if self.preview_mock || !self.power_ready() {
            return;
        }
        let selected = self.revalidate_power_targets(&target.ids);
        if selected.is_empty() {
            return;
        }
        if dont_ask_again {
            self.update_app_settings(
                |settings| {
                    if target.all_displays {
                        settings.skip_power_off_all_confirm = true;
                    } else {
                        settings.skip_power_off_confirm = true;
                    }
                },
                cx,
            );
        }
        self.start_power_off(selected, target.all_displays, cx);
    }

    pub(super) fn power_off(&mut self, target: Option<String>, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot_power_targets(target.as_deref()) else {
            return;
        };
        if self.preview_mock || !self.power_ready() {
            return;
        }
        let selected = self.revalidate_power_targets(&snapshot.ids);
        if !selected.is_empty() {
            self.start_power_off(selected, snapshot.all_displays, cx);
        }
    }

    fn revalidate_power_targets(&self, ids: &[String]) -> Vec<(String, String)> {
        // Revalidate every snapshotted ID against current live eligibility so newly
        // connected displays are never silently included in an older confirmation.
        ids.iter()
            .filter_map(|id| {
                self.active_displays()
                    .find(|d| d.id == *id && d.can_power_off())
                    .map(|d| (d.name.clone(), d.id.clone()))
            })
            .collect()
    }

    fn start_power_off(
        &mut self,
        selected: Vec<(String, String)>,
        all_displays: bool,
        cx: &mut Context<Self>,
    ) {
        if self.refresh_in_flight {
            self.power_probe_paused
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let display_count = selected.len();
        self.work(
            tr!("powering_off"),
            move || Ok(power_failures(selected, |id| PowerControl::off_active(&id))),
            move |panel, (failures, first_failure), _| {
                crate::analytics::capture(
                    "monitors_powered_off",
                    [
                        ("all_displays", all_displays.into()),
                        ("display_count", display_count.into()),
                        ("failed_count", failures.len().into()),
                    ],
                );
                panel.power_probe_paused.store(
                    panel.brightness_in_flight(),
                    std::sync::atomic::Ordering::Relaxed,
                );
                if !failures.is_empty() {
                    let mut attrs = first_failure
                        .unwrap_or_else(FailureInfo::unknown)
                        .log_attributes("power_off");
                    attrs.push(("failed_count", failures.len().into()));
                    crate::logs::error_with("Monitor power command failed", attrs);
                    crate::tray::show_error(&tr!("power_failed", monitors = failures.join("\n")));
                }
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_commands_produce_no_alert() {
        let (failures, info) = power_failures(vec![("AOC".into(), 1)], |_| Ok(()));
        assert!(failures.is_empty());
        assert!(info.is_none());
    }

    #[test]
    fn attempts_all_targets_and_reports_only_rejections() {
        let mut called = Vec::new();
        let (failures, info) = power_failures(
            vec![
                ("unknown support".into(), 1),
                ("rejected".into(), 2),
                ("next display".into(), 3),
            ],
            |id| {
                called.push(id);
                if id == 2 {
                    anyhow::bail!("monitor rejected power off")
                }
                Ok(())
            },
        );
        assert_eq!(called, vec![1, 2, 3]);
        assert_eq!(failures, ["rejected: monitor rejected power off"]);
        assert_eq!(info, Some(FailureInfo::unknown()));
    }

    #[test]
    fn power_off_target_selection_skips_internal_panels() {
        let panel = DisplayPanel::preview_panel();
        let all = panel
            .snapshot_power_targets(None)
            .expect("preview external monitor");
        assert_eq!(all.ids, vec!["preview-1"]);
        assert!(all.all_displays);
        assert!(all.has_internal);
        assert!(panel.snapshot_power_targets(Some("preview-2")).is_none());
    }

    #[test]
    fn confirmation_policy_tracks_single_and_all_separately() {
        let mut panel = DisplayPanel::preview_panel();
        assert!(panel.needs_power_confirm(false));
        assert!(panel.needs_power_confirm(true));

        panel.app_settings.skip_power_off_confirm = true;
        assert!(!panel.needs_power_confirm(false));
        assert!(panel.needs_power_confirm(true));

        panel.app_settings.skip_power_off_all_confirm = true;
        assert!(!panel.needs_power_confirm(true));
    }

    #[test]
    fn revalidation_rejects_disconnected_or_internal_targets() {
        let panel = DisplayPanel::preview_panel();
        assert_eq!(
            panel.revalidate_power_targets(&[
                "preview-1".into(),
                "preview-2".into(),
                "gone".into(),
            ]),
            vec![("Dell UltraSharp".into(), "preview-1".into())]
        );
        assert!(panel.revalidate_power_targets(&["gone".into()]).is_empty());
    }
}
