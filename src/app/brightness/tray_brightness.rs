//! Brightness flyout anchored to the notification area.
mod placement;
pub(in crate::app) use placement::PlacementKey;
#[cfg(test)]
use placement::{TrayEdge, anchored_bounds};
use placement::{height, placement, placement_key};
#[cfg(any(debug_assertions, test))]
mod fixtures;
#[cfg(test)]
mod tests;
use crate::app::Command;
use crate::app::components::{
    monitor_power::{monitor_off_button, monitor_off_icon, monitor_off_label},
    popover::{
        self, FLUENT_ENTRANCE_DURATION, PopoverBackdrop, PopoverChrome, PopoverTokens,
        fluent_decelerate, move_native_by, wait_for_frame,
    },
    scrollbar::Scrollbar,
};
use crate::app::theme::{ButtonStyle, ICON_BRIGHTNESS, ICON_SETTINGS, Theme, icon};
use crate::app::{BrightnessTarget, DisplayPanel};
use crate::displays::Display;
use async_channel::Sender;
#[cfg(debug_assertions)]
pub(in crate::app) use fixtures::draw_hidden_fixture;
#[cfg(debug_assertions)]
pub(crate) use fixtures::frame_benchmark;
#[cfg(feature = "visual-tests")]
pub(in crate::app) use fixtures::open_hidden_fixture;
use gpui::{
    AnyWindowHandle, App, Bounds, Context, DisplayId, Entity, FocusHandle, FontWeight,
    KeyDownEvent, Pixels, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle,
    WindowKind, WindowOptions, div, point, prelude::*, px, size,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use tray_icon::Rect;

const WIDTH: f32 = 360.;
const ROW_HEIGHT: f32 = 86.;
const ROW_GAP: f32 = 8.;
const BODY_PADDING: f32 = 10.;
const FOOTER_HEIGHT: f32 = 48.;
const MARGIN: f32 = 8.;
const TRAY_GAP: f32 = 4.;
const HIDDEN_TRAY_BRIGHTNESS_GRACE: Duration = Duration::from_secs(60);

const SDR_HEIGHT: f32 = 36.;
const CONFIRM_MIN_HEIGHT: f32 = 196.;

fn row_height(display: &Display) -> f32 {
    if display.settings.hdr_enabled == Some(true) && display.brightness.is_some() {
        ROW_HEIGHT + SDR_HEIGHT
    } else {
        ROW_HEIGHT
    }
}

impl DisplayPanel {
    fn tray_height(&self) -> Pixels {
        let extra: f32 = self
            .active_displays()
            .map(|display| row_height(display) - ROW_HEIGHT)
            .sum();
        height(self.active_displays().count().max(1)) + px(extra)
    }
}

pub(in crate::app) struct TrayBrightness {
    controls: Entity<DisplayPanel>,
    focus: FocusHandle,
    scrollbar: Scrollbar,
    chrome: PopoverChrome,
    send: Sender<Command>,
    mock: bool,
    mock_message: Option<String>,
    pending_power: Option<crate::app::power::PowerConfirmState>,
    visible: Rc<Cell<bool>>,
    live_placement: Option<(Rect, Bounds<Pixels>, PlacementKey, Pixels)>,
    entrance: (u64, (i32, i32)),
    eviction: Option<gpui::Task<()>>,
}

pub(in crate::app) async fn open(
    anchor: Rect,
    controls: Entity<DisplayPanel>,
    send: Sender<Command>,
    cached: Option<(WindowHandle<TrayBrightness>, PlacementKey)>,
    visible: Rc<Cell<bool>>,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<(WindowHandle<TrayBrightness>, PlacementKey)> {
    // Use the current in-memory snapshot. Opening the popover performs no
    // topology or device query on the UI thread.
    let (desired_height, display, bounds, key, offset, entering) = cx.update(|cx| {
        let desired_height = controls.read(cx).tray_height();
        let fallback = Bounds::centered(None, size(px(WIDTH), desired_height), cx);
        let (display, bounds, scale, edge) = placement(anchor, desired_height, cx)
            .map_or((None, fallback, 1.0, None), |(id, bounds, scale, edge)| {
                (Some(id), bounds, scale, Some(edge))
            });
        let key = placement_key(anchor, display, scale, bounds);
        let offset = edge.filter(|_| !cx.reduce_motion()).map_or((0, 0), |edge| {
            edge.entrance_offset((25. * scale).round() as i32)
        });
        let entering = Bounds::new(
            point(
                bounds.origin.x + px(offset.0 as f32 / scale),
                bounds.origin.y + px(offset.1 as f32 / scale),
            ),
            bounds.size,
        );
        (desired_height, display, bounds, key, offset, entering)
    });
    let (handle, key, created) = open_placed(
        bounds,
        display,
        controls,
        send,
        false,
        key,
        cached,
        visible,
        false,
        Some(entering),
        cx,
    )
    .await?;
    cx.update(|cx| -> anyhow::Result<()> {
        let (generation, offset) =
            handle.update(cx, |popover, window, cx| -> anyhow::Result<_> {
                popover.live_placement = Some((anchor, bounds, key.clone(), desired_height));
                popover.stop_entrance(window);
                if created || move_native_by(window, offset).is_ok() {
                    popover.entrance.1 = offset;
                }
                if !created {
                    window.set_window_title(tr!("tray_brightness"));
                    show_native(window)?;
                }
                popover.kept_visible();
                popover.focus.focus(window, cx);
                window.activate_window();
                Ok(popover.entrance)
            })??;
        if offset != (0, 0) {
            animate_entrance(handle, generation, offset, cx);
        }
        Ok(())
    })?;
    Ok((handle, key))
}

#[expect(
    clippy::too_many_arguments,
    reason = "native window creation keeps placement and activation options explicit"
)]
async fn open_at(
    bounds: Bounds<Pixels>,
    display_id: Option<DisplayId>,
    controls: Entity<DisplayPanel>,
    send: Sender<Command>,
    mock: bool,
    visible: Rc<Cell<bool>>,
    reveal: bool,
    show_without_activation: bool,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<WindowHandle<TrayBrightness>> {
    let handle = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                kind: if mock && reveal {
                    WindowKind::Normal
                } else {
                    WindowKind::PopUp
                },
                // A hidden cold HWND defers its initial SetWindowPlacement until
                // activation. That could overwrite a reflow that already ran.
                show: reveal || show_without_activation,
                focus: reveal,
                display_id,
                window_background: WindowBackgroundAppearance::Transparent,
                is_resizable: false,
                is_minimizable: false,
                is_movable: false,
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title(tr!("tray_brightness"));
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    if reveal {
                        focus.focus(window, cx);
                    }
                    cx.observe_in(
                        &controls,
                        window,
                        |popover: &mut TrayBrightness, controls, window, cx| {
                            let desired_height = popover.desired_height(controls.read(cx));
                            popover.resize_for_content(desired_height, window, cx);
                            cx.notify();
                        },
                    )
                    .detach();
                    cx.observe_window_appearance(window, |popover: &mut TrayBrightness, _, cx| {
                        popover.chrome.invalidate();
                        cx.notify();
                    })
                    .detach();
                    cx.observe_window_activation(
                        window,
                        |popover: &mut TrayBrightness, window, cx| {
                            if !popover.mock && !window.is_window_active() {
                                let _ = popover.hide_and_retire(window, cx);
                            }
                        },
                    )
                    .detach();
                    TrayBrightness {
                        controls,
                        focus,
                        scrollbar: Scrollbar::default(),
                        chrome: PopoverChrome::new(PopoverBackdrop::Acrylic),
                        send,
                        mock,
                        mock_message: None,
                        pending_power: None,
                        visible,
                        live_placement: None,
                        entrance: (0, (0, 0)),
                        eviction: None,
                    }
                })
            },
        )
        .await?;
    handle.update(cx, |_, window, _| -> anyhow::Result<()> {
        if mock
            && reveal
            && let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window)
            && let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw()
        {
            // Show only the isolated preview window.
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                    windows::Win32::Foundation::HWND(handle.hwnd.get() as _),
                    windows::Win32::UI::WindowsAndMessaging::SW_SHOW,
                );
            }
        }
        if reveal && !mock {
            show_native(window)?;
        }
        if reveal {
            window.activate_window();
        }
        Ok(())
    })??;
    Ok(handle)
}

