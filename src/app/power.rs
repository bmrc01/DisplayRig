use anyhow::Result;
use gpui::Context;

use super::DisplayPanel;
use crate::analytics::diagnostics::{FailureInfo, classify_anyhow};
use crate::displays::PowerControl;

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

    pub(super) fn power_off(&mut self, target: Option<String>, cx: &mut Context<Self>) {
        if self.preview_mock || !self.power_ready() {
            return;
        }
        let selected: Vec<_> = self
            .active_displays()
            .filter(|d| d.can_power_off() && target.as_ref().is_none_or(|id| *id == d.id))
            .map(|d| (d.name.clone(), d.id.clone()))
            .collect();
        if selected.is_empty() {
            return;
        }
        if self.refresh_in_flight {
            self.power_probe_paused
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let all_displays = target.is_none();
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
        let displays = crate::displays::preview_displays();
        let selected: Vec<_> = displays
            .iter()
            .filter(|d| d.active && d.can_power_off())
            .map(|d| d.id.as_str())
            .collect();
        assert_eq!(selected, vec!["preview-1"]);
    }
}
