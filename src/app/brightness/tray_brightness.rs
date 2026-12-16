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
    monitor_power::{POWER_WARNING, monitor_off_button, monitor_off_icon, monitor_off_label},
    scrollbar::Scrollbar,
};
use crate::app::theme::{BODY_FONT, ButtonStyle, Theme, WINDOW_BACKDROP, icon};
use crate::app::{BrightnessTarget, DisplayPanel};
use crate::displays::Display;
use async_channel::Sender;
#[cfg(debug_assertions)]
pub(in crate::app) use fixtures::draw_hidden_fixture;
#[cfg(debug_assertions)]
pub(crate) use fixtures::frame_benchmark;
use gpui::{
    App, Bounds, Context, DisplayId, Entity, FocusHandle, KeyDownEvent, Pixels, Window,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, div, point, prelude::*, px, size,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use tray_icon::Rect;
use windows::Win32::Foundation::RECT;

const WIDTH: f32 = 356.;
const ROW_HEIGHT: f32 = 62.;
const ROW_GAP: f32 = 4.;
const BODY_PADDING: f32 = 8.;
const FOOTER_HEIGHT: f32 = 48.;
const MARGIN: f32 = 8.;
const TRAY_GAP: f32 = 4.;
const HIDDEN_TRAY_BRIGHTNESS_GRACE: Duration = Duration::from_secs(10);

const SDR_HEIGHT: f32 = 34.;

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
    send: Sender<Command>,
    mock: bool,
    mock_message: Option<String>,
    visible: Rc<Cell<bool>>,
    live_placement: Option<(Rect, Bounds<Pixels>, PlacementKey, Pixels)>,
    entrance: (u64, (i32, i32)),
    eviction: Option<gpui::Task<()>>,
}

pub(in crate::app) fn open(
    anchor: Rect,
    controls: Entity<DisplayPanel>,
    send: Sender<Command>,
    cached: Option<(WindowHandle<TrayBrightness>, PlacementKey)>,
    visible: Rc<Cell<bool>>,
    cx: &mut App,
) -> anyhow::Result<(WindowHandle<TrayBrightness>, PlacementKey)> {
    // Use the current in-memory snapshot. Opening the popover performs no
    // topology or device query on the UI thread.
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
    )?;
    let (generation, offset) =
        handle.update(cx, |popover, window, cx| -> anyhow::Result<_> {
            popover.live_placement = Some((anchor, bounds, key.clone(), desired_height));
            popover.stop_entrance(window);
            if created || move_native_by(window, offset).is_ok() {
                popover.entrance.1 = offset;
            }
            if !created {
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
    Ok((handle, key))
}

#[expect(
    clippy::too_many_arguments,
    reason = "native window creation keeps placement and activation options explicit"
)]
fn open_at(
    bounds: Bounds<Pixels>,
    display_id: Option<DisplayId>,
    controls: Entity<DisplayPanel>,
    send: Sender<Command>,
    mock: bool,
    visible: Rc<Cell<bool>>,
    reveal: bool,
    show_without_activation: bool,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<TrayBrightness>> {
    let handle = cx.open_window(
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
            window_background: WINDOW_BACKDROP,
            is_resizable: false,
            is_minimizable: false,
            is_movable: false,
            ..Default::default()
        },
        |window, cx| {
            window.set_window_title("DisplayRig brightness");
            cx.new(|cx| {
                let focus = cx.focus_handle();
                if reveal {
                    focus.focus(window, cx);
                }
                cx.observe_in(
                    &controls,
                    window,
                    |popover: &mut TrayBrightness, controls, window, cx| {
                        let desired_height = controls.read(cx).tray_height();
                        popover.resize_for_content(desired_height, window, cx);
                        cx.notify();
                    },
                )
                .detach();
                cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                    .detach();
                cx.observe_window_activation(window, |popover: &mut TrayBrightness, window, cx| {
                    if !popover.mock && !window.is_window_active() {
                        let _ = popover.hide_and_retire(window, cx);
                    }
                })
                .detach();
                TrayBrightness {
                    controls,
                    focus,
                    scrollbar: Scrollbar::default(),
                    send,
                    mock,
                    mock_message: None,
                    visible,
                    live_placement: None,
                    entrance: (0, (0, 0)),
                    eviction: None,
                }
            })
        },
    )?;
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

/// Standalone UI preview: no tray, display enumeration, or power commands.
#[cfg(debug_assertions)]
pub(crate) fn preview() {
    gpui_platform::application().run(|cx| {
        let controls = cx.new(|_| DisplayPanel::preview_panel());
        let (send, _) = async_channel::unbounded();
        let bounds = Bounds::centered(None, size(px(WIDTH), height(2)), cx);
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
        .expect("open preview");
    });
}

#[expect(
    clippy::too_many_arguments,
    reason = "the native window cache and the fixture share the same placement inputs"
)]
fn open_placed(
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
    cx: &mut App,
) -> anyhow::Result<(WindowHandle<TrayBrightness>, PlacementKey, bool)> {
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
            return Ok((handle, key, false));
        }
        let _ = handle.update(cx, |_, window, _| window.remove_window());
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
    )?;
    visible.set(reveal);
    Ok((handle, key, true))
}