#[cfg(debug_assertions)]
pub(in crate::app) async fn open_store_preview(
    controls: Entity<DisplayPanel>,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<WindowHandle<TrayBrightness>> {
    let (send, _) = async_channel::unbounded();
    let (display_id, bounds) = cx.update(|cx| {
        let desired_height = controls.read(cx).tray_height();
        if let Some(display) = cx.primary_display() {
            let work = display.visible_bounds();
            let margin = px(12.);
            let origin = point(
                (work.right() - px(WIDTH) - margin).max(work.left() + margin),
                (work.bottom() - desired_height - margin).max(work.top() + margin),
            );
            (
                Some(display.id()),
                Bounds::new(origin, size(px(WIDTH), desired_height)),
            )
        } else {
            (
                None,
                Bounds::centered(None, size(px(WIDTH), desired_height), cx),
            )
        }
    });
    open_at(
        bounds,
        display_id,
        controls,
        send,
        true,
        Rc::new(Cell::new(true)),
        true,
        false,
        cx,
    )
    .await
}

/// Standalone UI preview: no tray, display enumeration, or power commands.
#[cfg(debug_assertions)]
pub(crate) fn preview() {
    gpui_platform::application().run(|cx| {
        let controls = cx.new(|_| DisplayPanel::preview_panel());
        let (send, _) = async_channel::unbounded();
        let bounds = Bounds::centered(None, size(px(WIDTH), height(2)), cx);
        cx.spawn(async move |cx| {
            open_at(
                bounds,
                None,
                controls,
                send,
                true,
                Rc::new(Cell::new(true)),
                true,
                false,
                cx,
            )
            .await
            .expect("open preview");
        })
        .detach();
    });
}

#[expect(
    clippy::too_many_arguments,
    reason = "the native window cache and the fixture share the same placement inputs"
)]
async fn open_placed(
    bounds: Bounds<Pixels>,
    display: Option<DisplayId>,
    controls: Entity<DisplayPanel>,
    send: Sender<Command>,
    mock: bool,
    key: PlacementKey,
    cached: Option<(WindowHandle<TrayBrightness>, PlacementKey)>,
    visible: Rc<Cell<bool>>,
    reveal: bool,
    cold_entrance_bounds: Option<Bounds<Pixels>>,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<(WindowHandle<TrayBrightness>, PlacementKey, bool)> {
    let reused = cx.update(
        |cx| -> anyhow::Result<Option<WindowHandle<TrayBrightness>>> {
            if let Some((handle, old_key)) = cached {
                let same_placement = handle
                    .update(cx, |popover, _, _| {
                        popover
                            .live_placement
                            .as_ref()
                            .map_or(&old_key, |(_, _, key, _)| key)
                            == &key
                    })
                    .unwrap_or(false);
                if same_placement {
                    if reveal {
                        handle.update(cx, |_, window, _| -> anyhow::Result<()> {
                            show_native(window)?;
                            window.activate_window();
                            Ok(())
                        })??;
                    }
                    visible.set(reveal);
                    return Ok(Some(handle));
                }
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
            Ok(None)
        },
    )?;
    if let Some(handle) = reused {
        return Ok((handle, key, false));
    }
    let handle = open_at(
        cold_entrance_bounds.unwrap_or(bounds),
        display,
        controls,
        send,
        mock,
        visible.clone(),
        reveal,
        cold_entrance_bounds.is_some(),
        cx,
    )
    .await?;
    visible.set(reveal);
    Ok((handle, key, true))
}

impl TrayBrightness {
    fn desired_height(&self, panel: &DisplayPanel) -> Pixels {
        let base = panel.tray_height();
        if self.pending_power.is_some() {
            base.max(px(CONFIRM_MIN_HEIGHT))
        } else {
            base
        }
    }

    fn kept_visible(&mut self) {
        self.eviction.take();
        self.pending_power = None;
        self.visible.set(true);
    }

    fn request_power_off(
        &mut self,
        target: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mock {
            self.mock_message = Some(
                if target.is_some() {
                    tr!("preview_single")
                } else {
                    tr!("preview_all")
                }
                .into(),
            );
            cx.notify();
            return;
        }
        let all_displays = target.is_none();
        let (needs_confirm, snapshot) = {
            let panel = self.controls.read(cx);
            if !panel.power_ready() {
                return;
            }
            (
                panel.needs_power_confirm(all_displays),
                panel.snapshot_power_targets(target.as_deref()),
            )
        };
        let Some(snapshot) = snapshot else {
            return;
        };
        if !needs_confirm {
            self.controls
                .update(cx, |panel, cx| panel.power_off(target, cx));
            return;
        }
        let cancel_focus = cx.focus_handle().tab_stop(true);
        cancel_focus.focus(window, cx);
        self.pending_power = Some(crate::app::power::PowerConfirmState {
            target: snapshot,
            dont_ask_again: false,
            cancel_focus,
            return_focus: None,
        });
        let desired_height = self.desired_height(self.controls.read(cx));
        self.resize_for_content(desired_height, window, cx);
        cx.notify();
    }

    fn cancel_power_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_power.take().is_some() {
            let desired_height = self.desired_height(self.controls.read(cx));
            self.resize_for_content(desired_height, window, cx);
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn hide_and_retire(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.hide_with_grace(HIDDEN_TRAY_BRIGHTNESS_GRACE, window, cx)
    }

    fn hide_with_grace(
        &mut self,
        delay: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        // False is set first because ShowWindow can cause another blur callback.
        if !self.visible.replace(false) {
            return Ok(());
        }
        self.pending_power = None;
        self.controls
            .update(cx, |panel, _| panel.tray_brightness_hidden());
        let result = hide_native(window);
        self.stop_entrance(window);

        if !self.mock {
            let visible = self.visible.clone();
            let grace = cx.background_executor().timer(delay);
            self.eviction = Some(cx.spawn_in(window, async move |_, cx| {
                grace.await;
                let _ = cx.update(|window, _| {
                    if !visible.get() {
                        window.remove_window();
                    }
                });
            }));
        }
        result
    }

    fn stop_entrance(&mut self, window: &Window) {
        self.entrance.0 = self.entrance.0.wrapping_add(1);
        let (x, y) = self.entrance.1;
        if move_native_by(window, (-x, -y)).is_ok() {
            self.entrance.1 = (0, 0);
        }
    }

    fn resize_for_content(&mut self, desired_height: Pixels, window: &mut Window, cx: &App) {
        if !self.visible.get() {
            return;
        }
        let Some((anchor, previous, old_key, previous_desired_height)) =
            self.live_placement.as_ref()
        else {
            return;
        };
        if desired_height == *previous_desired_height {
            return;
        }
        let anchor = *anchor;
        let (display, bounds, scale) = placement(anchor, desired_height, cx).map_or_else(
            || {
                let size = size(previous.size.width, desired_height);
                let origin = point(
                    previous.origin.x,
                    previous.origin.y + (previous.size.height - size.height) / 2.,
                );
                (None, Bounds::new(origin, size), old_key.scale())
            },
            |(id, bounds, scale, _)| (Some(id), bounds, scale),
        );
        let key = placement_key(anchor, display, scale, bounds);
        if key != *old_key {
            let delta = |a: Pixels, b: Pixels| ((a - b).as_f32() * scale).round() as i32;
            if move_native_by(
                window,
                (
                    delta(bounds.origin.x, previous.origin.x),
                    delta(bounds.origin.y, previous.origin.y),
                ),
            )
            .is_err()
            {
                return;
            }
            // The Windows backend queues resize, so its WM_SIZE callback can
            // update GPUI's viewport after this observer releases the Window.
            window.resize(bounds.size);
        }
        self.live_placement = Some((anchor, bounds, key, desired_height));
    }
}

fn entrance_at(start: (i32, i32), progress: f32) -> (i32, i32) {
    fluent_decelerate(start, progress)
}

fn animate_entrance(
    handle: WindowHandle<TrayBrightness>,
    generation: u64,
    offset: (i32, i32),
    cx: &mut App,
) {
    let any_handle = AnyWindowHandle::from(handle);
    let started = Instant::now();
    cx.spawn(async move |cx| {
        loop {
            if !wait_for_frame(any_handle, cx).await {
                break;
            }
            let progress = started.elapsed().as_secs_f32() / FLUENT_ENTRANCE_DURATION.as_secs_f32();
            let next = entrance_at(offset, progress);
            let keep_going = handle.update(cx, |popover, window, _| {
                if !popover.visible.get() || popover.entrance.0 != generation {
                    return false;
                }
                let (x, y) = popover.entrance.1;
                if move_native_by(window, (next.0 - x, next.1 - y)).is_err() {
                    popover.stop_entrance(window);
                    return false;
                }
                popover.entrance.1 = next;
                progress < 1. && next != (0, 0)
            });
            if !keep_going.unwrap_or(false) {
                break;
            }
        }
    })
    .detach();
}

fn native_hwnd(window: &Window) -> anyhow::Result<windows::Win32::Foundation::HWND> {
    let handle = raw_window_handle::HasWindowHandle::window_handle(window)
        .map_err(|error| anyhow::anyhow!(tr!("popover_error", error = error)))?;
    let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw() else {
        anyhow::bail!(tr!("windows_required"));
    };
    Ok(windows::Win32::Foundation::HWND(handle.hwnd.get() as _))
}

fn hide_native(window: &Window) -> anyhow::Result<()> {
    // SAFETY: This is the live HWND owned by this GPUI Window.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
            native_hwnd(window)?,
            windows::Win32::UI::WindowsAndMessaging::SW_HIDE,
        );
    }
    Ok(())
}

fn show_native(window: &Window) -> anyhow::Result<()> {
    // SAFETY: This is the live HWND owned by this GPUI Window.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
            native_hwnd(window)?,
            windows::Win32::UI::WindowsAndMessaging::SW_SHOW,
        );
    }
    Ok(())
}

