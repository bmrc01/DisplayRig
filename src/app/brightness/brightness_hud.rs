//! Compact non-focus-stealing Acrylic HUD shown while adjusting brightness via shortcuts.
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::Result;
use gpui::{
    AnyWindowHandle, App, Bounds, Context, DisplayId, Div, Entity, Pixels, Role, Size, Task,
    Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, div,
    point, prelude::*, px, size,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromWindow,
};
#[cfg(debug_assertions)]
use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, HWND_TOPMOST, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};

use super::stepped_level;
use crate::app::components::popover::{
    self, FLUENT_ENTRANCE_DURATION, FLUENT_EXIT_DURATION, PopoverBackdrop, PopoverChrome,
    fluent_accelerate, fluent_decelerate, move_native_by, notify_nc_active, wait_for_frame,
};
use crate::app::theme::{ICON_BRIGHTNESS, Theme, icon};
use crate::app::{BrightnessTarget, DisplayPanel, native_window};

// Hardware flyout including the one-pixel stroke on each side.
const SINGLE_WIDTH: f32 = 194.;
const SINGLE_HEIGHT: f32 = 49.;
const MULTI_WIDTH: f32 = 276.;
const MULTI_PADDING_Y: f32 = 12.;
const MULTI_ROW_HEIGHT: f32 = 34.;
const MULTI_ROW_GAP: f32 = 10.;
const MAX_MULTI_ROWS: usize = 6;
const BOTTOM_MARGIN: f32 = 24.;
const SIDE_MARGIN: f32 = 8.;
const SLIDE_DISTANCE: f32 = 32.;
const ENTRANCE_DURATION: Duration = FLUENT_ENTRANCE_DURATION;
const EXIT_DURATION: Duration = FLUENT_EXIT_DURATION;
const HUD_VISIBLE_DURATION: Duration = Duration::from_millis(1600);
const HIDDEN_HUD_GRACE: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq)]
struct HudPlacement {
    display: Option<DisplayId>,
    bounds: Bounds<Pixels>,
    scale: f32,
    desired: Size<Pixels>,
}

impl HudPlacement {
    fn same_monitor(&self, other: Option<DisplayId>) -> bool {
        self.display == other
    }
}

pub(in crate::app) struct BrightnessHud {
    controls: Entity<DisplayPanel>,
    chrome: PopoverChrome,
    mock: bool,
    visible: Rc<Cell<bool>>,
    placement: Option<HudPlacement>,
    motion_gen: u64,
    slide_offset: (i32, i32),
    exiting: bool,
    auto_hide: Option<Task<()>>,
    eviction: Option<Task<()>>,
    was_loading: bool,
}

fn hud_size(monitor_count: usize) -> Size<Pixels> {
    if monitor_count <= 1 {
        size(px(SINGLE_WIDTH), px(SINGLE_HEIGHT))
    } else {
        let rows = monitor_count.min(MAX_MULTI_ROWS);
        let height = 2. * MULTI_PADDING_Y
            + 2.
            + rows as f32 * MULTI_ROW_HEIGHT
            + rows.saturating_sub(1) as f32 * MULTI_ROW_GAP;
        size(px(MULTI_WIDTH), px(height))
    }
}

fn bottom_center_bounds(work: Bounds<Pixels>, desired: Size<Pixels>) -> Bounds<Pixels> {
    let margin = px(SIDE_MARGIN).min(work.size.width.min(work.size.height) / 4.);
    let width = desired
        .width
        .min((work.size.width - 2. * margin).max(px(1.)));
    let height = desired
        .height
        .min((work.size.height - 2. * margin).max(px(1.)));
    let bottom_margin = px(BOTTOM_MARGIN).min((work.size.height - height - margin).max(margin));
    let x = (work.left() + (work.size.width - width) / 2.)
        .clamp(work.left() + margin, work.right() - width - margin);
    let y = (work.bottom() - height - bottom_margin)
        .clamp(work.top() + margin, work.bottom() - height - margin);
    Bounds::new(point(x, y), size(width, height))
}

