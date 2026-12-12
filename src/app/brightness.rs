//! Brightness requests from the tray, main window and keyboard.
pub(super) mod tray_brightness;

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use gpui::{Context, Task};

use super::DisplayPanel;

const BRIGHTNESS_SESSION: Duration = Duration::from_secs(2);
const READBACK_DELAY: Duration = Duration::from_millis(250);

pub(super) struct BrightnessUpdate {
    desired: u32,
    in_flight: bool,
    readback: Option<Task<()>>,
}

#[derive(Clone, Copy)]
enum BrightnessRequest {
    Write,
    Read,
}

impl DisplayPanel {
    pub(super) fn shortcut_brightness(
        &mut self,
        direction: i32,
        headless: bool,
        cx: &mut Context<Self>,
    ) {
        let delta = direction * self.shortcut_step();
        let now = Instant::now();
        let previous = self.last_brightness_shortcut.replace(now);
        if headless && previous.is_none_or(|time| now.duration_since(time) >= BRIGHTNESS_SESSION) {
            self.request_refresh(cx);
        }
        if self.busy || self.switching || self.refresh_pending {
            self.queued_brightness.push(delta);
        } else {
            self.step_all_brightness(&[delta], cx);
        }
    }

    pub(super) fn step_all_brightness(&mut self, steps: &[i32], cx: &mut Context<Self>) {
        let ids: Vec<_> = self
            .active_displays()
            .filter(|display| display.brightness_control.is_some() && display.brightness.is_some())
            .map(|display| display.id.clone())
            .collect();
        for id in ids {
            if let Some(level) = self.brightness_level(&id) {
                self.brightness(&id, stepped_level(level, steps), cx);
            }
        }
    }

    pub(super) fn brightness_in_flight(&self) -> bool {
        self.brightness_updates
            .values()
            .any(|update| update.in_flight)
    }

    pub(super) fn brightness_level(&self, id: &str) -> Option<u32> {
        self.brightness_updates
            .get(id)
            .map(|update| update.desired)
            .or_else(|| {
                self.displays
                    .iter()
                    .find(|display| display.id == id && display.active)?
                    .brightness
            })
    }

    pub(super) fn step_brightness(&mut self, id: &str, delta: i32, cx: &mut Context<Self>) {
        if let Some(level) = self.brightness_level(id) {
            self.brightness(id, stepped_level(level, &[delta]), cx);
        }
    }