impl TrayBrightness {
    fn kept_visible(&mut self) {
        self.eviction.take();
        self.visible.set(true);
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

// Fluent direct entrance, shortest timing from the Windows motion guidance.
const ENTRANCE_DURATION: Duration = Duration::from_millis(167);

fn entrance_at(start: (i32, i32), progress: f32) -> (i32, i32) {
    // cubic-bezier(0, 0, 0, 1): x = t^3, y = 3t^2 - 2t^3.
    let t = progress.clamp(0., 1.).cbrt();
    let remaining = (1. - t).powi(2) * (1. + 2. * t);
    (
        (start.0 as f32 * remaining).round() as i32,
        (start.1 as f32 * remaining).round() as i32,
    )
}

fn animate_entrance(
    handle: WindowHandle<TrayBrightness>,
    generation: u64,
    offset: (i32, i32),
    cx: &mut App,
) {
    let started = Instant::now();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(8))
                .await;
            let progress = started.elapsed().as_secs_f32() / ENTRANCE_DURATION.as_secs_f32();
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
                next != (0, 0)
            });
            if !keep_going.unwrap_or(false) {
                break;
            }
        }
    })
    .detach();
}

fn move_native_by(window: &Window, delta: (i32, i32)) -> anyhow::Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    };
    if delta == (0, 0) {
        return Ok(());
    }
    let hwnd = native_hwnd(window)?;
    let mut rect = RECT::default();
    // SAFETY: This HWND belongs to the live GPUI window; move without activation or resize.
    unsafe {
        GetWindowRect(hwnd, &mut rect)?;
        SetWindowPos(
            hwnd,
            None,
            rect.left + delta.0,
            rect.top + delta.1,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
        )?;
    }
    Ok(())
}