fn active_monitor_id() -> Option<DisplayId> {
    // SAFETY: Querying the foreground window and nearest monitor is read-only.
    let monitor = unsafe {
        let foreground = GetForegroundWindow();
        if foreground.0.is_null() {
            MonitorFromWindow(HWND::default(), MONITOR_DEFAULTTOPRIMARY)
        } else {
            MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST)
        }
    };
    (!monitor.0.is_null()).then(|| DisplayId::new(monitor.0 as u64))
}

fn monitor_scale(display_id: DisplayId, logical_width: f32) -> f32 {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let hmonitor = windows::Win32::Graphics::Gdi::HMONITOR(u64::from(display_id) as *mut _);
    // SAFETY: The monitor handle is derived from a live DisplayId and info is initialized.
    if unsafe { GetMonitorInfoW(hmonitor, &mut info) }.as_bool() {
        let physical_width = (info.rcMonitor.right - info.rcMonitor.left) as f32;
        if physical_width > 0. && logical_width > 0. {
            return physical_width / logical_width;
        }
    }
    1.0
}

fn placement_for_display(
    display_id: Option<DisplayId>,
    desired: Size<Pixels>,
    cx: &App,
) -> HudPlacement {
    let display = display_id
        .and_then(|id| cx.displays().into_iter().find(|d| d.id() == id))
        .or_else(|| cx.primary_display());
    if let Some(display) = display {
        let id = display.id();
        let bounds = bottom_center_bounds(display.visible_bounds(), desired);
        let scale = monitor_scale(id, display.bounds().size.width.as_f32());
        HudPlacement {
            display: Some(id),
            bounds,
            scale,
            desired,
        }
    } else {
        HudPlacement {
            display: None,
            bounds: Bounds::centered(None, desired, cx),
            scale: 1.0,
            desired,
        }
    }
}

fn hud_entries(panel: &DisplayPanel) -> Vec<(String, String, u32)> {
    panel
        .active_displays()
        .filter_map(|display| {
            let base = display.brightness?;
            if !panel.preview_mock && display.brightness_control.is_none() {
                return None;
            }
            let current = panel
                .brightness_level(&BrightnessTarget::Hardware(display.id.clone()))
                .unwrap_or(base);
            let shown = if panel.queued_brightness.is_empty() {
                current
            } else {
                stepped_level(current, &panel.queued_brightness)
            };
            Some((display.id.clone(), display.name.clone(), shown))
        })
        .collect()
}

fn is_loading(panel: &DisplayPanel, entries_empty: bool) -> bool {
    entries_empty && (panel.busy || panel.refresh_in_flight || !panel.snapshot_loaded)
}

fn slide_offset_for_scale(scale: f32, reduce_motion: bool) -> (i32, i32) {
    if reduce_motion {
        (0, 0)
    } else {
        (0, (SLIDE_DISTANCE * scale).round() as i32)
    }
}