pub(in crate::app) fn hide(
    handle: WindowHandle<TrayBrightness>,
    cx: &mut App,
) -> anyhow::Result<()> {
    handle.update(cx, |popover, window, cx| {
        popover.hide_and_retire(window, cx)
    })??;
    Ok(())
}

impl Render for TrayBrightness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::for_window(window, self.controls.read(cx).theme_choice);
        let surface = self.chrome.sync(window, theme.light);
        let tokens = PopoverTokens::for_theme(theme.light);
        if let Some(confirm) = &self.pending_power {
            let ready = self.controls.read(cx).power_ready();
            let title = if let Some(name) = &confirm.target.display_name {
                tr!("power_confirm_single_title", name = name)
            } else if confirm.target.has_internal {
                tr!("power_confirm_external_title").into()
            } else {
                tr!("power_confirm_all_title").into()
            };
            let checked = if confirm.dont_ask_again {
                fluent_gpui::CheckState::Checked
            } else {
                fluent_gpui::CheckState::Unchecked
            };
            let target = confirm.target.clone();
            let cancel_focus = confirm.cancel_focus.clone();
            let owner_check = cx.entity().downgrade();
            let confirm_body = div()
                .flex()
                .flex_col()
                .flex_1()
                .justify_between()
                .p(px(BODY_PADDING))
                .gap_2()
                .child(
                    popover::card(tokens)
                        .flex_1()
                        .p_3()
                        .gap_2()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(
                            div()
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .text_color(theme.secondary)
                                .child(tr!("power_warning")),
                        )
                        .child(
                            fluent_gpui::CheckBox::new(
                                "tray-power-dont-ask",
                                tr!("dont_ask_again"),
                            )
                            .state(checked)
                            .light_theme(theme.light)
                            .with_accent(theme.accent)
                            .on_state_changed(move |state, _, cx| {
                                let _ = owner_check.update(cx, |popover, cx| {
                                    if let Some(confirm) = popover.pending_power.as_mut() {
                                        confirm.dont_ask_again =
                                            state == fluent_gpui::CheckState::Checked;
                                        cx.notify();
                                    }
                                });
                            }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            theme
                                .button(
                                    "tray-power-cancel",
                                    tr!("cancel"),
                                    true,
                                    cx.listener(|popover, _, window, cx| {
                                        popover.cancel_power_confirm(window, cx);
                                    }),
                                )
                                .focus(&cancel_focus),
                        )
                        .child(
                            theme
                                .styled_button(
                                    "tray-power-confirm",
                                    ButtonStyle::Accent,
                                    ready,
                                    cx.listener(move |popover, _, window, cx| {
                                        let dont_ask = popover
                                            .pending_power
                                            .take()
                                            .is_some_and(|c| c.dont_ask_again);
                                        let target = target.clone();
                                        let desired_height =
                                            popover.desired_height(popover.controls.read(cx));
                                        popover.resize_for_content(desired_height, window, cx);
                                        popover.controls.update(cx, |panel, cx| {
                                            panel.confirm_power_off(target, dont_ask, cx);
                                        });
                                        popover.focus.focus(window, cx);
                                        cx.notify();
                                    }),
                                )
                                .label(tr!("turn_off_action")),
                        ),
                );
            return popover::shell("brightness-popover", theme, surface)
                .track_focus(&self.focus)
                .on_key_down(cx.listener(|popover, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        popover.cancel_power_confirm(window, cx);
                    }
                }))
                .on_action(|_: &crate::app::NextControl, window, cx| window.focus_next(cx))
                .on_action(|_: &crate::app::PreviousControl, window, cx| window.focus_prev(cx))
                .child(confirm_body);
        }
        let send = self.send.clone();
        let mock = self.mock;
        let mock_view = cx.entity().downgrade();
        let mock_message = self.mock_message.clone();
        let panel_view = self.controls.downgrade();
        let (ready, total, power_eligible, has_internal) = {
            let panel = self.controls.read(cx);
            (
                panel.power_ready(),
                panel.active_displays().count(),
                panel
                    .active_displays()
                    .filter(|d| d.can_power_off())
                    .count(),
                panel.active_displays().any(|d| d.is_internal),
            )
        };
        let show_global_power = power_eligible > 0;
        let global_enabled = ready && show_global_power;
        let global_button_label = if has_internal {
            tr!("turn_off_external")
        } else {
            tr!("turn_off_all")
        };
        let global_label: String = if !ready {
            tr!("power_busy").into()
        } else if power_eligible == 0 {
            tr!("no_monitors").into()
        } else if has_internal {
            tr!("power_external_all").into()
        } else {
            tr!("power_all").into()
        };
        let global_tooltip = global_label.clone();
        let tray_for_global = cx.entity().downgrade();
        let help_send = send.clone();
        let rows = self.controls.update(cx, |panel, cx| {
            div()
                .id("active-displays")
                .flex()
                .flex_col()
                .p(px(BODY_PADDING))
                .gap(px(ROW_GAP))
                .children(panel.active_displays().map(|display| {
                    let view = mock_view.clone();
                    let panel_view = panel_view.clone();
                    let id = display.id.clone();
                    let enabled = ready;
                    let label = monitor_off_label(display, ready);
                    let row = popover::card(tokens)
                        .h(px(row_height(display)))
                        .px_3()
                        .py_2()
                        .justify_center()
                        .gap_1()
                        .child(
                            div()
                                .h(px(32.))
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(display.name.clone()),
                                )
                                .when_some(display.settings.hdr_enabled, |header, active| {
                                    let target = display.id.clone();
                                    let action = if active {
                                        tr!("hdr_off")
                                    } else {
                                        tr!("hdr_on")
                                    };
                                    let label =
                                        tr!("hdr_action", action = action, name = display.name);
                                    let style = if active {
                                        ButtonStyle::Accent
                                    } else {
                                        ButtonStyle::Standard
                                    };
                                    header.child(
                                        theme
                                            .styled_button(
                                                gpui::SharedString::from(format!("hdr-{target}")),
                                                style,
                                                panel.hdr_ready(),
                                                cx.listener(move |panel, _, _, cx| {
                                                    if !mock {
                                                        panel.toggle_hdr(
                                                            target.clone(),
                                                            !active,
                                                            cx,
                                                        );
                                                    }
                                                }),
                                            )
                                            .label(tr!("hdr"))
                                            .customize(move |el| {
                                                el.h(px(24.))
                                                    .px_2()
                                                    .py_0()
                                                    .text_size(px(11.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .aria_label(label)
                                                    .tooltip(move |_, cx| {
                                                        cx.new(|_| {
                                                            fluent_gpui::FluentTooltip::new(
                                                                action,
                                                                theme.light,
                                                            )
                                                        })
                                                        .into()
                                                    })
                                            }),
                                    )
                                })
                                .when(display.can_power_off(), |header| {
                                    header.child(monitor_off_button(
                                        gpui::SharedString::from(format!(
                                            "monitor-off-{}",
                                            display.id
                                        )),
                                        theme,
                                        enabled,
                                        label,
                                        move |_, window, cx| {
                                            let _ = view.update(cx, |popover, cx| {
                                                popover.request_power_off(
                                                    Some(id.clone()),
                                                    window,
                                                    cx,
                                                );
                                            });
                                        },
                                    ))
                                }),
                        );
                    let row = if let Some(level) = display.brightness {
                        row.child(
                            div()
                                .h(px(32.))
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .w(px(28.))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_color(theme.secondary)
                                        .child(icon(ICON_BRIGHTNESS, 16.)),
                                )
                                .child(panel.brightness_control(display, level, theme, cx)),
                        )
                    } else if display.settings.hdr_enabled != Some(true) {
                        let checking = panel.is_brightness_checking();
                        let hint = if checking {
                            if display.had_brightness {
                                tr!("reconnect_brightness")
                            } else {
                                tr!("checking_brightness")
                            }
                        } else {
                            tr!("brightness_unavailable")
                        };
                        let help_send = help_send.clone();
                        let help_id = display.id.clone();
                        let help_panel = panel_view.clone();
                        row.child(
                            div()
                                .h(px(32.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(theme.muted().truncate().child(hint))
                                .when(!checking, |el| {
                                    el.child(
                                        fluent_gpui::HyperlinkButton::new(
                                            gpui::SharedString::from(format!(
                                                "tray-help-{}",
                                                display.id
                                            )),
                                            tr!("learn_more"),
                                        )
                                        .compact(true)
                                        .role(gpui::Role::Button)
                                        .light_theme(theme.light)
                                        .with_accent(theme.accent)
                                        .enabled(!mock)
                                        .on_click(
                                            move |_, _, cx| {
                                                let _ = help_panel.update(cx, |panel, _| {
                                                    panel
                                                        .brightness_help_open
                                                        .insert(help_id.clone());
                                                });
                                                let _ = help_send.try_send(Command::OpenHome);
                                            },
                                        ),
                                    )
                                }),
                        )
                    } else {
                        row
                    };
                    if display.settings.hdr_enabled != Some(true) {
                        return row;
                    }
                    let Some(level) = display.sdr_brightness else {
                        return row.child(
                            div()
                                .h(px(32.))
                                .flex()
                                .items_center()
                                .child(theme.muted().child(tr!("sdr_unavailable"))),
                        );
                    };
                    row.child(
                        div()
                            .h(px(32.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(28.))
                                    .h(px(18.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.))
                                    .bg(tokens.badge_bg)
                                    .text_size(px(10.))
                                    .line_height(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.secondary)
                                    .child(tr!("sdr")),
                            )
                            .child(panel.level_control(
                                BrightnessTarget::Sdr(display.id.clone()),
                                tr!("sdr_on", name = display.name),
                                level,
                                theme,
                                cx,
                            )),
                    )
                }))
                .when_some(mock_message, |el, message| {
                    el.child(theme.muted().px_1().child(message))
                })
                .when_some(panel.tray_brightness_message(), |el, message| {
                    el.child(
                        popover::card(tokens)
                            .when(total == 0, |el| el.h(px(ROW_HEIGHT)).justify_center())
                            .px_3()
                            .py_2()
                            .child(theme.muted().child(message.to_owned())),
                    )
                })
        });

        popover::shell("brightness-popover", theme, surface)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|popover, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    let _ = popover.hide_and_retire(window, cx);
                }
            }))
            .on_action(|_: &crate::app::NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &crate::app::PreviousControl, window, cx| window.focus_prev(cx))
            .child(self.scrollbar.wrap(rows, theme))
            .child(
                popover::footer(FOOTER_HEIGHT, tokens)
                    .when(show_global_power, |el| el.justify_between())
                    .when(!show_global_power, |el| el.justify_end())
                    .px(px(BODY_PADDING))
                    .gap_2()
                    .when(show_global_power, |el| {
                        el.child(
                            theme
                                .styled_button(
                                    "turn-off-all",
                                    ButtonStyle::Subtle,
                                    global_enabled,
                                    move |_, window, cx| {
                                        let _ = tray_for_global.update(cx, |popover, cx| {
                                            popover.request_power_off(None, window, cx);
                                        });
                                    },
                                )
                                .icon(monitor_off_icon())
                                .label(global_button_label)
                                .customize(move |el| {
                                    el.px_2()
                                        .text_size(px(12.))
                                        .aria_label(global_label)
                                        .tooltip(move |_, cx| {
                                            cx.new(|_| {
                                                fluent_gpui::FluentTooltip::new(
                                                    global_tooltip.clone(),
                                                    theme.light,
                                                )
                                            })
                                            .into()
                                        })
                                }),
                        )
                    })
                    .child({
                        let open = theme
                            .styled_button("settings", ButtonStyle::Subtle, true, move |_, _, _| {
                                let _ = send.try_send(Command::OpenHome);
                            })
                            .customize(move |el| {
                                el.when(show_global_power, |el| el.w(px(32.)).px_0())
                                    .when(!show_global_power, |el| el.px_2().text_size(px(12.)))
                                    .aria_label(tr!("open_displayrig"))
                                    .tooltip(move |_, cx| {
                                        cx.new(|_| {
                                            fluent_gpui::FluentTooltip::new(
                                                tr!("open_displayrig"),
                                                theme.light,
                                            )
                                        })
                                        .into()
                                    })
                            })
                            .icon(icon(ICON_SETTINGS, 16.));
                        if show_global_power {
                            open
                        } else {
                            open.label(tr!("open_displayrig"))
                        }
                    }),
            )
    }
}
