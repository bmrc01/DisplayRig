//! Select, apply, confirm or roll back a display profile.
pub(super) mod profile_confirmation;
pub(super) mod profile_picker;

#[cfg(test)]
use super::performance::switch_io;
use crate::app::{ConfirmationStatus, DisplayPanel, brightness, native_window, show_hidden_window};
#[cfg(not(test))]
use crate::displays as switch_io;
use crate::displays;
use crate::profiles::Layout;
use crate::tray::show_error;
use anyhow::{Context as _, Result};
use gpui::{
    AnyWindowHandle, App, Bounds, Context, DisplayId, FocusHandle, Pixels, Size, Window,
    WindowBackgroundAppearance, WindowBounds, WindowId, WindowKind, WindowOptions,
};
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};

const CONFIRMATION: Duration = Duration::from_secs(15);

fn profile_popup_options(size: Size<Pixels>, cx: &App) -> WindowOptions {
    // SAFETY: These are queries for the foreground window and its nearest monitor.
    let monitor = unsafe { MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST) };
    let display_id = (!monitor.0.is_null()).then(|| DisplayId::new(monitor.0 as u64));
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            display_id, size, cx,
        ))),
        display_id,
        kind: WindowKind::PopUp,
        titlebar: None,
        window_background: WindowBackgroundAppearance::Transparent,
        is_resizable: false,
        is_minimizable: false,
        is_movable: false,
        ..Default::default()
    }
}

fn activate_profile_popup(window: &Window) -> Result<()> {
    let hwnd = native_window(window)?;
    show_hidden_window(hwnd)?;
    // GPUI activation synthesizes an Alt press and release on Windows. Preserve the
    // user's held modifiers, which control when the switcher applies a profile.
    // SAFETY: This is a live, top-level window on the UI thread.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    Ok(())
}

pub(super) struct PendingPreview {
    preview: displays::Preview,
    deadline: Instant,
    pub(super) focus: FocusHandle,
    pub(super) focus_on_render: bool,
    pub(super) confirmation_window_id: Option<WindowId>,
}

#[derive(Clone, Copy)]
pub(super) enum ApplyMode {
    Confirm(Option<WindowId>),
    Immediate { show_errors: bool },
}

impl ApplyMode {
    pub(super) fn run(self, layout: &Layout) -> Result<(Option<displays::Preview>, bool)> {
        let preview = switch_io::preview(layout)?;
        match (self, preview) {
            (Self::Immediate { .. }, Some(preview)) => {
                preview.commit()?;
                Ok((None, true))
            }
            (_, preview) => Ok((preview, false)),
        }
    }

    pub(super) fn confirmation_window_id(self) -> Option<WindowId> {
        match self {
            Self::Confirm(confirmation_window_id) => confirmation_window_id,
            Self::Immediate { .. } => None,
        }
    }
}

impl PendingPreview {
    #[cfg(feature = "visual-tests")]
    pub(super) fn for_fixture(
        preview: displays::Preview,
        confirmation_window_id: WindowId,
        cx: &mut Context<DisplayPanel>,
    ) -> Self {
        Self {
            preview,
            deadline: Instant::now() + CONFIRMATION,
            focus: cx.focus_handle(),
            focus_on_render: false,
            confirmation_window_id: Some(confirmation_window_id),
        }
    }

    pub(super) fn layout(&self) -> &Layout {
        &self.preview.layout
    }

    pub(super) fn seconds_remaining(&self) -> u32 {
        self.deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f32()
            .ceil() as u32
    }
}