pub(in crate::app) async fn show(
    controls: Entity<DisplayPanel>,
    cached: Option<WindowHandle<BrightnessHud>>,
    visible: Rc<Cell<bool>>,
    cx: &mut gpui::AsyncApp,
) -> Result<WindowHandle<BrightnessHud>> {
    let (loading, target, reused) = cx.update(|cx| -> Result<_> {
        let panel = controls.read(cx);
        let entries = hud_entries(panel);
        let loading = is_loading(panel, entries.is_empty());
        let desired = hud_size(entries.len());
        let target_display = active_monitor_id();
        let target = placement_for_display(target_display, desired, cx);

        if let Some(handle) = cached {
            let can_reuse = handle
                .update(cx, |hud, _, _| {
                    hud.placement
                        .as_ref()
                        .is_some_and(|current| current.same_monitor(target.display))
                })
                .unwrap_or(false);
            if can_reuse {
                let entrance = handle.update(cx, |hud, window, cx| -> Result<_> {
                    hud.was_loading = loading;
                    let was_visible = hud.visible.get();
                    if !was_visible {
                        window.set_window_title(tr!("brightness_indicator"));
                        hud.chrome.invalidate();
                    }
                    let was_exiting = hud.exiting;
                    hud.exiting = false;
                    if was_exiting {
                        // Interrupt the slide-out and glide back up from the current offset.
                        hud.motion_gen = hud.motion_gen.wrapping_add(1);
                        let resume_offset = hud.slide_offset;
                        hud.kept_visible(window, cx);
                        cx.notify();
                        return Ok((hud.motion_gen, resume_offset, false));
                    }
                    hud.sync_bounds(&target, window);
                    let started_offset = if !was_visible {
                        hud.stop_motion(window);
                        let offset = slide_offset_for_scale(target.scale, cx.reduce_motion());
                        if offset != (0, 0) && move_native_by(window, offset).is_ok() {
                            hud.slide_offset = offset;
                            offset
                        } else {
                            (0, 0)
                        }
                    } else {
                        (0, 0)
                    };
                    if !was_visible {
                        show_no_activate(window)?;
                    }
                    hud.kept_visible(window, cx);
                    cx.notify();
                    Ok((hud.motion_gen, started_offset, false))
                })??;
                if entrance.1 != (0, 0) {
                    animate_slide_in(handle, entrance.0, entrance.1, entrance.2, cx);
                }
                return Ok((loading, target, Some(handle)));
            }
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        Ok((loading, target, None))
    })?;
    if let Some(handle) = reused {
        return Ok(handle);
    }

    let offset = cx.update(|cx| slide_offset_for_scale(target.scale, cx.reduce_motion()));
    let entering = Bounds::new(
        point(
            target.bounds.origin.x + px(offset.0 as f32 / target.scale),
            target.bounds.origin.y + px(offset.1 as f32 / target.scale),
        ),
        target.bounds.size,
    );
    let handle = open_window(
        entering,
        target.clone(),
        controls,
        false,
        visible,
        loading,
        true,
        cx,
    )
    .await?;
    cx.update(|cx| -> Result<()> {
        let generation = handle.update(cx, |hud, window, cx| -> Result<u64> {
            apply_hud_styles(window)?;
            notify_nc_active(window);
            hud.slide_offset = offset;
            hud.kept_visible(window, cx);
            Ok(hud.motion_gen)
        })??;
        if offset != (0, 0) {
            animate_slide_in(handle, generation, offset, false, cx);
        }
        Ok(())
    })?;
    Ok(handle)
}

pub(in crate::app) fn hide(handle: WindowHandle<BrightnessHud>, cx: &mut App) -> Result<()> {
    handle.update(cx, |hud, window, cx| hud.hide_immediately(window, cx))??;
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "native HUD window creation keeps placement, backdrop, visibility, and preview options explicit"
)]
async fn open_window(
    initial_bounds: Bounds<Pixels>,
    placement: HudPlacement,
    controls: Entity<DisplayPanel>,
    mock: bool,
    visible: Rc<Cell<bool>>,
    was_loading: bool,
    show: bool,
    cx: &mut gpui::AsyncApp,
) -> Result<WindowHandle<BrightnessHud>> {
    let display_id = placement.display;
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(initial_bounds)),
            titlebar: None,
            // A normal preview window would add the system accent frame
            // around the flyout stroke and change the captured geometry.
            kind: WindowKind::PopUp,
            show,
            focus: mock,
            display_id,
            window_background: WindowBackgroundAppearance::Transparent,
            is_resizable: false,
            is_minimizable: false,
            is_movable: false,
            ..Default::default()
        },
        move |window, cx| {
            window.set_window_title(tr!("brightness_indicator"));
            cx.new(|cx| {
                cx.observe_in(
                    &controls,
                    window,
                    |hud: &mut BrightnessHud, controls, window, cx| {
                        let panel = controls.read(cx);
                        if !hud.mock && !panel.app_settings.show_brightness_flyout {
                            hud.start_dismiss(window, cx);
                            return;
                        }
                        let entries = hud_entries(panel);
                        let loading = is_loading(panel, entries.is_empty());
                        let desired = hud_size(entries.len());
                        if hud.visible.get() && !hud.exiting {
                            if let Some(current) = hud.placement.as_ref()
                                && current.desired != desired
                            {
                                let next = placement_for_display(current.display, desired, cx);
                                hud.sync_bounds(&next, window);
                            }
                            if hud.was_loading && !loading {
                                hud.was_loading = false;
                                if !hud.mock {
                                    hud.schedule_auto_hide(window, cx);
                                }
                            }
                        }
                        cx.notify();
                    },
                )
                .detach();
                cx.observe_window_appearance(window, |hud: &mut BrightnessHud, _, cx| {
                    hud.chrome.invalidate();
                    cx.notify();
                })
                .detach();
                BrightnessHud {
                    controls,
                    chrome: PopoverChrome::new(PopoverBackdrop::InactiveAcrylic),
                    mock,
                    visible,
                    placement: Some(placement),
                    motion_gen: 0,
                    slide_offset: (0, 0),
                    exiting: false,
                    auto_hide: None,
                    eviction: None,
                    was_loading,
                }
            })
        },
    )
    .await
}