    pub(super) fn brightness(&mut self, id: &str, level: u32, cx: &mut Context<Self>) {
        if self.busy
            || self.switching
            || self.brightness_level(id).is_none_or(|shown| shown == level)
        {
            return;
        }
        if self.refresh_in_flight {
            self.power_probe_paused
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let update = self
            .brightness_updates
            .entry(id.to_owned())
            .or_insert(BrightnessUpdate {
                desired: level,
                in_flight: false,
                readback: None,
            });
        update.desired = level;
        update.readback = None;
        if !update.in_flight {
            self.send_brightness(id, BrightnessRequest::Write, cx);
        }
        if self.error {
            self.error = false;
            self.status.clear();
        }
        cx.notify();
    }

    fn send_brightness(&mut self, id: &str, request: BrightnessRequest, cx: &mut Context<Self>) {
        let Some(control) = self
            .displays
            .iter()
            .find(|display| display.id == id && display.active)
            .and_then(|display| display.brightness_control.as_ref())
        else {
            self.brightness_updates.remove(id);
            return;
        };
        let control = Arc::clone(control);
        let update = self
            .brightness_updates
            .get_mut(id)
            .expect("brightness update exists");
        let requested = update.desired;
        update.in_flight = true;
        let worker = cx.background_executor().spawn(async move {
            match request {
                BrightnessRequest::Write => control.write(requested),
                BrightnessRequest::Read => control.read(),
            }
        });
        let id = id.to_owned();
        cx.spawn(async move |panel, cx| {
            let result = worker.await;
            let _ = panel.update(cx, |panel, cx| {
                panel.brightness_finished(id, request, requested, result, cx);
            });
        })
        .detach();
    }

    fn brightness_finished(
        &mut self,
        id: String,
        request: BrightnessRequest,
        requested: u32,
        result: Result<u32>,
        cx: &mut Context<Self>,
    ) {
        let Some(update) = self.brightness_updates.get_mut(&id) else {
            self.power_probe_paused.store(
                self.brightness_in_flight(),
                std::sync::atomic::Ordering::Relaxed,
            );
            return;
        };
        update.in_flight = false;
        let desired = update.desired;
        if let Ok(actual) = result
            && let Some(display) = self.displays.iter_mut().find(|display| display.id == id)
        {
            display.brightness = Some(actual);
        }

        if desired != requested && result.as_ref().ok().is_none_or(|actual| *actual != desired) {
            // Keep only the newest input while the monitor handles the current command.
            self.send_brightness(&id, BrightnessRequest::Write, cx);
        } else {
            match (request, result) {
                (BrightnessRequest::Write, Ok(_)) => self.schedule_brightness_readback(&id, cx),
                (BrightnessRequest::Write, Err(error)) => {
                    self.brightness_updates.remove(&id);
                    self.report_error(error);
                }
                (BrightnessRequest::Read, _) => {
                    self.brightness_updates.remove(&id);
                }
            }
        }
        self.power_probe_paused.store(
            self.brightness_in_flight(),
            std::sync::atomic::Ordering::Relaxed,
        );
        cx.notify();
        self.start_pending_work(cx);
    }

    fn schedule_brightness_readback(&mut self, id: &str, cx: &mut Context<Self>) {
        let monitor = id.to_owned();
        let timer = cx.background_executor().timer(READBACK_DELAY);
        let readback = cx.spawn(async move |panel, cx| {
            timer.await;
            let _ = panel.update(cx, |panel, cx| {
                if panel.busy || panel.switching {
                    panel.brightness_updates.remove(&monitor);
                    cx.notify();
                } else if panel
                    .brightness_drag
                    .as_ref()
                    .is_some_and(|(_, id)| *id == monitor)
                {
                    panel.schedule_brightness_readback(&monitor, cx);
                } else {
                    panel.send_brightness(&monitor, BrightnessRequest::Read, cx);
                }
            });
        });
        if let Some(update) = self.brightness_updates.get_mut(id) {
            update.readback = Some(readback);
        }
    }
}

// Clamp after each keypress, but dispatch only the final value after a scan.
fn stepped_level(level: u32, steps: &[i32]) -> u32 {
    steps.iter().fold(level as i32, |value, &step| {
        value.saturating_add(step).clamp(0, 100)
    }) as u32
}

#[cfg(test)]
#[test]
fn queued_steps_preserve_direction_changes_at_limits() {
    assert_eq!(stepped_level(98, &[5, -5]), 95);
    assert_eq!(stepped_level(1, &[-5, 5]), 5);
    assert_eq!(stepped_level(70, &[5, 5, 5]), 85);
    assert_eq!(stepped_level(45, &[5, -5]), 45);
}

pub(super) const ROLLBACK_BRIGHTNESS_DELAYS_MS: [u64; 4] = [100, 200, 350, 650];

// After restoring a layout, the monitors can be active before DDC/CI is back.
pub(super) fn scan_after_rollback(
    expected: &std::collections::BTreeSet<String>,
    delays_ms: &[u64],
    mut read: impl FnMut() -> Result<crate::displays::Snapshot>,
) -> Result<crate::displays::Snapshot> {
    let mut delays = delays_ms.iter();
    loop {
        let result = read();
        if result.as_ref().is_ok_and(|snapshot| {
            expected.is_empty()
                || snapshot.active.is_some()
                    && expected.iter().all(|id| {
                        snapshot.displays.iter().any(|display| {
                            &display.id == id && display.active && display.brightness.is_some()
                        })
                    })
        }) {
            return result;
        }
        let Some(delay) = delays.next() else {
            return result;
        };
        std::thread::sleep(Duration::from_millis(*delay));
    }
}

#[cfg(test)]
mod rollback_tests {
    use super::*;
    use crate::{displays, profiles::Layout};
    use std::collections::BTreeSet;

    fn reading(control_available: bool) -> displays::Snapshot {
        let mut displays = displays::preview_displays();
        if !control_available {
            displays[0].brightness = None;
        }
        displays::Snapshot {
            active: Some(
                displays
                    .iter()
                    .map(|d| (d.id.clone(), d.settings))
                    .collect::<Layout>(),
            ),
            displays,
            power_complete: false,
        }
    }

    #[test]
    fn returns_brightness_without_manual_refresh_after_rollback() {
        let expected = BTreeSet::from([reading(false).displays[0].id.clone()]);
        let mut count = 0;
        let snapshot = scan_after_rollback(&expected, &[0, 0], || {
            count += 1;
            Ok(reading(count >= 2))
        })
        .unwrap();
        assert_eq!(count, 2);
        assert!(snapshot.displays[0].brightness.is_some());
    }

    #[test]
    fn gives_up_without_reusing_stale_controls() {
        let expected = BTreeSet::from([reading(false).displays[0].id.clone()]);
        let mut count = 0;
        let snapshot = scan_after_rollback(&expected, &[0, 0], || {
            count += 1;
            Ok(reading(false))
        })
        .unwrap();
        assert_eq!(count, 3);
        assert!(snapshot.displays[0].brightness.is_none());
    }
}