impl DisplayPanel {
    pub(super) fn apply(&mut self, name: String, layout: Layout, cx: &mut Context<Self>) {
        cx.spawn(async move |owner, cx| {
            let Some(panel) = owner.upgrade() else { return };
            let blocked = cx.update(|cx| {
                let state = panel.read(cx);
                state.switching
                    || state.confirmation_in_progress()
                    || state.close_requested
                    || state.quit_requested
            });
            if blocked {
                return;
            }
            match profile_confirmation::open(name, panel.clone(), cx).await {
                Ok(confirmation) => {
                    let id = AnyWindowHandle::from(confirmation).window_id();
                    panel.update(cx, |panel, cx| {
                        panel.apply_profile(layout, ApplyMode::Confirm(Some(id)), cx)
                    });
                }
                Err(error) => {
                    panel.update(cx, |panel, cx| {
                        panel.report_error(error);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn apply_profile(
        &mut self,
        layout: Layout,
        mode: ApplyMode,
        cx: &mut Context<Self>,
    ) {
        let confirmation_window_id = mode.confirmation_window_id();
        if self.switching
            || (self.confirmation_in_progress() && self.confirmation_id() != confirmation_window_id)
            || confirmation_window_id.is_some_and(|id| self.confirmation_id() != Some(id))
        {
            return;
        }
        if self.busy || self.refresh_in_flight || self.brightness_in_flight() {
            // Stop between DDC calls. The switch still waits for the worker
            // to return, and a visible tray retries with the new topology.
            if self.refresh_in_flight {
                self.power_probe_paused.store(true, Ordering::Relaxed);
            }
            self.queued_profile = Some((layout, mode));
            return;
        }
        self.switching = true;
        let display_count = layout.len();
        self.work(
            tr!("applying"),
            move || Ok(mode.run(&layout)),
            move |panel, result, cx| match result {
                Ok((Some(preview), _)) => {
                    panel.start_confirmation(preview, confirmation_window_id, cx)
                }
                Ok((None, true)) => {
                    crate::analytics::capture(
                        "profile_applied",
                        [
                            ("apply_mode", "immediate".into()),
                            ("display_count", display_count.into()),
                        ],
                    );
                    panel.refresh_completed_profile(tr!("applied"), false, cx)
                }
                Ok((None, false)) => {
                    panel.finish_profile_noop(confirmation_window_id);
                }
                Err(error) => {
                    let info = crate::analytics::diagnostics::classify_anyhow(&error);
                    let mut event_props = info.event_properties("apply");
                    event_props.push(("display_count", display_count.into()));
                    crate::analytics::capture_vec("profile_apply_failed", event_props);
                    let mut log_attrs = info.log_attributes("apply");
                    log_attrs.push(("display_count", display_count.into()));
                    crate::logs::error_with("Display profile apply failed", log_attrs);
                    panel.report_error(error);
                    panel.finish_confirmation_window(
                        confirmation_window_id,
                        Some(panel.status.clone()),
                    );
                    if matches!(mode, ApplyMode::Immediate { show_errors: true })
                        && !panel.quit_requested
                    {
                        let message = panel.status.clone();
                        cx.spawn(async move |_, _| show_error(&message)).detach();
                    }
                    panel.refresh_after_switch(cx);
                }
            },
            cx,
        );
    }

    pub(super) fn start_confirmation(
        &mut self,
        preview: displays::Preview,
        confirmation_window_id: Option<WindowId>,
        cx: &mut Context<Self>,
    ) {
        let confirmation_position = preview.confirmation_position;
        self.active = Some(preview.layout.clone());
        self.pending = Some(PendingPreview {
            preview,
            deadline: Instant::now() + CONFIRMATION,
            focus: cx.focus_handle(),
            focus_on_render: true,
            confirmation_window_id,
        });
        if self.close_requested
            || self.quit_requested
            || confirmation_window_id.is_some_and(|id| self.confirmation_id() != Some(id))
        {
            self.finish_preview(false, cx);
            return;
        }
        if let Some(id) = confirmation_window_id {
            cx.spawn(async move |panel, cx| {
                let hwnd = cx.update(|cx| {
                    let owner = panel.upgrade().context(tr!("panel_closed"))?;
                    if !owner
                        .read(cx)
                        .pending
                        .as_ref()
                        .is_some_and(|item| item.confirmation_window_id == Some(id))
                    {
                        return Ok(None);
                    }
                    let handle = cx
                        .windows()
                        .into_iter()
                        .find(|window| window.window_id() == id)
                        .context(tr!("confirmation_closed"))?;
                    Ok(Some(
                        handle.update(cx, |_, window, _| native_window(window))??,
                    ))
                });
                // SetWindowPos can synchronously deliver WM_MOVE/DPI notifications.
                // Do not hold a GPUI App borrow while Windows dispatches them.
                let result = hwnd.and_then(|hwnd| {
                    if let Some(hwnd) = hwnd {
                        profile_confirmation::show_on_display(hwnd, confirmation_position)?;
                    }
                    Ok(())
                });
                if let Err(error) = result {
                    let _ = panel.update(cx, |panel, cx| {
                        panel.report_error(error);
                        panel.finish_preview(false, cx);
                    });
                }
            })
            .detach();
        }

        cx.spawn(async move |panel, cx| {
            loop {
                let Ok(Some((remaining, deadline))) = panel.update(cx, |panel, _| {
                    panel.pending.as_ref().map(|pending| {
                        (
                            pending.deadline.saturating_duration_since(Instant::now()),
                            pending.deadline,
                        )
                    })
                }) else {
                    return;
                };
                cx.background_executor()
                    .timer(remaining.min(Duration::from_secs(1)))
                    .await;
                let Ok(active) = panel.update(cx, |panel, cx| {
                    if !panel
                        .pending
                        .as_ref()
                        .is_some_and(|pending| pending.deadline == deadline)
                    {
                        return false;
                    }
                    if Instant::now() >= deadline {
                        panel.finish_preview(false, cx);
                        return false;
                    }
                    cx.notify();
                    true
                }) else {
                    return;
                };
                if !active {
                    return;
                }
            }
        })
        .detach();
    }

    pub(super) fn finish_profile_noop(&mut self, confirmation_window_id: Option<WindowId>) {
        self.switching = false;
        self.finish_confirmation_window(confirmation_window_id, None);
    }

    pub(super) fn finish_preview(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some(PendingPreview {
            preview,
            deadline,
            confirmation_window_id,
            ..
        }) = self.pending.take()
        else {
            return;
        };
        let keep = keep && Instant::now() < deadline;
        let timed_out = Instant::now() >= deadline;
        let display_count = preview.layout.len();
        let progress = if keep {
            tr!("keeping")
        } else {
            tr!("restoring_previous")
        };
        if let Some((id, status)) = &mut self.confirmation_status
            && Some(*id) == confirmation_window_id
        {
            *status = if keep {
                ConfirmationStatus::Working(progress)
            } else {
                ConfirmationStatus::Restoring
            };
        }
        self.work(
            progress,
            move || {
                let result = if keep {
                    preview.commit()
                } else {
                    preview
                        .restore()
                        .map_err(|error| error.context(tr!("restore_failed")))
                };
                // Keep the old refresh and error ordering on failure.
                Ok(result.map_err(|error| (error, switch_io::scan())))
            },
            move |panel, result, cx| match result {
                Err((error, snapshot)) => {
                    let stage = if keep { "keep" } else { "revert" };
                    let info = crate::analytics::diagnostics::classify_anyhow(&error);
                    let mut event_props = info.event_properties(stage);
                    event_props.push(("display_count", display_count.into()));
                    crate::analytics::capture_vec("profile_apply_failed", event_props);
                    let mut log_attrs = info.log_attributes(stage);
                    log_attrs.push(("display_count", display_count.into()));
                    crate::logs::error_with("Display profile apply failed", log_attrs);
                    panel.switching = false;
                    panel.update_displays(snapshot);
                    panel.report_error(error);
                    panel.finish_confirmation_window(
                        confirmation_window_id,
                        Some(panel.status.clone()),
                    );
                }
                Ok(()) => {
                    if keep {
                        crate::analytics::capture(
                            "profile_applied",
                            [
                                ("apply_mode", "confirmed".into()),
                                ("display_count", display_count.into()),
                            ],
                        );
                    } else {
                        crate::analytics::capture(
                            "profile_reverted",
                            [
                                ("timed_out", timed_out.into()),
                                ("display_count", display_count.into()),
                            ],
                        );
                    }
                    panel.finish_confirmation_window(confirmation_window_id, None);
                    let message = if keep { tr!("kept") } else { tr!("restored") };
                    panel.refresh_completed_profile(message, !keep, cx);
                }
            },
            cx,
        );
    }

    fn refresh_completed_profile(
        &mut self,
        message: &'static str,
        rollback: bool,
        cx: &mut Context<Self>,
    ) {
        // The topology change is already committed or restored. Publish that
        // success now, but keep display writes serialized until fresh controls arrive.
        let expected = self.expected_brightness();
        self.work(
            message,
            move || {
                Ok(if rollback {
                    brightness::scan_after_rollback(
                        &expected,
                        &brightness::ROLLBACK_BRIGHTNESS_DELAYS_MS,
                        switch_io::scan,
                    )
                } else {
                    switch_io::scan()
                })
            },
            move |panel, snapshot, _| {
                panel.switching = false;
                panel.update_displays(snapshot);
                if !panel.error {
                    panel.status = message.into();
                }
            },
            cx,
        );
    }

    fn confirmation_id(&self) -> Option<WindowId> {
        self.confirmation_status.as_ref().map(|(id, _)| *id)
    }

    pub(super) fn confirmation_in_progress(&self) -> bool {
        matches!(
            self.confirmation_status,
            Some((
                _,
                ConfirmationStatus::Working(_) | ConfirmationStatus::Restoring
            ))
        )
    }

    fn finish_confirmation_window(
        &mut self,
        confirmation_window_id: Option<WindowId>,
        error: Option<String>,
    ) {
        if let Some(id) = confirmation_window_id
            && self.confirmation_id() == Some(id)
        {
            self.confirmation_status = error.map(|error| (id, ConfirmationStatus::Failed(error)));
        }
    }

    pub(super) fn cancel_confirmation(&mut self, id: WindowId, cx: &mut Context<Self>) {
        if self.confirmation_id() != Some(id) {
            return;
        }
        self.confirmation_status = None;
        if self
            .queued_profile
            .as_ref()
            .is_some_and(|(_, mode)| mode.confirmation_window_id() == Some(id))
        {
            self.queued_profile = None;
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.confirmation_window_id == Some(id))
        {
            self.finish_preview(false, cx);
        }
        cx.notify();
    }

    pub(super) fn main_preview(&self) -> Option<&PendingPreview> {
        self.pending
            .as_ref()
            .filter(|pending| pending.confirmation_window_id.is_none())
    }

    fn expected_brightness(&self) -> BTreeSet<String> {
        self.displays
            .iter()
            .filter(|display| display.active && display.brightness.is_some())
            .map(|display| display.id.clone())
            .collect()
    }

    fn refresh_after_switch(&mut self, cx: &mut Context<Self>) {
        let message = std::mem::take(&mut self.status);
        let expected = self.expected_brightness();
        self.work(
            tr!("scanning"),
            move || {
                Ok(brightness::scan_after_rollback(
                    &expected,
                    &brightness::ROLLBACK_BRIGHTNESS_DELAYS_MS,
                    switch_io::scan,
                ))
            },
            move |panel, snapshot, _| {
                panel.switching = false;
                panel.update_displays(snapshot);
                if panel.error {
                    panel.status = format!("{message} {}", panel.status);
                } else {
                    panel.error = true;
                    panel.status = message;
                }
            },
            cx,
        );
    }
}