#[cfg(feature = "visual-tests")]
pub(in crate::app) async fn open_hidden_fixture(
    controls: Entity<DisplayPanel>,
    cx: &mut gpui::AsyncApp,
) -> WindowHandle<BrightnessHud> {
    let placement = cx.update(|cx| {
        let entries = hud_entries(controls.read(cx));
        let desired = hud_size(entries.len());
        placement_for_display(active_monitor_id(), desired, cx)
    });
    open_window(
        placement.bounds,
        placement,
        controls,
        true,
        Rc::new(Cell::new(false)),
        false,
        false,
        cx,
    )
    .await
    .expect("create hidden brightness HUD capture window")
}

#[cfg(debug_assertions)]
pub(in crate::app) async fn open_store_preview(
    controls: Entity<DisplayPanel>,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<WindowHandle<BrightnessHud>> {
    let placement = cx.update(|cx| {
        let entries = hud_entries(controls.read(cx));
        let desired = hud_size(entries.len());
        placement_for_display(None, desired, cx)
    });
    let handle = open_window(
        placement.bounds,
        placement,
        controls,
        true,
        Rc::new(Cell::new(true)),
        false,
        true,
        cx,
    )
    .await?;
    let _ = handle.update(cx, |_, window, _| {
        if let Ok(hwnd) = native_window(window) {
            // SAFETY: Isolated preview window owned by GPUI.
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
        }
    });
    Ok(handle)
}

#[cfg(debug_assertions)]
pub(crate) fn preview(monitors: Option<usize>) {
    gpui_platform::application().run(move |cx| {
        let controls = cx.new(|_| {
            let mut panel = DisplayPanel::preview_panel();
            if let Some(count) = monitors {
                panel.displays = panel.displays.into_iter().take(count.max(1)).collect();
            }
            panel
        });
        let entries = hud_entries(controls.read(cx));
        let desired = hud_size(entries.len());
        let placement = placement_for_display(active_monitor_id(), desired, cx);
        cx.spawn(async move |cx| {
            let handle = open_window(
                placement.bounds,
                placement,
                controls,
                true,
                Rc::new(Cell::new(true)),
                false,
                true,
                cx,
            )
            .await
            .expect("open brightness HUD preview");
            let _ = handle.update(cx, |_, window, _| {
                if let Ok(hwnd) = native_window(window) {
                    // SAFETY: Isolated preview window owned by GPUI.
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_SHOW);
                    }
                }
            });
        })
        .detach();
    });
}

impl BrightnessHud {
    fn kept_visible(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.eviction.take();
        self.visible.set(true);
        if !self.mock {
            self.schedule_auto_hide(window, cx);
        }
    }

