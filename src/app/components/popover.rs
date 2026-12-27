//! Shared transient Acrylic chrome, elevation tokens, and VSync motion for all popovers.
use std::time::{Duration, Instant};

use anyhow::Result;
use fluent_gpui::{MaterialSurface, SystemMaterial};
use gpui::{
    AnyWindowHandle, App, Div, ElementId, Rgba, Stateful, Window, div, prelude::*, px, rgba,
};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, GWLP_WNDPROC, GetPropW, GetWindowLongPtrW, GetWindowRect,
    RemovePropW, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetPropW,
    SetWindowLongPtrW, SetWindowPos, WM_NCACTIVATE, WM_NCDESTROY, WNDPROC,
};
use windows::core::w;

use crate::app::native_window;
use crate::app::theme::{BODY_FONT, Theme};

pub(in crate::app) const OVERLAY_RADIUS: f32 = 8.;
pub(in crate::app) const CARD_RADIUS: f32 = 6.;
/// WinUI 3 `ControlFastAnimationDuration` (direct entrance/exit timing).
pub(in crate::app) const FLUENT_ENTRANCE_DURATION: Duration = Duration::from_millis(167);
pub(in crate::app) const FLUENT_EXIT_DURATION: Duration = Duration::from_millis(167);
const FRAME_FALLBACK_STEP: Duration = Duration::from_millis(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum PopoverBackdrop {
    /// Active interactive popup using native Windows 11 Desktop Acrylic (`DWMSBT_TRANSIENTWINDOW`).
    Acrylic,
    /// Non-activating overlay using native `DWMSBT_TRANSIENTWINDOW` kept active via `WM_NCACTIVATE`.
    InactiveAcrylic,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::app) struct PopoverTokens {
    pub divider: Rgba,
    pub card_bg: Rgba,
    pub card_border: Rgba,
    pub footer_bg: Rgba,
    pub badge_bg: Rgba,
}

impl PopoverTokens {
    pub(in crate::app) fn for_theme(light: bool) -> Self {
        if light {
            Self {
                divider: rgba(0x00000012),
                card_bg: rgba(0xffffffb8),
                card_border: rgba(0x0000000f),
                footer_bg: rgba(0x00000009),
                badge_bg: rgba(0x0000000c),
            }
        } else {
            Self {
                divider: rgba(0xffffff14),
                card_bg: rgba(0xffffff0b),
                card_border: rgba(0xffffff12),
                footer_bg: rgba(0x00000028),
                badge_bg: rgba(0xffffff12),
            }
        }
    }
}

pub(in crate::app) struct PopoverChrome {
    backdrop: PopoverBackdrop,
    synced: Option<(bool, MaterialSurface)>,
}

impl PopoverChrome {
    pub(in crate::app) fn new(backdrop: PopoverBackdrop) -> Self {
        Self {
            backdrop,
            synced: None,
        }
    }

    /// Re-check DWM backdrop and theme on next render (e.g. after system appearance changes).
    pub(in crate::app) fn invalidate(&mut self) {
        self.synced = None;
    }

    /// Synchronize native Windows 11 corner rounding, dark-mode title/border chrome, and Acrylic backdrop.
    pub(in crate::app) fn sync(&mut self, window: &Window, light: bool) -> MaterialSurface {
        if let Some((previous, surface)) = self.synced
            && previous == light
        {
            return surface;
        }
        if self.backdrop == PopoverBackdrop::InactiveAcrylic {
            install_active_nc_hook(window);
        }
        let surface = SystemMaterial::DesktopAcrylic.apply_surface(window, light);
        self.synced = Some((light, surface));
        if self.backdrop == PopoverBackdrop::InactiveAcrylic && surface.is_native() {
            notify_nc_active(window);
        }
        surface
    }
}

const ORIG_WNDPROC_PROP: windows::core::PCWSTR = w!("DisplayRigOrigWndProc");

unsafe extern "system" fn active_nc_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: `hwnd` is a live window with `ORIG_WNDPROC_PROP` installed on this UI thread.
    unsafe {
        let raw = GetPropW(hwnd, ORIG_WNDPROC_PROP).0 as usize;
        let orig: WNDPROC = if raw == 0 {
            None
        } else {
            Some(std::mem::transmute::<
                usize,
                unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
            >(raw))
        };
        if msg == WM_NCDESTROY {
            let _ = RemovePropW(hwnd, ORIG_WNDPROC_PROP);
            let current = GetWindowLongPtrW(hwnd, GWLP_WNDPROC) as usize;
            if raw != 0 && current == active_nc_wndproc as *const () as usize {
                let _ = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, raw as isize);
            }
            return CallWindowProcW(orig, hwnd, msg, wparam, lparam);
        }
        let wparam = if msg == WM_NCACTIVATE {
            WPARAM(1)
        } else {
            wparam
        };
        if orig.is_some() {
            CallWindowProcW(orig, hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

fn install_active_nc_hook(window: &Window) {
    let Ok(hwnd) = native_window(window) else {
        return;
    };
    // SAFETY: `hwnd` belongs to the live GPUI window on this UI thread.
    unsafe {
        if !GetPropW(hwnd, ORIG_WNDPROC_PROP).0.is_null() {
            return;
        }
        let prev = SetWindowLongPtrW(
            hwnd,
            GWLP_WNDPROC,
            active_nc_wndproc as *const () as usize as isize,
        );
        if prev != 0 && SetPropW(hwnd, ORIG_WNDPROC_PROP, Some(HANDLE(prev as *mut _))).is_err() {
            let _ = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, prev);
        }
    }
}

pub(in crate::app) fn notify_nc_active(window: &Window) {
    let Ok(hwnd) = native_window(window) else {
        return;
    };
    // SAFETY: `hwnd` belongs to the live GPUI window; forces active DWM backdrop state without activating focus.
    unsafe {
        let _ = SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(1)), Some(LPARAM(0)));
    }
}

