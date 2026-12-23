//! Brightness requests from the tray, main window and keyboard.
pub(super) mod brightness_hud;
pub(super) mod tray_brightness;

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use anyhow::Result;
use gpui::{Context, Task};

use super::DisplayPanel;
use crate::displays::{self, Display};

const RECOVERY_DELAYS_MS: [u64; 3] = [500, 1500, 4000];

fn merge_brightness(current: &mut [Display], scanned: Vec<Display>) -> bool {
    if current.len() != scanned.len()
        || current.iter().any(|old| {
            !scanned.iter().any(|new| {
                old.id == new.id && old.active == new.active && old.settings == new.settings
            })
        })
    {
        return false;
    }
    for fresh in scanned {
        if let Some(old) = current
            .iter_mut()
            .find(|old| old.id == fresh.id && old.active && old.brightness.is_none())
        {
            if fresh.brightness.is_some() || fresh.brightness_error.is_some() {
                old.brightness_error = fresh.brightness_error;
            }
            old.brightness = fresh.brightness;
            old.brightness_control = fresh.brightness_control;
        }
    }
    true
}

#[test]
fn recovery_only_fills_missing_levels_and_rejects_stale_topology() {
    let mut current = crate::displays::preview_displays();
    let mut fresh = current.clone();
    current[0].brightness = None;
    current[0].brightness_error = Some("Offline".into());
    current[1].brightness = Some(99);
    fresh[0].brightness = Some(42);
    let mut stale = fresh.clone();
    stale[1].active = false;
    assert!(!merge_brightness(&mut current, stale));
    assert!(current[0].brightness.is_none());
    assert!(merge_brightness(&mut current, fresh));
    assert_eq!(current[0].brightness, Some(42));
    assert!(current[0].brightness_error.is_none());
    assert_eq!(current[1].brightness, Some(99));
}

const BRIGHTNESS_SESSION: Duration = Duration::from_secs(2);
const READBACK_DELAY: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum BrightnessTarget {
    Hardware(String),
    Sdr(String),
}