    fn schedule_auto_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let timer = cx.background_executor().timer(HUD_VISIBLE_DURATION);
        self.auto_hide = Some(cx.spawn_in(window, async move |hud, cx| {
            timer.await;
            let _ = hud.update_in(cx, |hud, window, cx| {
                hud.start_dismiss(window, cx);
            });
        }));
    }

    fn start_dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.auto_hide.take();
        if !self.visible.get() || self.exiting {
            return;
        }
        let scale = self.placement.as_ref().map_or(1.0, |p| p.scale);
        let target = slide_offset_for_scale(scale, cx.reduce_motion());
        if target == (0, 0) || self.mock {
            let _ = self.hide_immediately(window, cx);
            return;
        }
        self.exiting = true;
        self.motion_gen = self.motion_gen.wrapping_add(1);
        let generation = self.motion_gen;
        let start = self.slide_offset;
        let handle = window.window_handle().downcast::<Self>();
        if let Some(handle) = handle {
            animate_slide_out(handle, generation, start, target, cx);
        } else {
            let _ = self.hide_immediately(window, cx);
        }
    }

    fn hide_immediately(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        self.hide_with_grace(HIDDEN_HUD_GRACE, window, cx)
    }

    fn hide_with_grace(
        &mut self,
        delay: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.auto_hide.take();
        self.exiting = false;
        if !self.visible.replace(false) {
            return Ok(());
        }
        let result = hide_native(window);
        self.stop_motion(window);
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

    fn stop_motion(&mut self, window: &Window) {
        self.motion_gen = self.motion_gen.wrapping_add(1);
        let (x, y) = self.slide_offset;
        if move_native_by(window, (-x, -y)).is_ok() {
            self.slide_offset = (0, 0);
        }
    }

    fn sync_bounds(&mut self, next: &HudPlacement, window: &mut Window) {
        let Some(previous) = self.placement.as_ref().map(|p| p.bounds) else {
            self.placement = Some(next.clone());
            return;
        };
        if previous == next.bounds {
            return;
        }
        self.stop_motion(window);
        let delta = |a: Pixels, b: Pixels| ((a - b).as_f32() * next.scale).round() as i32;
        if move_native_by(
            window,
            (
                delta(next.bounds.origin.x, previous.origin.x),
                delta(next.bounds.origin.y, previous.origin.y),
            ),
        )
        .is_ok()
        {
            if previous.size != next.bounds.size {
                window.resize(next.bounds.size);
            }
            self.placement = Some(next.clone());
        }
    }
}

fn entrance_at(start: (i32, i32), progress: f32) -> (i32, i32) {
    fluent_decelerate(start, progress)
}

fn exit_at(start: (i32, i32), target: (i32, i32), progress: f32) -> (i32, i32) {
    fluent_accelerate(start, target, progress)
}

fn animate_slide_in(
    handle: WindowHandle<BrightnessHud>,
    generation: u64,
    start_offset: (i32, i32),
    wait_first_frame: bool,
    cx: &mut App,
) {
    let any_handle = AnyWindowHandle::from(handle);
    cx.spawn(async move |cx| {
        if wait_first_frame && !wait_for_frame(any_handle, cx).await {
            return;
        }
        let started = Instant::now();
        loop {
            if !wait_for_frame(any_handle, cx).await {
                break;
            }
            let progress = started.elapsed().as_secs_f32() / ENTRANCE_DURATION.as_secs_f32();
            let next = entrance_at(start_offset, progress);
            let keep_going = handle.update(cx, |hud, window, _| {
                if !hud.visible.get() || hud.exiting || hud.motion_gen != generation {
                    return false;
                }
                let (x, y) = hud.slide_offset;
                if move_native_by(window, (next.0 - x, next.1 - y)).is_err() {
                    hud.stop_motion(window);
                    return false;
                }
                hud.slide_offset = next;
                progress < 1. && next != (0, 0)
            });
            if !keep_going.unwrap_or(false) {
                break;
            }
        }
    })
    .detach();
}

