use anyhow::Result;
use gpui::Context;

use super::Panel;

fn execute_power<T>(
    items: Vec<(String, Option<T>)>,
    mut off: impl FnMut(T) -> Result<()>,
) -> String {
    items
        .into_iter()
        .map(|(name, control)| {
            let result = match control {
                Some(control) => match off(control) {
                    Ok(()) => "command sent".to_owned(),
                    Err(e) => format!("failed: {e:#}"),
                },
                None => "unsupported or unavailable; left on".to_owned(),
            };
            format!("{name}: {result}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl Panel {
    pub(crate) fn power_ready(&self) -> bool {
        !self.busy && !self.switching && !self.brightness_in_flight()
    }

    pub(crate) fn power_off(&mut self, target: Option<String>, cx: &mut Context<Self>) {
        if self.preview_mock || !self.power_ready() {
            return;
        }

        let selected: Vec<_> = self
            .active_displays()
            .filter(|d| target.as_ref().is_none_or(|id| *id == d.id))
            .map(|d| (d.name.clone(), d.power_control.clone()))
            .collect();

        if !selected.iter().any(|(_, control)| control.is_some()) {
            return;
        }

        self.work("Turning off supported monitors…", move || {

            Ok(execute_power(selected, |control| control.off()))
        }, |_, report, _| {

            crate::tray::show_error(&format!("Monitor power results (a physical power button may be needed to turn a monitor back on):\n\n{report}"));

        }, cx);
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn partial_results_do_not_call_unsupported_and_report_failure() {
        let mut called = Vec::new();
        let report = execute_power(
            vec![
                ("supported".into(), Some(1)),
                ("unsupported".into(), None),
                ("failed".into(), Some(2)),
            ],
            |id| {
                called.push(id);
                if id == 2 {
                    anyhow::bail!("rejected")
                }
                Ok(())
            },
        );
        assert_eq!(called, vec![1, 2]);
        assert!(report.contains("supported: command sent"));
        assert!(report.contains("unsupported: unsupported or unavailable; left on"));
        assert!(report.contains("failed: failed: rejected"));
    }
}
