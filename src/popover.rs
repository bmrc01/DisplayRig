use async_channel::Sender;
use gpui::{
    App, Bounds, Context, DisplayId, Entity, FocusHandle, FontWeight, KeyDownEvent, Pixels, Window,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, div, point, prelude::*, px, size,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use tray_icon::Rect;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
};

use crate::app::Panel;
use crate::app::scrollbar::Scrollbar;
use crate::app::theme::{BODY_FONT, ButtonStyle, Theme, WINDOW_BACKDROP, icon};
use crate::tray::Command;

const WIDTH: f32 = 356.;
const ROW_HEIGHT: f32 = 62.;
const ROW_GAP: f32 = 4.;
const BODY_PADDING: f32 = 8.;
const HEADER_HEIGHT: f32 = 46.;
const FOOTER_HEIGHT: f32 = 48.;
const MARGIN: f32 = 8.;
const TRAY_GAP: f32 = 4.;
const HIDDEN_POPOVER_GRACE: Duration = Duration::from_secs(10);

pub(crate) struct Popover {
    controls: Entity<Panel>,
    focus: FocusHandle,
    scrollbar: Scrollbar,
    send: Sender<Command>,
    mock: bool,
    mock_message: Option<String>,
    visible: Rc<Cell<bool>>,
    live_placement: Option<(Rect, Bounds<Pixels>, PlacementKey, usize)>,
    entrance: (u64, (i32, i32)),
    eviction: Option<gpui::Task<()>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlacementKey {
    anchor: (i32, i32, i32, i32),
    display: Option<u64>,
    scale_bits: u32,
    bounds_bits: [u32; 4],
}

fn placement_key(
    anchor: Rect,
    display: Option<DisplayId>,
    scale: f32,
    bounds: Bounds<Pixels>,
) -> PlacementKey {
    PlacementKey {
        anchor: (
            anchor.position.x as i32,
            anchor.position.y as i32,
            anchor.size.width as i32,
            anchor.size.height as i32,
        ),
        display: display.map(u64::from),
        scale_bits: scale.to_bits(),
        bounds_bits: [
            bounds.origin.x.as_f32().to_bits(),
            bounds.origin.y.as_f32().to_bits(),
            bounds.size.width.as_f32().to_bits(),
            bounds.size.height.as_f32().to_bits(),
        ],
    }
}

pub(crate) fn open(
    anchor: Rect,
    controls: Entity<Panel>,
    send: Sender<Command>,
    cached: Option<(WindowHandle<Popover>, PlacementKey)>,
    visible: Rc<Cell<bool>>,
    cx: &mut App,
) -> anyhow::Result<(WindowHandle<Popover>, PlacementKey)> {
    // Use the current in-memory snapshot. Opening the popover performs no
    // topology or device query on the UI thread.
    let rows = controls.read(cx).active_displays().count().max(1);
    let fallback = Bounds::centered(None, size(px(WIDTH), height(rows)), cx);
    let (display, bounds, scale, edge) = placement(anchor, rows, cx)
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
            popover.live_placement = Some((anchor, bounds, key.clone(), rows));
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
    controls: Entity<Panel>,
    send: Sender<Command>,
    mock: bool,
    visible: Rc<Cell<bool>>,
    reveal: bool,
    show_without_activation: bool,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<Popover>> {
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
                    |popover: &mut Popover, controls, window, cx| {
                        let rows = controls.read(cx).active_displays().count().max(1);
                        popover.resize_for_rows(rows, window, cx);
                        cx.notify();
                    },
                )
                .detach();
                cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                    .detach();
                cx.observe_window_activation(window, |popover: &mut Popover, window, cx| {
                    if !popover.mock && !window.is_window_active() {
                        let _ = popover.hide_and_retire(window, cx);
                    }
                })
                .detach();
                Popover {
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
        let controls = cx.new(|_| Panel::preview_panel());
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

fn monitor_off_icon() -> gpui::Div {
    icon("\u{ea14}", 16.)
}

const POWER_WARNING: &str = "The physical power button may be needed to turn it back on.";

pub(crate) fn monitor_off_label(display: &crate::displays::Display, ready: bool) -> String {
    let name = &display.name;
    if ready {
        format!("Turn off {name}. {POWER_WARNING}")
    } else {
        format!("Turn off {name} is temporarily unavailable")
    }
}

pub(crate) fn monitor_off_button(
    id: gpui::SharedString,
    theme: Theme,
    enabled: bool,
    label: String,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> fluent_gpui::Button {
    let tooltip = label.clone();
    theme
        .styled_button(id, ButtonStyle::Subtle, enabled, on_click)
        .customize(move |el| {
            el.w(px(32.))
                .px_0()
                .flex_shrink_0()
                .aria_label(label)
                .tooltip(move |_, cx| {
                    cx.new(|_| fluent_gpui::FluentTooltip::new(tooltip.clone(), theme.light))
                        .into()
                })
        })
        .icon(monitor_off_icon())
}

fn height(rows: usize) -> Pixels {
    px(HEADER_HEIGHT
        + FOOTER_HEIGHT
        + 2. * BODY_PADDING
        // One DIP border on each edge of the outer panel and ScrollViewer.
        + 4.
        + rows as f32 * ROW_HEIGHT
        + rows.saturating_sub(1) as f32 * ROW_GAP)
}

fn placement(
    anchor: Rect,
    rows: usize,
    cx: &App,
) -> Option<(DisplayId, Bounds<Pixels>, f32, TrayEdge)> {
    let left = anchor.position.x as i32;
    let top = anchor.position.y as i32;
    let rect = RECT {
        left,
        top,
        right: left + anchor.size.width as i32,
        bottom: top + anchor.size.height as i32,
    };
    let mut monitor_info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: The rectangle and monitor info are initialized and valid for the calls.
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) };
    if !unsafe { GetMonitorInfoW(monitor, &mut monitor_info) }.as_bool() {
        return None;
    }
    let id = DisplayId::new(monitor.0 as u64);
    let display = cx
        .displays()
        .into_iter()
        .find(|display| display.id() == id)?;
    let physical_width = (monitor_info.rcMonitor.right - monitor_info.rcMonitor.left) as f32;
    let scale = display.bounds().size.width.as_f32() / physical_width;
    let anchor = Bounds::new(
        point(px(rect.left as f32 * scale), px(rect.top as f32 * scale)),
        size(
            px((rect.right - rect.left) as f32 * scale),
            px((rect.bottom - rect.top) as f32 * scale),
        ),
    );
    Some((
        id,
        anchored_bounds(anchor, display.bounds(), display.visible_bounds(), rows),
        scale,
        tray_edge(anchor, display.bounds(), display.visible_bounds()),
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrayEdge {
    Bottom,
    Top,
    Left,
    Right,
}

impl TrayEdge {
    fn entrance_offset(self, distance: i32) -> (i32, i32) {
        match self {
            Self::Bottom => (0, distance),
            Self::Top => (0, -distance),
            Self::Left => (-distance, 0),
            Self::Right => (distance, 0),
        }
    }
}

fn tray_edge(icon: Bounds<Pixels>, monitor: Bounds<Pixels>, work: Bounds<Pixels>) -> TrayEdge {
    let center = icon.center();
    // Prefer the inset closest to the icon. If an auto-hidden taskbar reserves
    // no work area, use the nearest physical monitor edge instead.
    let edges = [
        (
            monitor.bottom() - work.bottom(),
            (monitor.bottom() - center.y).abs(),
        ),
        (work.top() - monitor.top(), (center.y - monitor.top()).abs()),
        (
            work.left() - monitor.left(),
            (center.x - monitor.left()).abs(),
        ),
        (
            monitor.right() - work.right(),
            (monitor.right() - center.x).abs(),
        ),
    ];
    let has_inset = edges.iter().any(|(inset, _)| *inset > px(0.));
    let side = edges
        .iter()
        .enumerate()
        .filter(|(_, (inset, _))| !has_inset || *inset > px(0.))
        .min_by(|(_, (_, a)), (_, (_, b))| a.as_f32().total_cmp(&b.as_f32()))
        .map(|(index, _)| index)
        .unwrap_or_default();
    [
        TrayEdge::Bottom,
        TrayEdge::Top,
        TrayEdge::Left,
        TrayEdge::Right,
    ][side]
}

fn anchored_bounds(
    icon: Bounds<Pixels>,
    monitor: Bounds<Pixels>,
    work: Bounds<Pixels>,
    rows: usize,
) -> Bounds<Pixels> {
    let margin = px(MARGIN).min(work.size.width.min(work.size.height) / 4.);
    let gap = px(TRAY_GAP).min(margin);
    let edge = tray_edge(icon, monitor, work);
    let (xm, ym) = match edge {
        TrayEdge::Bottom | TrayEdge::Top => (margin, gap),
        TrayEdge::Left | TrayEdge::Right => (gap, margin),
    };
    let width = px(WIDTH).min(work.size.width - 2. * xm);
    let height = height(rows).min(work.size.height - 2. * ym);
    let center = icon.center();
    let (x, y) = match edge {
        TrayEdge::Top => (center.x - width / 2., icon.bottom().max(work.top()) + gap),
        TrayEdge::Left => (icon.right().max(work.left()) + gap, center.y - height / 2.),
        TrayEdge::Right => (
            icon.left().min(work.right()) - width - gap,
            center.y - height / 2.,
        ),
        TrayEdge::Bottom => (
            center.x - width / 2.,
            icon.top().min(work.bottom()) - height - gap,
        ),
    };
    Bounds::new(
        point(
            x.clamp(work.left() + xm, work.right() - width - xm),
            y.clamp(work.top() + ym, work.bottom() - height - ym),
        ),
        size(width, height),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the native window cache and the fixture share the same placement inputs"
)]
fn open_placed(
    bounds: Bounds<Pixels>,
    display: Option<DisplayId>,
    controls: Entity<Panel>,
    send: Sender<Command>,
    mock: bool,
    key: PlacementKey,
    cached: Option<(WindowHandle<Popover>, PlacementKey)>,
    visible: Rc<Cell<bool>>,
    reveal: bool,
    cold_entrance_bounds: Option<Bounds<Pixels>>,
    cx: &mut App,
) -> anyhow::Result<(WindowHandle<Popover>, PlacementKey, bool)> {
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

impl Popover {
    fn kept_visible(&mut self) {
        self.eviction.take();
        self.visible.set(true);
    }

    fn hide_and_retire(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.hide_with_grace(HIDDEN_POPOVER_GRACE, window, cx)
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
            .update(cx, |panel, _| panel.tray_popover_hidden());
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

    fn resize_for_rows(&mut self, rows: usize, window: &mut Window, cx: &App) {
        if !self.visible.get() {
            return;
        }
        let Some((anchor, previous, old_key, previous_rows)) = self.live_placement.as_ref() else {
            return;
        };
        if rows == *previous_rows {
            return;
        }
        let anchor = *anchor;
        let (display, bounds, scale) = placement(anchor, rows, cx).map_or_else(
            || {
                let size = size(previous.size.width, height(rows));
                let origin = point(
                    previous.origin.x,
                    previous.origin.y + (previous.size.height - size.height) / 2.,
                );
                (
                    None,
                    Bounds::new(origin, size),
                    f32::from_bits(old_key.scale_bits),
                )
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
        self.live_placement = Some((anchor, bounds, key, rows));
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
    handle: WindowHandle<Popover>,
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

pub(crate) fn hide(handle: WindowHandle<Popover>, cx: &mut App) -> anyhow::Result<()> {
    handle.update(cx, |popover, window, cx| {
        popover.hide_and_retire(window, cx)
    })??;
    Ok(())
}

impl Render for Popover {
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
                        .h(px(ROW_HEIGHT))
                        .justify_center()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().truncate().child(display.name.clone()))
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
                    if let Some(level) = display.brightness {
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(icon("\u{e706}", 16.))
                                .child(panel.brightness_control(display, level, theme, cx)),
                        )
                    } else {
                        row.child(theme.muted().child("Brightness unavailable"))
                    }
                }))
                .when_some(panel.popover_message(), |el, message| {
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
            .child(
                div()
                    .h(px(HEADER_HEIGHT))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px_4()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Brightness")
                    .when_some(mock_message, |el, message| {
                        el.child(
                            div()
                                .ml_auto()
                                .text_size(px(11.))
                                .text_color(theme.secondary)
                                .child(message),
                        )
                    }),
            )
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
                                let _ = send.try_send(Command::Home);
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

#[cfg(debug_assertions)]
pub(crate) fn draw_hidden_fixture(cx: &mut App) {
    let panel = cx.new(|_| Panel::preview_panel());
    let (send, _) = async_channel::unbounded();
    let bounds = Bounds::centered(None, size(px(WIDTH), height(2)), cx);
    let open_started = std::time::Instant::now();
    let window = cx
        .open_window(
            WindowOptions {
                show: false,
                titlebar: None,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|cx| Popover {
                    controls: panel,
                    focus: cx.focus_handle(),
                    scrollbar: Scrollbar::default(),
                    send,
                    mock: true,
                    mock_message: None,
                    visible: Rc::new(Cell::new(false)),
                    live_placement: None,
                    entrance: (0, (0, 0)),
                    eviction: None,
                })
            },
        )
        .expect("create hidden popover fixture");
    let open_elapsed = open_started.elapsed();
    let draw_started = std::time::Instant::now();
    cx.update_window(gpui::AnyWindowHandle::from(window), |_, w, cx| {
        w.draw(cx).clear(cx);
    })
    .expect("draw hidden popover fixture");
    let draw_elapsed = draw_started.elapsed();
    eprintln!(
        "popover fixture first rendered frame: open {open_elapsed:?}; render {draw_elapsed:?}; total {:?}",
        open_elapsed + draw_elapsed
    );
}

/// Hidden cold-versus-warm benchmark for the real popover view. It uses fixture
/// data and fixed bounds, without display enumeration or monitor I/O.
#[cfg(any(debug_assertions, test))]
#[cfg_attr(test, test)]
#[cfg_attr(test, ignore = "hidden GPUI renderer benchmark")]
pub(crate) fn frame_benchmark() {
    use std::time::{Instant, SystemTime, UNIX_EPOCH};
    let start = Instant::now();
    let entered = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_micros();
    gpui_platform::application()
        .with_windowing(gpui::WindowingRequest::Headless)
        .with_quit_mode(gpui::QuitMode::Explicit)
        .run(move |cx| {
            let headless = start.elapsed();
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.request_windowing(gpui::WindowingRequest::Windowed(
                        gpui::GraphicalEnvironment::detect(),
                    ))
                })
                .await
                .expect("initialize renderer");
                let renderer = start.elapsed() - headless;
                cx.update(|cx| benchmark_draws(cx, entered, headless, renderer));
            })
            .detach();
        });
}

#[cfg(any(debug_assertions, test))]
fn benchmark_draws(
    cx: &mut App,
    entered: u128,
    headless: std::time::Duration,
    renderer: std::time::Duration,
) {
    let controls = cx.new(|_| Panel::preview_panel());
    let (send, _) = async_channel::unbounded();
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(WIDTH), height(2)));
    let key = PlacementKey {
        anchor: (40, 40, 20, 20),
        display: None,
        scale_bits: 1.0f32.to_bits(),
        bounds_bits: [
            bounds.origin.x.as_f32().to_bits(),
            bounds.origin.y.as_f32().to_bits(),
            bounds.size.width.as_f32().to_bits(),
            bounds.size.height.as_f32().to_bits(),
        ],
    };
    let visible = Rc::new(Cell::new(false));
    let cold_started = std::time::Instant::now();
    let (cold, key, _) = open_placed(
        bounds,
        None,
        controls.clone(),
        send.clone(),
        true,
        key,
        None,
        visible.clone(),
        false,
        None,
        cx,
    )
    .expect("create cold hidden popover benchmark window");
    let cold_create = cold_started.elapsed();
    let cold_draw_started = std::time::Instant::now();
    cx.update_window(gpui::AnyWindowHandle::from(cold), |_, window, cx| {
        window.draw(cx).clear(cx);
    })
    .expect("draw cold hidden popover benchmark window");
    let cold_draw = cold_draw_started.elapsed();
    let drawn = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_micros();
    let hwnd = cold.update(cx, |_, w, _| native_hwnd(w).unwrap()).unwrap();

    let reused_started = std::time::Instant::now();
    let (reused, _, _) = open_placed(
        bounds,
        None,
        controls,
        send,
        true,
        key.clone(),
        Some((cold, key)),
        visible,
        false,
        None,
        cx,
    )
    .expect("reuse exact-placement hidden popover window");
    let lookup = reused_started.elapsed();
    assert_eq!(
        gpui::AnyWindowHandle::from(cold).window_id(),
        gpui::AnyWindowHandle::from(reused).window_id(),
        "exact placement must preserve the native window identity",
    );
    let reused_draw_started = std::time::Instant::now();
    cx.update_window(gpui::AnyWindowHandle::from(reused), |_, window, cx| {
        window.draw(cx).clear(cx);
    })
    .expect("draw reused hidden popover benchmark window");
    let reused_draw = reused_draw_started.elapsed();
    assert_eq!(
        hwnd,
        reused
            .update(cx, |_, w, _| native_hwnd(w).unwrap())
            .unwrap()
    );
    // SAFETY: the window remains owned by GPUI for both draws.
    assert!(!unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd) }.as_bool());
    eprintln!(
        "fixture_us {entered} {drawn} {} {} {} {} {} {}",
        headless.as_micros(),
        renderer.as_micros(),
        cold_create.as_micros(),
        cold_draw.as_micros(),
        lookup.as_micros(),
        reused_draw.as_micros()
    );
    eprintln!(
        "popover warm benchmark (fixture, hidden, no monitor/power I/O): cold create {cold_create:?}, cold draw {cold_draw:?}, exact-key reuse {lookup:?}, reused draw {reused_draw:?}"
    );
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(150))
            .await;
        cx.update(|cx| cx.quit());
    })
    .detach();
}

