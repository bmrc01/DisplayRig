use anyhow::Result;
use gpui::Context;

use super::DisplayPanel;
use crate::displays::PowerControl;

fn power_failures<T>(items: Vec<(String, T)>, mut off: impl FnMut(T) -> Result<()>) -> Vec<String> {
    items
        .into_iter()
        .filter_map(|(name, target)| off(target).err().map(|error| format!("{name}: {error:#}")))
        .collect()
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
            .filter(|d| target.as_ref().is_none_or(|id| *id == d.id))
            .map(|d| (d.name.clone(), d.id.clone()))
            .collect();
        if selected.is_empty() {
            return;
        }
        if self.refresh_in_flight {
            self.power_probe_paused
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.work(
            "Turning off monitors.",
            move || Ok(power_failures(selected, |id| PowerControl::off_active(&id))),
            |panel, failures, _| {
                panel.power_probe_paused.store(
                    panel.brightness_in_flight(),
                    std::sync::atomic::Ordering::Relaxed,
                );
                if !failures.is_empty() {
                    crate::tray::show_error(&format!(
                        "Could not send power off to the following monitors:\n\n{}",
                        failures.join("\n")
                    ));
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
        assert!(power_failures(vec![("AOC".into(), 1)], |_| Ok(())).is_empty());
    }

    #[test]
    fn attempts_all_targets_and_reports_only_rejections() {
        let mut called = Vec::new();
        let failures = power_failures(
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
    }
}
