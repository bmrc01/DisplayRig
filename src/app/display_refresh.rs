//! Coordinate background scans and publish snapshots to the shared panel.
use super::DisplayPanel;
#[cfg(test)]
use super::performance;
#[cfg(not(test))]
use crate::displays;
use crate::displays::Snapshot;
use crate::profiles::Profiles;
use anyhow::Result;
use gpui::Context;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;

impl DisplayPanel {
    pub(super) fn prepare_tray_scan(&mut self, cx: &mut Context<Self>) {
        self.tray_power_needed.store(true, Ordering::Relaxed);
        // The command prepares data before renderer startup and again at open.
        // An existing scan observes tray_power_needed, and completion retries
        // incomplete power probes. Never replace a pending topology refresh.
        if self.refresh_in_flight || self.refresh_pending {
            return;
        }
        if !self.snapshot_loaded {
            self.request_refresh(cx);
        } else if cfg!(test) && (!self.power_controls_fresh || self.power_refresh_needed) {
            self.request_power_refresh(cx);
        }
    }

    pub(super) fn request_refresh(&mut self, cx: &mut Context<Self>) {
        if self.switching {
            return;
        }
        // Drop cached availability while topology is revalidated. The controls
        // retain identity only and revalidate the target again before acting.
        self.power_controls_fresh = false;
        self.power_refresh_needed = false;
        self.refresh_pending_power_only = false;
        for display in &mut self.displays {
            display.power_control = None;
        }
        if self.refresh_in_flight {
            self.refresh_pending = true;
            self.refresh_pending_power_only = false;
            cx.notify();
            return;
        }
        if self.busy || self.brightness_in_flight() {
            self.refresh_pending = true;
            self.refresh_pending_power_only = false;
            cx.notify();
        } else {
            self.refresh_pending = false;
            self.refresh_with_busy(cx, true, false);
        }
    }