impl BrightnessTarget {
    fn monitor_id(&self) -> &str {
        match self {
            Self::Hardware(id) | Self::Sdr(id) => id,
        }
    }
}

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
    pub(super) fn watch_colors(&mut self, cx: &mut Context<Self>) {
        if self.preview_mock || self.color_watch.is_some() {
            return;
        }
        // SDR white-level changes don't always produce a display-change event.
        self.color_watch = Some(cx.spawn(async move |panel, cx| {
            loop {
                let levels = cx
                    .background_executor()
                    .spawn(async { displays::hdr::tray_levels() })
                    .await;
                if let Ok(levels) = levels {
                    let _ = panel.update(cx, |panel, cx| {
                        if panel.busy
                            || panel.switching
                            || panel.refresh_in_flight
                            || !panel.brightness_updates.is_empty()
                        {
                            return;
                        }
                        if levels.len() != panel.active_displays().count()
                            || levels.iter().any(|level| {
                                !panel.active_displays().any(|display| {
                                    display.id == level.id
                                        && display.settings.hdr_enabled == level.active
                                })
                            })
                        {
                            panel.request_refresh(cx);
                            return;
                        }
                        for level in levels {
                            if let Some(display) = panel
                                .displays
                                .iter_mut()
                                .find(|display| display.id == level.id)
                                && display.sdr_brightness != level.sdr
                            {
                                display.sdr_brightness = level.sdr;
                                cx.notify();
                            }
                        }
                    });
                }
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        }));
    }

    pub(super) fn hdr_ready(&self) -> bool {
        self.power_ready() && !self.refresh_in_flight && !self.preview_mock
    }

    pub(super) fn toggle_hdr(&mut self, id: String, enabled: bool, cx: &mut Context<Self>) {
        if !self.hdr_ready() {
            return;
        }
        self.work(
            "Switching HDR…",
            move || {
                let result = displays::set_hdr(&id, enabled);
                Ok((result, displays::scan()))
            },
            move |panel, (result, snapshot), _| {
                panel.update_displays(snapshot);
                match result {
                    Ok(_) => {
                        crate::analytics::capture("hdr_toggled", [("enabled", enabled.into())])
                    }
                    Err(error) => {
                        crate::analytics::failure("hdr_failed", "switch", &error);
                        panel.report_error(error)
                    }
                }
            },
            cx,
        );
    }

    pub(super) fn brightness_hint(&self, display: &Display, compact: bool) -> String {
        if self.brightness_attempt < RECOVERY_DELAYS_MS.len() || self.brightness_retry.is_some() {
            "Reconnecting brightness control…".into()
        } else if compact {
            "Brightness unavailable · Check DDC/CI".into()
        } else {
            let reason = display
                .brightness_error
                .as_deref()
                .unwrap_or("Windows reported no brightness control");
            format!(
                "{reason}. For external displays, check DDC/CI in the monitor menu, then select Refresh."
            )
        }
    }

    pub(super) fn schedule_brightness_recovery(&mut self, cx: &mut Context<Self>) {
        if self.preview_mock
            || self.busy
            || self.switching
            || self.refresh_pending
            || self.refresh_in_flight
            || self.brightness_retry.is_some()
            || self.brightness_in_flight()
            || self.quit_requested
            || !self.active_displays().any(|d| d.brightness.is_none())
        {
            return;
        }
        let Some(&delay) = RECOVERY_DELAYS_MS.get(self.brightness_attempt) else {
            return;
        };
        let timer = cx.background_executor().timer(Duration::from_millis(delay));
        self.brightness_retry = Some(cx.spawn(async move |panel, cx| {
            timer.await;
            let Ok(Some(ids)) = panel.update(cx, |panel, _| {
                if panel.busy
                    || panel.switching
                    || panel.refresh_pending
                    || panel.refresh_in_flight
                    || panel.brightness_in_flight()
                {
                    panel.brightness_retry = None;
                    return None;
                }
                let ids: BTreeSet<_> = panel
                    .active_displays()
                    .filter(|d| d.brightness.is_none())
                    .map(|d| d.id.clone())
                    .collect();
                panel.refresh_in_flight = true;
                panel.brightness_attempt += 1;
                Some(ids)
            }) else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    #[cfg(test)]
                    {
                        let _: fn(&BTreeSet<String>) -> Result<Vec<Display>> =
                            crate::displays::recover_brightness;
                        assert!(ids.iter().all(|id| id.starts_with("preview-")));
                        super::performance::switch_io::scan().map(|s| s.displays)
                    }
                    #[cfg(not(test))]
                    crate::displays::recover_brightness(&ids)
                })
                .await;
            let _ = panel.update(cx, |panel, cx| {
                panel.brightness_retry = None;
                panel.refresh_in_flight = false;
                if let Err(error) = &result {
                    crate::logs::error_with(
                        "Brightness recovery scan failed",
                        crate::analytics::diagnostics::classify_anyhow(error)
                            .log_attributes("recovery"),
                    );
                }
                if !panel.refresh_pending
                    && let Ok(scanned) = result
                    && !merge_brightness(&mut panel.displays, scanned)
                {
                    panel.refresh_pending = true;
                    panel.refresh_pending_power_only = false;
                }
                panel.start_pending_work(cx);
                cx.notify();
            });
        }));
    }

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
            .map(|display| BrightnessTarget::Hardware(display.id.clone()))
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

    pub(super) fn brightness_level(&self, id: &BrightnessTarget) -> Option<u32> {
        self.brightness_updates
            .get(id)
            .map(|update| update.desired)
            .or_else(|| {
                let display = self
                    .active_displays()
                    .find(|display| display.id == id.monitor_id())?;
                match id {
                    BrightnessTarget::Hardware(_) => display.brightness,
                    BrightnessTarget::Sdr(_) => display.sdr_brightness,
                }
            })
    }

    pub(super) fn step_brightness(
        &mut self,
        id: &BrightnessTarget,
        delta: i32,
        cx: &mut Context<Self>,
    ) {
        if let Some(level) = self.brightness_level(id) {
            self.brightness(id, stepped_level(level, &[delta]), cx);
        }
    }

    pub(super) fn brightness(&mut self, id: &BrightnessTarget, level: u32, cx: &mut Context<Self>) {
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
        // Once per burst of input: drags, wheel ticks and repeated keys share a session.
        if self.brightness_updates.is_empty() {
            let control = match id {
                BrightnessTarget::Hardware(_) => "hardware",
                BrightnessTarget::Sdr(_) => "sdr",
            };
            crate::analytics::capture(
                "brightness_adjusted",
                [
                    ("control", control.into()),
                    ("display_count", self.active_displays().count().into()),
                ],
            );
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

    fn send_brightness(
        &mut self,
        id: &BrightnessTarget,
        request: BrightnessRequest,
        cx: &mut Context<Self>,
    ) {
        let Some(update) = self.brightness_updates.get_mut(id) else {
            debug_assert!(false, "brightness update missing");
            return;
        };
        let requested = update.desired;
        update.in_flight = true;
        let worker = match id {
            BrightnessTarget::Hardware(monitor) => {
                let control = self
                    .active_displays()
                    .find(|display| display.id == *monitor)
                    .and_then(|display| display.brightness_control.clone());
                let Some(control) = control else {
                    self.brightness_updates.remove(id);
                    return;
                };
                cx.background_executor().spawn(async move {
                    match request {
                        BrightnessRequest::Write => control.write(requested),
                        BrightnessRequest::Read => control.read(),
                    }
                })
            }
            BrightnessTarget::Sdr(monitor) => {
                let monitor = monitor.clone();
                let level = matches!(request, BrightnessRequest::Write).then_some(requested);
                cx.background_executor()
                    .spawn(async move { crate::displays::hdr::sdr_brightness(&monitor, level) })
            }
        };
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
        id: BrightnessTarget,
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
            && let Some(display) = self
                .displays
                .iter_mut()
                .find(|display| display.id == id.monitor_id())
        {
            match &id {
                BrightnessTarget::Hardware(_) => display.brightness = Some(actual),
                BrightnessTarget::Sdr(_) => display.sdr_brightness = Some(actual),
            }
        }

        if desired != requested && result.as_ref().ok().is_none_or(|actual| *actual != desired) {
            // Keep only the newest input while the monitor handles the current command.
            self.send_brightness(&id, BrightnessRequest::Write, cx);
        } else {
            match (request, result) {
                (BrightnessRequest::Write, Ok(_)) => self.schedule_brightness_readback(&id, cx),
                (_, Err(error)) => {
                    let stage = match (&id, request) {
                        (BrightnessTarget::Hardware(_), BrightnessRequest::Write) => {
                            "hardware_write"
                        }
                        (BrightnessTarget::Hardware(_), BrightnessRequest::Read) => "hardware_read",
                        (BrightnessTarget::Sdr(_), BrightnessRequest::Write) => "sdr_write",
                        (BrightnessTarget::Sdr(_), BrightnessRequest::Read) => "sdr_read",
                    };
                    crate::analytics::failure("brightness_failed", stage, &error);
                    self.brightness_updates.remove(&id);
                    if matches!(id, BrightnessTarget::Sdr(_)) {
                        self.report_error(error);
                    } else if let Some(display) =
                        self.displays.iter_mut().find(|d| d.id == id.monitor_id())
                    {
                        display.brightness = None;
                        display.brightness_control = None;
                        display.brightness_error = Some(format!("{error:#}"));
                        self.brightness_attempt = 0;
                    }
                }
                (BrightnessRequest::Read, Ok(_)) => {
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

    fn schedule_brightness_readback(&mut self, id: &BrightnessTarget, cx: &mut Context<Self>) {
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
pub(super) fn stepped_level(level: u32, steps: &[i32]) -> u32 {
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