fn native_hwnd(window: &Window) -> anyhow::Result<windows::Win32::Foundation::HWND> {
    let handle = raw_window_handle::HasWindowHandle::window_handle(window)
        .map_err(|error| anyhow::anyhow!("Could not get the popover window handle: {error}"))?;
    let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw() else {
        anyhow::bail!("DisplayRig requires a Windows window.");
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
        let send = self.send.clone();
        let mock = self.mock;
        let mock_view = cx.entity().downgrade();
        let mock_message = self.mock_message.clone();
        let panel_view = self.controls.downgrade();
        let ready = self.controls.read(cx).power_ready();
        let total = self.controls.read(cx).active_displays().count();
        let global_enabled = ready && total > 0;
        let global_label = if !ready {
            "Turn off monitors is temporarily unavailable".into()
        } else if total == 0 {
            "No active monitors".into()
        } else {
            format!("Turn off all monitors. {POWER_WARNING}")
        };
        let global_tooltip = global_label.clone();
        let global_panel = self.controls.downgrade();
        let rows = self.controls.update(cx, |panel, cx| {
            div()
                .id("active-displays")
                .flex()
                .flex_col()
                .py(px(BODY_PADDING))
                .px_4()
                .gap(px(ROW_GAP))
                .children(panel.active_displays().map(|display| {
                    let view = mock_view.clone();
                    let panel_view = panel_view.clone();
                    let id = display.id.clone();
                    let enabled = ready;
                    let label = monitor_off_label(display, ready);
                    let row = div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .h(px(row_height(display)))
                        .justify_center()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child(display.name.clone()),
                                )
                                .when_some(display.settings.hdr_enabled, |header, active| {
                                    let target = display.id.clone();
                                    let action = if active {
                                        "Turn HDR off"
                                    } else {
                                        "Turn HDR on"
                                    };
                                    let label = format!("{action} for {}", display.name);
                                    let style = if active {
                                        ButtonStyle::Accent
                                    } else {
                                        ButtonStyle::Subtle
                                    };
                                    header.child(
                                        theme
                                            .styled_button(
                                                gpui::SharedString::from(format!("hdr-{target}")),
                                                style,
                                                panel.hdr_ready() && !mock,
                                                cx.listener(move |panel, _, _, cx| {
                                                    panel.toggle_hdr(target.clone(), !active, cx);
                                                }),
                                            )
                                            .label("HDR")
                                            .customize(move |el| {
                                                el.h(px(24.))
                                                    .px_2()
                                                    .py_0()
                                                    .text_size(px(12.))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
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
                                .child(div().flex_1())
                                .child(monitor_off_button(
                                    gpui::SharedString::from(format!("monitor-off-{}", display.id)),
                                    theme,
                                    enabled,
                                    label,
                                    move |_, _, cx| {
                                        if mock {
                                            let _ = view.update(cx, |popover, cx| {
                                                popover.mock_message =
                                                    Some("Preview: individual action only".into());
                                                cx.notify();
                                            });
                                        } else {
                                            let _ = panel_view.update(cx, |panel, cx| {
                                                panel.power_off(Some(id.clone()), cx)
                                            });
                                        }
                                    },
                                )),
                        );
                    let row = if let Some(level) = display.brightness {
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(icon("\u{e706}", 16.))
                                .child(panel.brightness_control(display, level, theme, cx)),
                        )
                    } else if display.settings.hdr_enabled != Some(true) {
                        row.child(theme.muted().child(panel.brightness_hint(display, true)))
                    } else {
                        row
                    };
                    if display.settings.hdr_enabled != Some(true) {
                        return row;
                    }
                    let Some(level) = display.sdr_brightness else {
                        return row
                            .child(theme.muted().child("SDR content brightness unavailable"));
                    };
                    row.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(theme.muted().child("SDR"))
                            .child(panel.level_control(
                                BrightnessTarget::Sdr(display.id.clone()),
                                format!("{} SDR content brightness", display.name),
                                level,
                                theme,
                                cx,
                            )),
                    )
                }))
                .when_some(mock_message, |el, message| {
                    el.child(theme.muted().child(message))
                })
                .when_some(panel.tray_brightness_message(), |el, message| {
                    el.child(theme.muted().child(message.to_owned()))
                })
        });

        div()
            .id("brightness-popover")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(8.))
            .border_1()
            .border_color(theme.stroke)
            .bg(theme.backdrop)
            .font_family(BODY_FONT)
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(theme.text)
            .on_key_down(cx.listener(|popover, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    let _ = popover.hide_and_retire(window, cx);
                }
            }))
            .on_action(|_: &crate::app::NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &crate::app::PreviousControl, window, cx| window.focus_prev(cx))
            .child(self.scrollbar.wrap(rows, theme))
            .child(
                div()
                    .h(px(FOOTER_HEIGHT))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .border_t_1()
                    .border_color(theme.stroke)
                    .bg(theme.surface)
                    .child(
                        theme
                            .styled_button(
                                "turn-off-all",
                                ButtonStyle::Subtle,
                                global_enabled,
                                move |_, _, cx| {
                                    if mock {
                                        let _ = mock_view.update(cx, |popover, cx| {
                                            popover.mock_message =
                                                Some("Preview: global action only".into());
                                            cx.notify();
                                        });
                                    } else {
                                        let _ = global_panel
                                            .update(cx, |panel, cx| panel.power_off(None, cx));
                                    }
                                },
                            )
                            .customize(move |el| {
                                el.w(px(32.)).px_0().aria_label(global_label).tooltip(
                                    move |_, cx| {
                                        cx.new(|_| {
                                            fluent_gpui::FluentTooltip::new(
                                                global_tooltip.clone(),
                                                theme.light,
                                            )
                                        })
                                        .into()
                                    },
                                )
                            })
                            .icon(monitor_off_icon()),
                    )
                    .child(
                        theme
                            .styled_button("settings", ButtonStyle::Subtle, true, move |_, _, _| {
                                let _ = send.try_send(Command::OpenHome);
                            })
                            .customize(move |el| {
                                el.w(px(32.)).px_0().aria_label("Display settings").tooltip(
                                    move |_, cx| {
                                        cx.new(|_| {
                                            fluent_gpui::FluentTooltip::new(
                                                "Display settings",
                                                theme.light,
                                            )
                                        })
                                        .into()
                                    },
                                )
                            })
                            .icon(icon("\u{e713}", 16.)),
                    ),
            )
    }
}