    pub(super) fn request_power_refresh(&mut self, cx: &mut Context<Self>) {
        if self.switching {
            return;
        }
        self.power_controls_fresh = false;
        self.power_refresh_needed = false;
        for display in &mut self.displays {
            display.power_control = None;
        }
        if self.refresh_in_flight || self.busy || self.brightness_in_flight() {
            self.refresh_pending = true;
            self.refresh_pending_power_only = true;
            cx.notify();
        } else {
            self.refresh_pending = false;
            self.refresh_pending_power_only = false;
            self.refresh_with_busy(cx, false, true);
        }
    }

    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_with_busy(cx, true, false);
    }

    pub(super) fn refresh_with_busy(
        &mut self,
        cx: &mut Context<Self>,
        show_busy: bool,
        power_only: bool,
    ) {
        if self.refresh_in_flight
            || (show_busy && !self.begin_work(tr!("reading_displays"), cx))
            || (!show_busy && self.busy)
        {
            return;
        }
        // A previous scan may have yielded its optional probes to a profile.
        self.power_probe_paused.store(false, Ordering::Relaxed);
        self.refresh_in_flight = true;
        self.refresh_published = false;
        let (send, receive) = async_channel::unbounded();
        let (complete_send, complete_receive) = async_channel::bounded(1);
        let tray_power_needed = Arc::clone(&self.tray_power_needed);
        let main_power_needed = Arc::clone(&self.main_power_needed);
        let power_probe_paused = Arc::clone(&self.power_probe_paused);
        let worker = std::thread::Builder::new()
            .name("displayrig-display-scan".into())
            .spawn(move || {
                let can_probe = || {
                    cfg!(test)
                        && (tray_power_needed.load(Ordering::Relaxed)
                            || main_power_needed.load(Ordering::Relaxed))
                        && !power_probe_paused.load(Ordering::Relaxed)
                };
                let publish = |snapshot| {
                    let _ = send.try_send(snapshot);
                };
                #[cfg(test)]
                let snapshot = performance::scan(can_probe, publish, power_only);
                #[cfg(not(test))]
                let snapshot = if power_only {
                    displays::scan_power_with_preview(can_probe, publish)
                } else {
                    displays::scan_with_preview(can_probe, publish)
                };
                let _ = complete_send.try_send((snapshot, Profiles::load()));
            });
        if let Err(error) = worker {
            self.refresh_in_flight = false;
            if show_busy {
                self.busy = false;
            }
            self.report_error(error.into());
            cx.notify();
            return;
        }
        cx.spawn(async move |panel, cx| {
            while let Ok(snapshot) = receive.recv().await {
                let _ = panel.update(cx, |panel, cx| {
                    if panel.refresh_published {
                        panel.update_power_availability(snapshot, cx);
                    } else if power_only {
                        panel.refresh_published = true;
                        panel.update_power_availability(snapshot, cx);
                    } else {
                        panel.refresh_published = true;
                        panel.update_displays(Ok(snapshot));
                        // Release brightness controls as soon as the light
                        // snapshot arrives. Power preflight may continue.
                        if show_busy {
                            panel.busy = false;
                        }
                    }
                    if panel.active_displays().next().is_some() {
                        // The main window already has its data; don't keep a
                        // status banner open for a tray-only probe.
                        if !power_only {
                            panel.status.clear();
                        }
                    } else {
                        panel.status = tr!("checking_power").into();
                    }
                    cx.notify();
                    panel.start_pending_work(cx);
                });
            }
            let result = match complete_receive.recv().await {
                Ok(result) => result,
                Err(_) => {
                    let _ = panel.update(cx, |panel, cx| {
                        panel.refresh_in_flight = false;
                        if show_busy {
                            panel.busy = false;
                        }
                        panel.report_error(anyhow::anyhow!(tr!("scan_stopped")));
                        cx.notify();
                        panel.start_pending_work(cx);
                    });
                    return;
                }
            };
            let _ = panel.update(cx, |panel, cx| {
                panel.refresh_in_flight = false;
                if show_busy && !panel.refresh_published {
                    panel.busy = false;
                }
                let power_complete = result
                    .0
                    .as_ref()
                    .is_ok_and(|snapshot| snapshot.power_complete);
                let retry_power = cfg!(test)
                    && result
                        .0
                        .as_ref()
                        .is_ok_and(|snapshot| !snapshot.power_complete)
                    && (panel.tray_power_needed.load(Ordering::Relaxed)
                        || panel.main_power_needed.load(Ordering::Relaxed));
                match result.0 {
                    Ok(snapshot) if panel.refresh_published => {
                        panel.update_power_availability(snapshot, cx)
                    }
                    Ok(snapshot) => panel.update_displays(Ok(snapshot)),
                    Err(error) if power_only => {
                        panel.power_controls_fresh = false;
                        panel.report_error(error);
                    }
                    Err(error) => panel.update_displays(Err(error)),
                }
                match result.1 {
                    Ok(profiles) => {
                        if !panel.initial_profiles_checked {
                            panel.initial_profiles_checked = true;
                            if !profiles.entries.is_empty() && !panel.app_settings.seen_profile_tip
                            {
                                panel.update_app_settings(|s| s.seen_profile_tip = true, cx);
                            }
                        }
                        panel.profiles = Some(profiles);
                        panel.sync_shortcuts();
                    }
                    Err(error) => {
                        panel.profiles = None;
                        panel.report_error(error);
                    }
                }
                if retry_power && !panel.refresh_pending {
                    panel.refresh_pending = true;
                    panel.refresh_pending_power_only = power_only || panel.snapshot_loaded;
                } else if power_complete && panel.refresh_pending_power_only {
                    panel.refresh_pending = false;
                    panel.refresh_pending_power_only = false;
                }
                cx.notify();
                panel.start_pending_work(cx);
            });
        })
        .detach();
    }

    pub(super) fn update_displays(&mut self, snapshot: Result<Snapshot>) {
        self.brightness_updates.clear();
        self.brightness_retry = None;
        self.brightness_attempt = 0;
        match snapshot {
            Ok(Snapshot {
                mut displays,
                active,
                power_complete,
            }) => {
                displays.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
                self.displays = displays;
                self.active = active;
                self.power_controls_fresh = power_complete;
                self.power_refresh_needed = self.displays.iter().any(|display| {
                    display.active && display.power_control.is_some() && !display.power_on
                });
                self.snapshot_loaded = true;
                if let Some(confirm) = &self.home_power_confirm
                    && confirm.target.ids.iter().all(|id| {
                        !self
                            .displays
                            .iter()
                            .any(|d| d.id == *id && d.active && d.can_power_off())
                    })
                {
                    self.home_power_confirm = None;
                }
                if let Some(sdr_id) = &self.sdr_help_display
                    && !self.displays.iter().any(|d| {
                        d.id == *sdr_id && d.active && d.settings.hdr_enabled == Some(true)
                    })
                {
                    self.sdr_help_display = None;
                }
            }
            Err(error) => {
                self.displays.clear();
                self.active = None;
                self.home_power_confirm = None;
                self.sdr_help_display = None;
                self.power_controls_fresh = false;
                self.power_refresh_needed = false;
                self.snapshot_loaded = false;
                self.report_error(error);
            }
        }
    }

    fn update_power_availability(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        let current: BTreeSet<_> = self
            .displays
            .iter()
            .map(|display| (display.id.as_str(), display.active))
            .collect();
        let scanned: BTreeSet<_> = snapshot
            .displays
            .iter()
            .map(|display| (display.id.as_str(), display.active))
            .collect();
        if current != scanned {
            self.request_refresh(cx);
            return;
        }
        for display in &mut self.displays {
            if let Some(fresh) = snapshot
                .displays
                .iter()
                .find(|fresh| fresh.id == display.id && fresh.active == display.active)
            {
                display.power_control = fresh.power_control.clone();
                display.power_on = fresh.power_on;
            }
        }
        self.power_controls_fresh = snapshot.power_complete;
        self.power_refresh_needed = self
            .displays
            .iter()
            .any(|display| display.active && display.power_control.is_some() && !display.power_on);
        self.snapshot_loaded = true;
    }
}