fn animate_slide_out(
    handle: WindowHandle<BrightnessHud>,
    generation: u64,
    start_offset: (i32, i32),
    target_offset: (i32, i32),
    cx: &mut Context<BrightnessHud>,
) {
    let any_handle = AnyWindowHandle::from(handle);
    cx.spawn(async move |_, cx| {
        let started = Instant::now();
        loop {
            if !wait_for_frame(any_handle, cx).await {
                break;
            }
            let progress = started.elapsed().as_secs_f32() / EXIT_DURATION.as_secs_f32();
            let next = exit_at(start_offset, target_offset, progress);
            let keep_going = handle.update(cx, |hud, window, cx| {
                if !hud.visible.get() || !hud.exiting || hud.motion_gen != generation {
                    return false;
                }
                let (x, y) = hud.slide_offset;
                if move_native_by(window, (next.0 - x, next.1 - y)).is_err() {
                    let _ = hud.hide_immediately(window, cx);
                    return false;
                }
                hud.slide_offset = next;
                if progress >= 1. || next == target_offset {
                    let _ = hud.hide_immediately(window, cx);
                    return false;
                }
                true
            });
            if !keep_going.unwrap_or(false) {
                break;
            }
        }
    })
    .detach();
}

fn apply_hud_styles(window: &Window) -> Result<()> {
    let hwnd = native_window(window)?;
    // SAFETY: This HWND belongs to the live GPUI window on this UI thread.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let extra =
            (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_TRANSPARENT).0 as isize;
        let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | extra);
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )?;
    }
    Ok(())
}

fn show_no_activate(window: &Window) -> Result<()> {
    let hwnd = native_window(window)?;
    // SAFETY: This HWND belongs to the live GPUI window; show topmost without activation.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )?;
    }
    notify_nc_active(window);
    Ok(())
}

fn hide_native(window: &Window) -> Result<()> {
    let hwnd = native_window(window)?;
    // SAFETY: This HWND belongs to the live GPUI window.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    Ok(())
}

fn level_bar(level: u32, theme: Theme) -> Div {
    fluent_gpui::Slider::level_bar(level as f32 / 100., theme.light, theme.accent)
}

impl Render for BrightnessHud {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self.controls.read(cx);
        let theme = Theme::for_window(window, panel.theme_choice);
        let surface = self.chrome.sync(window, theme.light);
        let entries = hud_entries(panel);
        let loading = is_loading(panel, entries.is_empty());

        let container = popover::shell("brightness-hud", theme, surface)
            .role(Role::Status)
            .justify_center();

        match entries.as_slice() {
            [(_, name, level)] => container
                .aria_label(tr!("brightness_value", name = name, level = level))
                .pl(px(12.))
                .pr(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(icon(ICON_BRIGHTNESS, 16.).w(px(16.)))
                        .child(
                            div()
                                .ml(px(14.))
                                .mr(px(6.))
                                .flex_1()
                                .min_w_0()
                                .child(level_bar(*level, theme)),
                        )
                        .child(
                            div()
                                // Keep the same center for 0–100 at fractional DPI.
                                .w(px(28.))
                                .flex_shrink_0()
                                .text_center()
                                .whitespace_nowrap()
                                .child(level.to_string()),
                        ),
                ),
            [] if loading => container
                .aria_label(tr!("reading_brightness"))
                .px_4()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(icon(ICON_BRIGHTNESS, 16.))
                        .child(
                            div().flex_1().min_w_0().child(
                                fluent_gpui::ProgressBar::indeterminate(
                                    "brightness-hud-loading",
                                    tr!("reading_brightness"),
                                )
                                .light_theme(theme.light)
                                .with_accent(theme.accent),
                            ),
                        ),
                ),
            [] => container
                .aria_label(tr!("brightness_unavailable"))
                .px(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(icon(ICON_BRIGHTNESS, 16.))
                        .child(
                            theme
                                .muted()
                                .text_size(px(12.))
                                .truncate()
                                .child(tr!("brightness_unavailable")),
                        ),
                ),
            many => {
                let shown = &many[..many.len().min(MAX_MULTI_ROWS)];
                container
                    .aria_label(tr!("display_brightness"))
                    .px_4()
                    .py(px(MULTI_PADDING_Y))
                    .gap(px(MULTI_ROW_GAP))
                    .children(shown.iter().map(|(_, name, level)| {
                        div()
                            .h(px(MULTI_ROW_HEIGHT))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon(ICON_BRIGHTNESS, 14.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.))
                                            .line_height(px(16.))
                                            .child(name.clone()),
                                    )
                                    .child(
                                        div()
                                            .w(px(34.))
                                            .flex_shrink_0()
                                            .text_right()
                                            .text_size(px(12.))
                                            .line_height(px(16.))
                                            .child(tr!("percentage", value = level)),
                                    ),
                            )
                            .child(level_bar(*level, theme))
                    }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn hud_dimensions_stay_compact_for_single_and_multi_monitor() {
        assert_eq!(hud_size(0), size(px(SINGLE_WIDTH), px(SINGLE_HEIGHT)));
        assert_eq!(hud_size(1), size(px(SINGLE_WIDTH), px(SINGLE_HEIGHT)));
        let two = hud_size(2);
        assert_eq!(two.width, px(MULTI_WIDTH));
        assert!(two.height > px(SINGLE_HEIGHT));
        let three = hud_size(3);
        assert_eq!(
            three.height - two.height,
            px(MULTI_ROW_HEIGHT + MULTI_ROW_GAP)
        );
        assert_eq!(hud_size(MAX_MULTI_ROWS), hud_size(MAX_MULTI_ROWS + 3));
    }