pub(in crate::app) fn shell(
    id: impl Into<ElementId>,
    theme: Theme,
    surface: MaterialSurface,
) -> Stateful<Div> {
    div()
        .id(id)
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(OVERLAY_RADIUS))
        .border_1()
        .border_color(surface.flyout_stroke(theme.light))
        .bg(surface.background())
        .children(surface.grain())
        .font_family(BODY_FONT)
        .text_size(px(14.))
        .line_height(px(20.))
        .text_color(theme.text)
}

pub(in crate::app) fn card(tokens: PopoverTokens) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .rounded(px(CARD_RADIUS))
        .border_1()
        .border_color(tokens.card_border)
        .bg(tokens.card_bg)
}

pub(in crate::app) fn footer(height: f32, tokens: PopoverTokens) -> Div {
    div()
        .h(px(height))
        .flex_shrink_0()
        .flex()
        .items_center()
        .border_t_1()
        .border_color(tokens.divider)
        .bg(tokens.footer_bg)
}

pub(in crate::app) fn move_native_by(window: &Window, delta: (i32, i32)) -> Result<()> {
    if delta == (0, 0) {
        return Ok(());
    }
    let hwnd = native_window(window)?;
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

pub(in crate::app) async fn wait_for_frame(
    handle: AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) -> bool {
    let (tx, rx) = async_channel::bounded(1);
    let frame_tx = tx.clone();
    let queued = handle
        .update(cx, |_, window, _| {
            window.refresh();
            window.on_next_frame(move |_, _| {
                let _ = frame_tx.try_send(());
            });
        })
        .is_ok();
    if !queued {
        return false;
    }
    let timer = cx.background_executor().timer(FRAME_FALLBACK_STEP);
    cx.background_executor()
        .spawn(async move {
            timer.await;
            let _ = tx.try_send(());
        })
        .detach();
    let _ = rx.recv().await;
    true
}

/// Fluent direct entrance (`cubic-bezier(0, 0, 0, 1)`): snaps cleanly to rest without overshoot.
pub(in crate::app) fn fluent_decelerate(start: (i32, i32), progress: f32) -> (i32, i32) {
    let t = progress.clamp(0., 1.).cbrt();
    let remaining = (1. - t).powi(2) * (1. + 2. * t);
    (
        (start.0 as f32 * remaining).round() as i32,
        (start.1 as f32 * remaining).round() as i32,
    )
}

/// WinUI 3 direct exit (`cubic-bezier(1, 0, 1, 1)`): accelerates smoothly away.
pub(in crate::app) fn fluent_accelerate(
    start: (i32, i32),
    target: (i32, i32),
    progress: f32,
) -> (i32, i32) {
    let t = 1. - (1. - progress.clamp(0., 1.)).cbrt();
    let eased = t * t * (3. - 2. * t);
    (
        start.0 + ((target.0 - start.0) as f32 * eased).round() as i32,
        start.1 + ((target.1 - start.1) as f32 * eased).round() as i32,
    )
}

/// Short VSync-driven Fluent entrance glide for centered transient overlays.
/// Expects the window to already be shifted by `start_offset` before showing.
pub(in crate::app) fn animate_from_offset(
    handle: AnyWindowHandle,
    start_offset: (i32, i32),
    cx: &mut App,
) {
    if start_offset == (0, 0) || cx.reduce_motion() {
        return;
    }
    cx.spawn(async move |cx| {
        let mut current = start_offset;
        let started = Instant::now();
        loop {
            if !wait_for_frame(handle, cx).await {
                break;
            }
            let progress = started.elapsed().as_secs_f32() / FLUENT_ENTRANCE_DURATION.as_secs_f32();
            let next = fluent_decelerate(start_offset, progress);
            let delta = (next.0 - current.0, next.1 - current.1);
            let keep_going = handle
                .update(cx, |_, window, _| {
                    if move_native_by(window, delta).is_err() {
                        let _ = move_native_by(window, (-current.0, -current.1));
                        return false;
                    }
                    true
                })
                .unwrap_or(false);
            if !keep_going {
                break;
            }
            current = next;
            if progress >= 1. || next == (0, 0) {
                break;
            }
        }
    })
    .detach();
}