#[cfg(test)]
mod placement_key_tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn bottom_tray_centers_on_icon_until_the_work_area_edge() {
        let monitor = rect(-1920., 0., 1920., 1080.);
        let work = rect(-1920., 0., 1920., 1040.);
        let icon = rect(-650., 1048., 24., 24.);
        let popup = anchored_bounds(icon, monitor, work, 2);
        assert_eq!(popup.center().x, icon.center().x);
        assert_eq!(popup.bottom(), px(1036.));

        let corner = rect(-30., 1048., 24., 24.);
        assert_eq!(anchored_bounds(corner, monitor, work, 2).right(), px(-8.));
    }

    #[test]
    fn left_tray_and_auto_hidden_top_tray_use_the_respective_edge() {
        let monitor = rect(0., 0., 1920., 1080.);
        let icon = rect(10., 480., 24., 24.);
        let popup = anchored_bounds(icon, monitor, rect(48., 0., 1872., 1080.), 2);
        assert_eq!(popup.left(), px(52.));
        assert_eq!(popup.center().y, icon.center().y);

        let top_icon = rect(900., 2., 24., 24.);
        let popup = anchored_bounds(top_icon, monitor, monitor, 2);
        assert_eq!(popup.top(), px(30.));
        assert_eq!(popup.center().x, top_icon.center().x);
    }

    #[test]
    fn entrance_moves_inward_from_each_edge_without_overshoot() {
        for (edge, offset) in [
            (TrayEdge::Left, (-25, 0)),
            (TrayEdge::Right, (25, 0)),
            (TrayEdge::Top, (0, -25)),
            (TrayEdge::Bottom, (0, 25)),
        ] {
            assert_eq!(edge.entrance_offset(25), offset);
            assert_eq!(entrance_at(offset, 0.), offset);
            assert_eq!(
                entrance_at(offset, 0.5),
                (3 * offset.0.signum(), 3 * offset.1.signum())
            );
            assert_eq!(entrance_at(offset, 1.), (0, 0));
        }
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop; creates hidden mock popovers only"]
    fn cold_fixture_grows_without_scrolling() {
        let measurements = Rc::new(std::cell::RefCell::new(Vec::new()));
        let results = measurements.clone();
        gpui_platform::application()
            .with_quit_mode(gpui::QuitMode::Explicit)
            .run(move |cx| {
                let anchor = Rect::default();
                let (id, one_row, scale, _) = placement(anchor, 1, cx).unwrap();
                let (_, two_rows, _, _) = placement(anchor, 2, cx).unwrap();
                let controls = cx.new(|_| {
                    let mut panel = Panel::preview_panel();
                    panel.set_preview_monitor_count(1);
                    panel
                });
                let (send, _) = async_channel::unbounded();
                let key = placement_key(anchor, Some(id), scale, one_row);
                let popover = open_at(
                    one_row,
                    Some(id),
                    controls.clone(),
                    send,
                    true,
                    Rc::new(Cell::new(true)),
                    false,
                    true,
                    cx,
                )
                .unwrap();
                popover
                    .update(cx, |popover, window, _| {
                        hide_native(window).unwrap();
                        popover.live_placement = Some((anchor, one_row, key, 1));
                    })
                    .unwrap();
                controls.update(cx, |panel, cx| {
                    panel.set_preview_monitor_count(2);
                    cx.notify();
                });
                cx.spawn(async move |cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    cx.update(|cx| {
                        cx.update_window(gpui::AnyWindowHandle::from(popover), |_, window, cx| {
                            window.draw(cx).clear(cx);
                        })
                        .unwrap();
                        popover
                            .update(cx, |popover, window, _| {
                                let live_height =
                                    popover.live_placement.as_ref().unwrap().1.size.height;
                                let viewport = window.viewport_size().height;
                                let offset = popover.scrollbar.max_vertical_offset();
                                results.borrow_mut().push((
                                    two_rows.size.height,
                                    live_height,
                                    viewport,
                                    offset,
                                ));
                            })
                            .unwrap();
                        cx.quit();
                    });
                })
                .detach();
            });
        let measurements = measurements.borrow();
        assert_eq!(measurements.len(), 1);
        let (expected, positioned, viewport, overflow) = measurements[0];
        eprintln!(
            "cold-to-two: expected={expected:?}, positioned={positioned:?}, viewport={viewport:?}, overflow={overflow:?}"
        );
        assert_eq!(expected, positioned);
        assert!((viewport - expected).abs() <= px(1.));
        assert_eq!(overflow, px(0.));
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop; creates one hidden fixture window"]
    fn hidden_popover_warm_reuse_cancels_retirement_and_idle_releases_window() {
        let completed = Rc::new(Cell::new(false));
        let result = completed.clone();
        gpui_platform::application()
            .with_quit_mode(gpui::QuitMode::Explicit)
            .run(move |cx| {
                let controls = cx.new(|_| Panel::preview_panel());
                let (send, _) = async_channel::unbounded();
                let bounds = Bounds::centered(None, size(px(WIDTH), height(2)), cx);
                let key = placement_key(Rect::default(), None, 1.0, bounds);
                let visible = Rc::new(Cell::new(false));
                let (initial, _, _) = open_placed(
                    bounds,
                    None,
                    controls.clone(),
                    send.clone(),
                    false,
                    key.clone(),
                    None,
                    visible.clone(),
                    false,
                    None,
                    cx,
                )
                .unwrap();
                let grace = Duration::from_millis(500);
                initial
                    .update(cx, |p, w, cx| {
                        // Logical visibility only: the fixture never shows or focuses its HWND.
                        p.kept_visible();
                        p.hide_with_grace(grace, w, cx)
                    })
                    .unwrap()
                    .unwrap();

                let (reopened, _, created) = open_placed(
                    bounds,
                    None,
                    controls,
                    send,
                    false,
                    key.clone(),
                    Some((initial, key)),
                    visible,
                    false,
                    None,
                    cx,
                )
                .unwrap();
                assert!(!created);
                reopened.update(cx, |p, _, _| p.kept_visible()).unwrap();
                cx.spawn(async move |cx| {
                    cx.background_executor().timer(grace * 2).await;
                    reopened
                        .update(cx, |p, w, cx| {
                            assert!(p.visible.get());
                            p.hide_with_grace(grace, w, cx)
                        })
                        .unwrap()
                        .unwrap();
                    cx.background_executor().timer(grace * 2).await;
                    assert!(reopened.update(cx, |_, _, _| ()).is_err());
                    result.set(true);
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
        assert!(completed.get());
    }

    fn key() -> PlacementKey {
        PlacementKey {
            anchor: (100, 200, 24, 24),
            display: Some(7),
            scale_bits: 1.25f32.to_bits(),
            bounds_bits: [
                10.0f32.to_bits(),
                20.0f32.to_bits(),
                356.0f32.to_bits(),
                240.0f32.to_bits(),
            ],
        }
    }

    #[test]
    fn exact_placement_reuses_only_when_all_inputs_match() {
        let original = key();
        assert_eq!(original, key());
        let mut changed = key();
        changed.anchor.0 += 1;
        assert_ne!(original, changed);
        let mut changed = key();
        changed.display = Some(8);
        assert_ne!(original, changed);
        let mut changed = key();
        changed.scale_bits = 1.5f32.to_bits();
        assert_ne!(original, changed);
        let mut changed = key();
        changed.bounds_bits[2] = 357.0f32.to_bits();
        assert_ne!(original, changed);
    }
}