    #[test]
    fn bottom_center_places_hud_above_taskbar_and_clamps_on_small_displays() {
        let work = rect(-1920., 0., 1920., 1040.);
        let single = hud_size(1);
        let placed = bottom_center_bounds(work, single);
        assert_eq!(placed.center().x, work.center().x);
        assert_eq!(placed.bottom(), work.bottom() - px(BOTTOM_MARGIN));
        assert_eq!(placed.size, single);

        let tiny = rect(0., 0., 200., 80.);
        let clamped = bottom_center_bounds(tiny, hud_size(3));
        assert!(clamped.left() >= tiny.left());
        assert!(clamped.right() <= tiny.right());
        assert!(clamped.top() >= tiny.top());
        assert!(clamped.bottom() <= tiny.bottom());
    }

    #[test]
    fn slide_in_and_slide_out_curves_stay_monotonic_without_overshoot() {
        assert_eq!(entrance_at((0, 48), 0.), (0, 48));
        let mid_in = entrance_at((0, 48), 0.5);
        assert!(mid_in.1 > 0 && mid_in.1 < 24);
        assert_eq!(entrance_at((0, 48), 1.), (0, 0));

        assert_eq!(exit_at((0, 0), (0, 48), 0.), (0, 0));
        let mid_out = exit_at((0, 0), (0, 48), 0.5);
        assert!(mid_out.1 > 0 && mid_out.1 < 24);
        assert_eq!(exit_at((0, 0), (0, 48), 1.), (0, 48));
    }

    #[test]
    fn single_monitor_matches_hardware_flyout_geometry() {
        assert_eq!(hud_size(1), size(px(194.), px(49.)));
        assert_eq!(hud_size(2), size(px(276.), px(104.)));
    }

    #[test]
    fn hud_entries_reflect_queued_shortcut_steps_before_scan_finishes() {
        let mut panel = DisplayPanel::preview_panel();
        panel.displays[0].brightness_control = Some(std::sync::Arc::new(
            crate::displays::BrightnessControl::fixture(),
        ));
        panel.displays[1].brightness_control = Some(std::sync::Arc::new(
            crate::displays::BrightnessControl::fixture(),
        ));
        panel.displays[0].brightness = Some(70);
        panel.displays[1].brightness = Some(40);
        panel.queued_brightness = vec![5, 5];

        let entries = hud_entries(&panel);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].2, 80);
        assert_eq!(entries[1].2, 50);
    }
}
