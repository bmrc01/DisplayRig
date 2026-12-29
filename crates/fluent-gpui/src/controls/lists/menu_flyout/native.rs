use super::super::{Invoked, MenuFlyoutItem, RowsState, next_row};
use super::{
    MenuColumns, MenuIcons, measure_menu_size, menu_bounds_at_point, menu_bounds_for_target,
    menu_columns, menu_row, row_height, row_y_offset,
};
use crate::generated::control_resources::{FAST_MS, MENU_INSET, OVERLAY_CORNER_RADIUS};
use crate::primitives::flyout_placement::{
    FlyoutPlacementMode, MajorPlacement, PlacementResult, place_around_target, place_sub_menu,
};
use crate::primitives::motion::bezier;
use gpui::{
    AnyWindowHandle, App, Bounds, DisplayId, FocusHandle, IntoElement, KeyDownEvent, Pixels, Point,
    Role, ScrollHandle, SharedString, Subscription, Window, div, point, prelude::*, px, size,
};
use std::{
    cell::RefCell,
    future::Future,
    pin::Pin,
    rc::Rc,
    sync::{Arc, Mutex},
    task::{Context as TaskContext, Poll, Waker},
    time::{Duration, Instant},
};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmFlush, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, GWL_EXSTYLE, GWLP_HWNDPARENT, GWLP_WNDPROC, GetPropW,
    GetWindowLongPtrW, GetWindowRect, IsWindow, MA_NOACTIVATE, RemovePropW, SPI_GETMENUSHOWDELAY,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SetForegroundWindow, SetPropW,
    SetWindowLongPtrW, SetWindowPos, SystemParametersInfoW, WM_ACTIVATE, WM_CLOSE,
    WM_ENTERSIZEMOVE, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEWHEEL, WM_MOVE,
    WM_NCACTIVATE, WM_NCDESTROY, WM_NCLBUTTONDOWN, WM_NCRBUTTONDOWN, WM_PAINT, WM_RBUTTONDOWN,
    WM_SIZE, WNDPROC, WS_EX_NOACTIVATE,
};
use windows::core::{PCWSTR, w};

const FRAME_FALLBACK_STEP: Duration = Duration::from_millis(8);
const NATIVE_GLIDE_DIP: f32 = 20.;
const TRAY_EDGE_MARGIN_DIP: f32 = 8.;
const POPUP_ORIG_WNDPROC_PROP: PCWSTR = w!("FluentGpuiMenuPopupOrigWndProc");
const OWNER_ORIG_WNDPROC_PROP: PCWSTR = w!("FluentGpuiMenuOwnerOrigWndProc");

struct ActivePopup {
    parent_hwnd: Option<isize>,
    dismiss: FrameSignal,
    owner_state: Option<Rc<RefCell<RowsState>>>,
}

thread_local! {
    static ACTIVE_POPUP: RefCell<Option<ActivePopup>> = const { RefCell::new(None) };
}

fn dismiss_active_popup(mark_outside_click: bool) {
    let active = ACTIVE_POPUP.with(|cell| cell.borrow_mut().take());
    if let Some(active) = active {
        if mark_outside_click
            && let Some(owner_state) = active.owner_state
            && let Ok(mut st) = owner_state.try_borrow_mut()
        {
            st.native_dismissed_at = Some(Instant::now());
        }
        active.dismiss.notify();
    }
}

fn dismiss_active_for_owner(owner_hwnd: HWND, mark_outside_click: bool) {
    let matches = ACTIVE_POPUP.with(|cell| {
        cell.borrow()
            .as_ref()
            .is_some_and(|active| active.parent_hwnd == Some(owner_hwnd.0 as isize))
    });
    if matches {
        dismiss_active_popup(mark_outside_click);
    }
}

fn menu_show_delay() -> Duration {
    let mut ms: u32 = 400;
    // SAFETY: `SPI_GETMENUSHOWDELAY` writes a `u32` millisecond delay into `ms`.
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETMENUSHOWDELAY,
            0,
            Some((&mut ms as *mut u32).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    Duration::from_millis(u64::from(ms.min(500)))
}

unsafe extern "system" fn popup_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: `hwnd` is a live popup window with `POPUP_ORIG_WNDPROC_PROP` on this UI thread.
    unsafe {
        let raw = GetPropW(hwnd, POPUP_ORIG_WNDPROC_PROP).0 as usize;
        let orig: WNDPROC = if raw == 0 {
            None
        } else {
            Some(std::mem::transmute::<
                usize,
                unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
            >(raw))
        };
        if msg == WM_NCDESTROY {
            let _ = RemovePropW(hwnd, POPUP_ORIG_WNDPROC_PROP);
            let current = GetWindowLongPtrW(hwnd, GWLP_WNDPROC) as usize;
            if raw != 0 && current == popup_wndproc as *const () as usize {
                let _ = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, raw as isize);
            }
            return match orig {
                Some(_) => CallWindowProcW(orig, hwnd, msg, wparam, lparam),
                None => DefWindowProcW(hwnd, msg, wparam, lparam),
            };
        }
        // Keep the owner window active (preserving Mica / foreground tray root) when clicking items.
        if msg == WM_MOUSEACTIVATE {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        // Keep DWM Desktop Acrylic active on the non-activating popup.
        let wparam = if msg == WM_NCACTIVATE {
            WPARAM(1)
        } else {
            wparam
        };
        match orig {
            Some(_) => CallWindowProcW(orig, hwnd, msg, wparam, lparam),
            None => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

unsafe extern "system" fn owner_light_dismiss_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: `hwnd` is a live owner window with `OWNER_ORIG_WNDPROC_PROP` on this UI thread.
    unsafe {
        let raw = GetPropW(hwnd, OWNER_ORIG_WNDPROC_PROP).0 as usize;
        let orig: WNDPROC = if raw == 0 {
            None
        } else {
            Some(std::mem::transmute::<
                usize,
                unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
            >(raw))
        };
        if msg == WM_NCDESTROY {
            dismiss_active_for_owner(hwnd, false);
            let _ = RemovePropW(hwnd, OWNER_ORIG_WNDPROC_PROP);
            let current = GetWindowLongPtrW(hwnd, GWLP_WNDPROC) as usize;
            if raw != 0 && current == owner_light_dismiss_wndproc as *const () as usize {
                let _ = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, raw as isize);
            }
            return match orig {
                Some(_) => CallWindowProcW(orig, hwnd, msg, wparam, lparam),
                None => DefWindowProcW(hwnd, msg, wparam, lparam),
            };
        }
        match msg {
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_NCLBUTTONDOWN
            | WM_NCRBUTTONDOWN => dismiss_active_for_owner(hwnd, true),
            WM_ACTIVATE if (wparam.0 & 0xffff) == 0 => dismiss_active_for_owner(hwnd, false),
            WM_MOUSEWHEEL | WM_ENTERSIZEMOVE | WM_MOVE | WM_SIZE | WM_CLOSE => {
                dismiss_active_for_owner(hwnd, false);
            }
            _ => {}
        }
        match orig {
            Some(_) => CallWindowProcW(orig, hwnd, msg, wparam, lparam),
            None => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn install_wndproc(
    hwnd: HWND,
    prop: PCWSTR,
    proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
) {
    // SAFETY: `hwnd` belongs to a live GPUI window on this UI thread.
    unsafe {
        if !GetPropW(hwnd, prop).0.is_null() {
            return;
        }
        let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, proc as *const () as usize as isize);
        if prev != 0 && SetPropW(hwnd, prop, Some(HANDLE(prev as *mut _))).is_err() {
            let _ = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, prev);
        }
    }
}

fn configure_non_activating_popup(popup_hwnd: HWND, owner_hwnd: Option<HWND>) {
    install_wndproc(popup_hwnd, POPUP_ORIG_WNDPROC_PROP, popup_wndproc);
    // SAFETY: HWNDs belong to live GPUI windows on this UI thread.
    unsafe {
        if let Some(owner) = owner_hwnd {
            let _ = SetWindowLongPtrW(popup_hwnd, GWLP_HWNDPARENT, owner.0 as isize);
        }
        let ex_style = GetWindowLongPtrW(popup_hwnd, GWL_EXSTYLE);
        let _ = SetWindowLongPtrW(
            popup_hwnd,
            GWL_EXSTYLE,
            ex_style | WS_EX_NOACTIVATE.0 as isize,
        );
        let _ = SetWindowPos(
            popup_hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
    }
}

fn set_cloaked(hwnd: HWND, cloaked: bool) {
    let value: u32 = u32::from(cloaked);
    // SAFETY: `hwnd` is a live GPUI popup window; `DWMWA_CLOAK` expects a 4-byte `BOOL`.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            (&value as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

fn notify_nc_active(hwnd: HWND) {
    // SAFETY: `hwnd` is a live GPUI popup window; keeps Desktop Acrylic rendered in active state.
    unsafe {
        let _ = SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(1)), Some(LPARAM(0)));
    }
}

enum SessionHost {
    InWindow {
        parent_handle: AnyWindowHandle,
        trigger: FocusHandle,
        owner_state: Rc<RefCell<RowsState>>,
        invoked: Invoked,
    },
    Standalone {
        on_invoke: Rc<dyn Fn(usize, &mut App)>,
        on_close: Rc<dyn Fn(&mut App)>,
    },
}

struct CascadeLevel {
    window: gpui::WindowHandle<NativeMenuView>,
    hwnd: Option<isize>,
    parent_row_index: Option<usize>,
}

struct CascadeSession {
    host: SessionHost,
    icons: MenuIcons,
    light: bool,
    display_id: Option<DisplayId>,
    work_area: Bounds<Pixels>,
    levels: Vec<CascadeLevel>,
    active_depth: usize,
    dismiss_signal: FrameSignal,
    open_timer_gen: u64,
    close_timer_gen: u64,
    sub_open_gen: u64,
    finished: bool,
}

/// Handle to a standalone Desktop Acrylic `MenuFlyout` (for system tray or shell popups).
#[derive(Clone)]
pub struct StandaloneMenuHandle {
    session: Rc<RefCell<CascadeSession>>,
}

impl StandaloneMenuHandle {
    /// Dismisses the menu and any open cascading submenus.
    pub fn dismiss(&self, cx: &mut App) {
        dismiss_session(&self.session, None, false, cx);
    }

    /// Returns `true` while the standalone menu cascade is still open.
    pub fn is_open(&self) -> bool {
        !self.session.borrow().finished
    }
}

fn dismiss_session(
    session: &Rc<RefCell<CascadeSession>>,
    command: Option<usize>,
    restore: bool,
    cx: &mut App,
) {
    let (levels, dismiss_signal, deferred_action) = {
        let mut s = session.borrow_mut();
        if std::mem::replace(&mut s.finished, true) {
            return;
        }
        s.open_timer_gen = s.open_timer_gen.wrapping_add(1);
        s.close_timer_gen = s.close_timer_gen.wrapping_add(1);
        s.sub_open_gen = s.sub_open_gen.wrapping_add(1);
        let levels = std::mem::take(&mut s.levels);
        let dismiss_signal = s.dismiss_signal.clone();
        let deferred_action: Box<dyn FnOnce(&mut App)> = match &s.host {
            SessionHost::InWindow {
                parent_handle,
                trigger,
                owner_state,
                invoked,
            } => {
                if let Ok(mut st) = owner_state.try_borrow_mut() {
                    st.native_open = false;
                }
                let parent = *parent_handle;
                let trigger = trigger.clone();
                let invoked = invoked.clone();
                Box::new(move |cx| {
                    let _ = parent.update(cx, |_, parent, cx| {
                        if restore {
                            trigger.focus(parent, cx);
                        }
                        parent.refresh();
                        if let Some(id) = command {
                            invoked(id, parent, cx);
                        }
                    });
                })
            }
            SessionHost::Standalone {
                on_invoke,
                on_close,
            } => {
                let on_invoke = on_invoke.clone();
                let on_close = on_close.clone();
                Box::new(move |cx| {
                    on_close(cx);
                    if let Some(id) = command {
                        on_invoke(id, cx);
                    }
                })
            }
        };
        (levels, dismiss_signal, deferred_action)
    };
    clear_active_if_matches(&dismiss_signal);
    cx.defer(move |cx| {
        for level in levels.into_iter().rev() {
            let _ = level.window.update(cx, |_, window, _| {
                window.remove_window();
            });
        }
        deferred_action(cx);
    });
}

fn close_levels_from(session: &Rc<RefCell<CascadeSession>>, min_depth: usize, cx: &mut App) {
    let (removed, parent_to_clear) = {
        let mut s = session.borrow_mut();
        s.sub_open_gen = s.sub_open_gen.wrapping_add(1);
        if s.levels.len() <= min_depth {
            let parent_to_clear = min_depth
                .checked_sub(1)
                .and_then(|d| s.levels.get(d).map(|l| l.window));
            (Vec::new(), parent_to_clear)
        } else {
            let removed = s.levels.split_off(min_depth);
            s.active_depth = s.active_depth.min(min_depth.saturating_sub(1));
            let parent_to_clear = min_depth
                .checked_sub(1)
                .and_then(|d| s.levels.get(d).map(|l| l.window));
            (removed, parent_to_clear)
        }
    };
    if removed.is_empty() && parent_to_clear.is_none() {
        return;
    }
    cx.defer(move |cx| {
        if let Some(parent) = parent_to_clear {
            let _ = parent.update(cx, |view, _, cx| {
                if view.open_sub_row.take().is_some() {
                    cx.notify();
                }
            });
        }
        for level in removed.into_iter().rev() {
            let _ = level.window.update(cx, |_, window, _| {
                window.remove_window();
            });
        }
    });
}

fn glide_offset(bounds: Bounds<Pixels>, major: MajorPlacement, reduced: bool) -> (f32, f32) {
    if reduced {
        return (0., 0.);
    }
    let max_y = (f32::from(bounds.size.height) * 0.25).min(NATIVE_GLIDE_DIP);
    let max_x = (f32::from(bounds.size.width) * 0.25).min(NATIVE_GLIDE_DIP);
    match major {
        MajorPlacement::Top => (0., max_y),
        MajorPlacement::Bottom => (0., -max_y),
        MajorPlacement::Left => (max_x, 0.),
        MajorPlacement::Right => (-max_x, 0.),
        MajorPlacement::Full => (0., 0.),
    }
}

fn open_sub_menu(
    session: Rc<RefCell<CascadeSession>>,
    parent_depth: usize,
    row_index: usize,
    focus_first: bool,
    cx: &mut App,
) {
    let already_open_window = {
        let s = session.borrow();
        if s.finished {
            return;
        }
        s.levels
            .get(parent_depth + 1)
            .filter(|l| l.parent_row_index == Some(row_index))
            .map(|l| l.window)
    };
    if let Some(existing) = already_open_window {
        {
            let mut s = session.borrow_mut();
            s.close_timer_gen = s.close_timer_gen.wrapping_add(1);
            if focus_first {
                s.active_depth = parent_depth + 1;
            }
        }
        if focus_first {
            cx.defer(move |cx| {
                let _ = existing.update(cx, |view, _, cx| {
                    let first = view.items.iter().position(MenuFlyoutItem::enabled);
                    view.current = first;
                    if let Some(i) = first {
                        view.scroll.scroll_to_item(i);
                    }
                    cx.notify();
                });
            });
        }
        return;
    }

    let Some((parent_window, parent_hwnd, icons, light, display_id, work_area)) = ({
        let s = session.borrow();
        s.levels.get(parent_depth).map(|level| {
            (
                level.window,
                level.hwnd,
                s.icons.clone(),
                s.light,
                s.display_id,
                s.work_area,
            )
        })
    }) else {
        return;
    };

    close_levels_from(&session, parent_depth + 1, cx);
    let my_gen = {
        let mut s = session.borrow_mut();
        s.open_timer_gen = s.open_timer_gen.wrapping_add(1);
        s.close_timer_gen = s.close_timer_gen.wrapping_add(1);
        s.sub_open_gen = s.sub_open_gen.wrapping_add(1);
        s.sub_open_gen
    };

    let session_for_defer = session;
    cx.defer(move |cx| {
        if session_for_defer.borrow().finished
            || session_for_defer.borrow().sub_open_gen != my_gen
        {
            return;
        }
        let info = parent_window
            .update(cx, |view, window, cx| {
                let item = view.items.get(row_index)?;
                let sub_items = item.sub_menu_items()?.clone();
                let label = match item {
                    MenuFlyoutItem::SubMenu { label, .. } => label.clone(),
                    _ => return None,
                };
                view.open_sub_row = Some(row_index);
                cx.notify();
                let win_bounds = window.bounds();
                let y = win_bounds.origin.y
                    + px(row_y_offset(&view.items, row_index))
                    + view.scroll.offset().y;
                let h = px(row_height(item));
                let row_screen = Bounds::new(
                    point(win_bounds.origin.x, y),
                    size(win_bounds.size.width, h),
                );
                let desired = measure_menu_size(&sub_items, &icons, Some(window));
                let cols = menu_columns(&sub_items, &icons, Some(window));
                let placed = place_sub_menu(row_screen, desired, work_area);
                Some((label, sub_items, cols, placed))
            })
            .ok()
            .flatten();
        let Some((label, sub_items, cols, placed)) = info else {
            return;
        };
        let glide = glide_offset(placed.bounds, placed.major, cx.reduce_motion());
        let child_depth = parent_depth + 1;
        let session_for_view = session_for_defer.clone();
        let open_task = cx.open_window(
            gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(placed.bounds)),
                titlebar: None,
                kind: gpui::WindowKind::PopUp,
                show: true,
                focus: false,
                is_resizable: false,
                is_movable: false,
                is_minimizable: false,
                window_background: gpui::WindowBackgroundAppearance::Transparent,
                display_id,
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title(&rust_i18n::t!("fluent_desktop_acrylic_submenu"));
                let popup_hwnd = crate::material::native_hwnd(window);
                if let Some(hwnd) = popup_hwnd {
                    set_cloaked(hwnd, true);
                    configure_non_activating_popup(
                        hwnd,
                        parent_hwnd.map(|raw| HWND(raw as *mut _)),
                    );
                }
                let surface = crate::SystemMaterial::DesktopAcrylic.apply_surface(window, light);
                if let Some(hwnd) = popup_hwnd {
                    notify_nc_active(hwnd);
                }
                let initial_cursor = focus_first
                    .then(|| sub_items.iter().position(MenuFlyoutItem::enabled))
                    .flatten();
                cx.new(|cx| NativeMenuView {
                    depth: child_depth,
                    label,
                    items: sub_items,
                    cols,
                    icons,
                    light,
                    session: session_for_view,
                    current: initial_cursor,
                    open_sub_row: None,
                    surface,
                    scroll: ScrollHandle::new(),
                    focus: cx.focus_handle(),
                    standalone_root: false,
                    armed: false,
                    _key_sub: None,
                })
            },
        );
        cx.spawn(async move |cx| {
            let Ok(handle) = open_task.await else {
                return;
            };
            let accept = cx.update(|cx| {
                let mut s = session_for_defer.borrow_mut();
                if s.finished || s.sub_open_gen != my_gen || s.levels.len() != child_depth {
                    return false;
                }
                let hwnd = handle
                    .update(cx, |_, window, _| {
                        crate::material::native_hwnd(window).map(|h| h.0 as isize)
                    })
                    .ok()
                    .flatten();
                s.levels.push(CascadeLevel {
                    window: handle,
                    hwnd,
                    parent_row_index: Some(row_index),
                });
                if focus_first {
                    s.active_depth = child_depth;
                }
                true
            });
            if !accept {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
                return;
            }
            animate_native_open(handle, glide, false, cx).await;
        })
        .detach();
    });
}

fn handle_session_key(
    session: &Rc<RefCell<CascadeSession>>,
    key: &str,
    reverse_tab: bool,
    cx: &mut App,
) {
    let (active_depth, level_window, in_window_parent) = {
        let s = session.borrow();
        if s.finished {
            return;
        }
        let depth = s.active_depth.min(s.levels.len().saturating_sub(1));
        let Some(level) = s.levels.get(depth) else {
            return;
        };
        let parent = match &s.host {
            SessionHost::InWindow { parent_handle, .. } => Some(*parent_handle),
            SessionHost::Standalone { .. } => None,
        };
        (depth, level.window, parent)
    };

    match key {
        "escape" => {
            if active_depth > 0 {
                close_levels_from(session, active_depth, cx);
            } else {
                dismiss_session(session, None, true, cx);
            }
        }
        "left" => {
            if active_depth > 0 {
                close_levels_from(session, active_depth, cx);
            }
        }
        "tab" => {
            dismiss_session(session, None, true, cx);
            if let Some(owner) = in_window_parent {
                cx.defer(move |cx| {
                    let _ = owner.update(cx, |_, w, cx| {
                        if reverse_tab {
                            w.focus_prev(cx)
                        } else {
                            w.focus_next(cx)
                        }
                    });
                });
            }
        }
        "right" => {
            let sub_row = level_window
                .update(cx, |view, _, _| {
                    let idx = view.current?;
                    view.items.get(idx)?.sub_menu_items()?;
                    Some(idx)
                })
                .ok()
                .flatten();
            if let Some(row_idx) = sub_row {
                open_sub_menu(session.clone(), active_depth, row_idx, true, cx);
            }
        }
        "enter" | "space" => {
            let outcome = level_window
                .update(cx, |view, _, _| {
                    let idx = view.current?;
                    let item = view.items.get(idx)?;
                    if let Some(id) = item.command() {
                        Some((Some(id), None))
                    } else if item.sub_menu_items().is_some() {
                        Some((None, Some(idx)))
                    } else {
                        None
                    }
                })
                .ok()
                .flatten();
            match outcome {
                Some((Some(id), _)) => dismiss_session(session, Some(id), true, cx),
                Some((_, Some(row_idx))) => {
                    open_sub_menu(session.clone(), active_depth, row_idx, true, cx);
                }
                _ => {}
            }
        }
        _ => {
            let _ = level_window.update(cx, |view, _, cx| {
                let Some(next) = next_row(&view.items, view.current, key, true) else {
                    return;
                };
                view.current = Some(next);
                view.scroll.scroll_to_item(next);
                cx.notify();
            });
        }
    }
}

fn standalone_placement(
    anchor_physical_rect: (i32, i32, i32, i32),
    items: &[MenuFlyoutItem],
    icons: &MenuIcons,
    cx: &App,
) -> (Option<DisplayId>, Bounds<Pixels>, PlacementResult) {
    let desired = measure_menu_size(items, icons, None);
    let rect = RECT {
        left: anchor_physical_rect.0,
        top: anchor_physical_rect.1,
        right: anchor_physical_rect.2,
        bottom: anchor_physical_rect.3,
    };
    let mut monitor_info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `rect` and `monitor_info` are initialized and valid for the calls.
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) };
    let valid = unsafe { GetMonitorInfoW(monitor, &mut monitor_info) }.as_bool();
    let display = if valid {
        let id = DisplayId::new(monitor.0 as u64);
        cx.displays().into_iter().find(|d| d.id() == id)
    } else {
        None
    };
    let Some(display) = display else {
        let bounds = Bounds::centered(None, desired, cx);
        let work = cx
            .primary_display()
            .map(|d| d.visible_bounds())
            .unwrap_or(bounds);
        return (
            None,
            work,
            PlacementResult {
                bounds,
                major: crate::primitives::flyout_placement::MajorPlacement::Top,
            },
        );
    };
    let physical_width = (monitor_info.rcMonitor.right - monitor_info.rcMonitor.left) as f32;
    let inv_scale = if physical_width > 0. {
        f32::from(display.bounds().size.width) / physical_width
    } else {
        1.
    };
    let icon_bounds = Bounds::new(
        point(
            px(rect.left as f32 * inv_scale),
            px(rect.top as f32 * inv_scale),
        ),
        size(
            px(((rect.right - rect.left).max(1)) as f32 * inv_scale),
            px(((rect.bottom - rect.top).max(1)) as f32 * inv_scale),
        ),
    );
    let monitor_bounds = display.bounds();
    let work = display.visible_bounds();
    let center = icon_bounds.center();
    let edges = [
        (
            monitor_bounds.bottom() - work.bottom(),
            (monitor_bounds.bottom() - center.y).abs(),
        ),
        (
            work.top() - monitor_bounds.top(),
            (center.y - monitor_bounds.top()).abs(),
        ),
        (
            work.left() - monitor_bounds.left(),
            (center.x - monitor_bounds.left()).abs(),
        ),
        (
            monitor_bounds.right() - work.right(),
            (monitor_bounds.right() - center.x).abs(),
        ),
    ];
    let has_inset = edges.iter().any(|(inset, _)| *inset > px(0.));
    let side = edges
        .iter()
        .enumerate()
        .filter(|(_, (inset, _))| !has_inset || *inset > px(0.))
        .min_by(|(_, (_, a)), (_, (_, b))| f32::from(*a).total_cmp(&f32::from(*b)))
        .map(|(index, _)| index)
        .unwrap_or(0);

    let (mode, target, xm, ym) = match side {
        1 => (
            FlyoutPlacementMode::Bottom,
            Bounds::new(
                point(icon_bounds.origin.x, icon_bounds.origin.y.max(work.top())),
                size(
                    icon_bounds.size.width,
                    (icon_bounds.bottom().max(work.top()) - icon_bounds.origin.y.max(work.top()))
                        .max(px(0.)),
                ),
            ),
            px(TRAY_EDGE_MARGIN_DIP),
            px(0.),
        ),
        2 => (
            FlyoutPlacementMode::Right,
            Bounds::new(
                point(icon_bounds.origin.x.max(work.left()), icon_bounds.origin.y),
                size(
                    (icon_bounds.right().max(work.left()) - icon_bounds.origin.x.max(work.left()))
                        .max(px(0.)),
                    icon_bounds.size.height,
                ),
            ),
            px(0.),
            px(TRAY_EDGE_MARGIN_DIP),
        ),
        3 => (
            FlyoutPlacementMode::Left,
            Bounds::new(
                point(icon_bounds.left().min(work.right()), icon_bounds.origin.y),
                size(px(0.), icon_bounds.size.height),
            ),
            px(0.),
            px(TRAY_EDGE_MARGIN_DIP),
        ),
        _ => (
            FlyoutPlacementMode::Top,
            Bounds::new(
                point(icon_bounds.origin.x, icon_bounds.top().min(work.bottom())),
                size(icon_bounds.size.width, px(0.)),
            ),
            px(TRAY_EDGE_MARGIN_DIP),
            px(0.),
        ),
    };
    let container = Bounds::new(
        point(work.left() + xm, work.top() + ym),
        size(
            (work.size.width - xm * 2.).max(px(1.)),
            (work.size.height - ym * 2.).max(px(1.)),
        ),
    );
    let placed = place_around_target(mode, target, desired, container);
    (Some(display.id()), work, placed)
}

pub(super) fn open_standalone(
    label: SharedString,
    items: Rc<Vec<MenuFlyoutItem>>,
    anchor_physical_rect: (i32, i32, i32, i32),
    light: Option<bool>,
    on_invoke: Rc<dyn Fn(usize, &mut App)>,
    on_close: Rc<dyn Fn(&mut App)>,
    cx: &mut App,
) -> StandaloneMenuHandle {
    dismiss_active_popup(false);
    let icons = MenuIcons::default();
    let (display_id, work_area, placed) =
        standalone_placement(anchor_physical_rect, &items, &icons, cx);
    let cols = menu_columns(&items, &icons, None);
    let dismiss_signal = FrameSignal::default();
    ACTIVE_POPUP.with(|cell| {
        *cell.borrow_mut() = Some(ActivePopup {
            parent_hwnd: None,
            dismiss: dismiss_signal.clone(),
            owner_state: None,
        });
    });

    let session = Rc::new(RefCell::new(CascadeSession {
        host: SessionHost::Standalone {
            on_invoke,
            on_close,
        },
        icons: icons.clone(),
        light: light.unwrap_or(false),
        display_id,
        work_area,
        levels: Vec::new(),
        active_depth: 0,
        dismiss_signal: dismiss_signal.clone(),
        open_timer_gen: 0,
        close_timer_gen: 0,
        sub_open_gen: 0,
        finished: false,
    }));

    let glide = glide_offset(placed.bounds, placed.major, cx.reduce_motion());
    let session_for_view = session.clone();
    let session_for_task = session.clone();
    let open_task = cx.open_window(
        gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(placed.bounds)),
            titlebar: None,
            kind: gpui::WindowKind::PopUp,
            show: true,
            focus: false,
            is_resizable: false,
            is_movable: false,
            is_minimizable: false,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            display_id,
            ..Default::default()
        },
        move |window, cx| {
            window.set_window_title(&rust_i18n::t!("fluent_desktop_acrylic_tray_menu"));
            if let Some(hwnd) = crate::material::native_hwnd(window) {
                set_cloaked(hwnd, true);
            }
            let resolved_light = light.unwrap_or_else(|| {
                !matches!(
                    window.appearance(),
                    gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
                )
            });
            session_for_view.borrow_mut().light = resolved_light;
            let surface =
                crate::SystemMaterial::DesktopAcrylic.apply_surface(window, resolved_light);
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                cx.observe_window_activation(window, |view: &mut NativeMenuView, window, cx| {
                    if view.armed && !window.is_window_active() {
                        dismiss_session(&view.session, None, false, cx);
                    }
                })
                .detach();
                NativeMenuView {
                    depth: 0,
                    label,
                    items,
                    cols,
                    icons,
                    light: resolved_light,
                    session: session_for_view,
                    current: None,
                    open_sub_row: None,
                    surface,
                    scroll: ScrollHandle::new(),
                    focus,
                    standalone_root: true,
                    armed: false,
                    _key_sub: None,
                }
            })
        },
    );

    cx.spawn(async move |cx| {
        let Ok(handle) = open_task.await else {
            cx.update(|cx| dismiss_session(&session_for_task, None, false, cx));
            return;
        };
        let accepted = cx.update(|cx| {
            let mut s = session_for_task.borrow_mut();
            if s.finished {
                return false;
            }
            let hwnd = handle
                .update(cx, |_, window, _| {
                    crate::material::native_hwnd(window).map(|h| h.0 as isize)
                })
                .ok()
                .flatten();
            s.levels.push(CascadeLevel {
                window: handle,
                hwnd,
                parent_row_index: None,
            });
            true
        });
        if !accepted {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
            return;
        }
        let dismiss_session_ref = session_for_task.clone();
        let wait_dismiss = dismiss_signal.clone();
        cx.spawn(async move |cx| {
            wait_dismiss.await;
            cx.update(|cx| dismiss_session(&dismiss_session_ref, None, false, cx));
        })
        .detach();
        animate_native_open(handle, glide, true, cx).await;
    })
    .detach();

    StandaloneMenuHandle { session }
}

#[derive(Clone)]
pub(super) struct NativeMenuRequest {
    pub(super) icons: MenuIcons,
    pub(super) label: SharedString,
    pub(super) items: Rc<Vec<MenuFlyoutItem>>,
    pub(super) invoked: Invoked,
    pub(super) light: bool,
}

impl NativeMenuRequest {
    pub(super) fn open_at_point(
        &self,
        anchor: Point<Pixels>,
        keyboard: bool,
        trigger: FocusHandle,
        owner_state: Rc<RefCell<RowsState>>,
        parent: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !crate::material::native_materials_available() {
            return false;
        }
        let Some(parent_hwnd) = crate::material::native_hwnd(parent) else {
            return false;
        };
        let Some(display) = parent.display(cx) else {
            return false;
        };
        let origin = parent.bounds().origin + anchor;
        if !display.bounds().contains(&origin) {
            return false;
        }
        let work = display.visible_bounds();
        let placed = menu_bounds_at_point(&self.items, &self.icons, origin, work, Some(parent));
        let cols = menu_columns(&self.items, &self.icons, Some(parent));
        self.spawn_popup(
            placed,
            cols,
            display.id(),
            work,
            parent_hwnd,
            keyboard,
            trigger,
            owner_state,
            parent,
            cx,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "native popup placement needs explicit target geometry and focus ownership"
    )]
    pub(super) fn open_for_target(
        &self,
        placement: FlyoutPlacementMode,
        target: Bounds<Pixels>,
        keyboard: bool,
        trigger: FocusHandle,
        owner_state: Rc<RefCell<RowsState>>,
        parent: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !crate::material::native_materials_available() {
            return false;
        }
        let Some(parent_hwnd) = crate::material::native_hwnd(parent) else {
            return false;
        };
        let Some(display) = parent.display(cx) else {
            return false;
        };
        let screen_target = Bounds::new(parent.bounds().origin + target.origin, target.size);
        let center = screen_target.center();
        if !display.bounds().contains(&center) {
            return false;
        }
        let work = display.visible_bounds();
        let placed = menu_bounds_for_target(
            &self.items,
            &self.icons,
            placement,
            screen_target,
            work,
            Some(parent),
        );
        let cols = menu_columns(&self.items, &self.icons, Some(parent));
        self.spawn_popup(
            placed,
            cols,
            display.id(),
            work,
            parent_hwnd,
            keyboard,
            trigger,
            owner_state,
            parent,
            cx,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "windowed popup setup keeps placement, metrics, focus, and state explicit"
    )]
    fn spawn_popup(
        &self,
        placed: PlacementResult,
        cols: MenuColumns,
        display_id: DisplayId,
        work_area: Bounds<Pixels>,
        parent_hwnd: HWND,
        keyboard: bool,
        trigger: FocusHandle,
        owner_state: Rc<RefCell<RowsState>>,
        parent: &mut Window,
        cx: &mut App,
    ) -> bool {
        dismiss_active_popup(false);
        install_wndproc(
            parent_hwnd,
            OWNER_ORIG_WNDPROC_PROP,
            owner_light_dismiss_wndproc,
        );
        let parent_handle = parent.window_handle();
        let reduced = cx.reduce_motion();
        let dismiss_signal = FrameSignal::default();
        {
            let mut st = owner_state.borrow_mut();
            st.native_open = true;
            st.native_dismissed_at = None;
        }
        let parent_hwnd_raw = parent_hwnd.0 as isize;
        ACTIVE_POPUP.with(|cell| {
            *cell.borrow_mut() = Some(ActivePopup {
                parent_hwnd: Some(parent_hwnd_raw),
                dismiss: dismiss_signal.clone(),
                owner_state: Some(owner_state.clone()),
            });
        });

        let session = Rc::new(RefCell::new(CascadeSession {
            host: SessionHost::InWindow {
                parent_handle,
                trigger,
                owner_state,
                invoked: self.invoked.clone(),
            },
            icons: self.icons.clone(),
            light: self.light,
            display_id: Some(display_id),
            work_area,
            levels: Vec::new(),
            active_depth: 0,
            dismiss_signal: dismiss_signal.clone(),
            open_timer_gen: 0,
            close_timer_gen: 0,
            sub_open_gen: 0,
            finished: false,
        }));

        let glide = glide_offset(placed.bounds, placed.major, reduced);
        let label = self.label.clone();
        let items = self.items.clone();
        let icons = self.icons.clone();
        let light = self.light;
        let session_for_view = session.clone();
        let session_for_task = session;
        let open_task = cx.open_window(
            gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(placed.bounds)),
                titlebar: None,
                kind: gpui::WindowKind::PopUp,
                show: true,
                focus: false,
                is_resizable: false,
                is_movable: false,
                is_minimizable: false,
                window_background: gpui::WindowBackgroundAppearance::Transparent,
                display_id: Some(display_id),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title(&rust_i18n::t!("fluent_desktop_acrylic_menu"));
                let popup_hwnd = crate::material::native_hwnd(window);
                if let Some(hwnd) = popup_hwnd {
                    set_cloaked(hwnd, true);
                    configure_non_activating_popup(hwnd, Some(HWND(parent_hwnd_raw as *mut _)));
                }
                let surface = crate::SystemMaterial::DesktopAcrylic.apply_surface(window, light);
                if let Some(hwnd) = popup_hwnd {
                    notify_nc_active(hwnd);
                }
                let initial_cursor = keyboard
                    .then(|| items.iter().position(MenuFlyoutItem::enabled))
                    .flatten();
                cx.new(|cx| {
                    let key_session = session_for_view.clone();
                    let key_sub = cx.intercept_keystrokes(move |event, key_window, cx| {
                        if key_window.window_handle() != parent_handle {
                            return;
                        }
                        let key = event.keystroke.key.as_str();
                        let handled = matches!(
                            key,
                            "escape"
                                | "tab"
                                | "enter"
                                | "space"
                                | "up"
                                | "down"
                                | "left"
                                | "right"
                                | "home"
                                | "end"
                        );
                        if !handled {
                            return;
                        }
                        let reverse_tab = key == "tab" && event.keystroke.modifiers.shift;
                        let key_owned = key.to_owned();
                        let session = key_session.clone();
                        key_window.prevent_default();
                        cx.stop_propagation();
                        cx.defer(move |cx| {
                            handle_session_key(&session, &key_owned, reverse_tab, cx);
                        });
                    });
                    NativeMenuView {
                        depth: 0,
                        label,
                        items,
                        cols,
                        icons,
                        light,
                        session: session_for_view,
                        current: initial_cursor,
                        open_sub_row: None,
                        surface,
                        scroll: ScrollHandle::new(),
                        focus: cx.focus_handle(),
                        standalone_root: false,
                        armed: false,
                        _key_sub: Some(key_sub),
                    }
                })
            },
        );
        cx.spawn(async move |cx| {
            let Ok(handle) = open_task.await else {
                cx.update(|cx| dismiss_session(&session_for_task, None, false, cx));
                return;
            };
            let accepted = cx.update(|cx| {
                let mut s = session_for_task.borrow_mut();
                if s.finished {
                    return false;
                }
                let hwnd = handle
                    .update(cx, |_, window, _| {
                        crate::material::native_hwnd(window).map(|h| h.0 as isize)
                    })
                    .ok()
                    .flatten();
                s.levels.push(CascadeLevel {
                    window: handle,
                    hwnd,
                    parent_row_index: None,
                });
                true
            });
            if !accepted {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
                return;
            }
            let dismiss_session_ref = session_for_task.clone();
            let wait_dismiss = dismiss_signal.clone();
            cx.spawn(async move |cx| {
                wait_dismiss.await;
                cx.update(|cx| dismiss_session(&dismiss_session_ref, None, false, cx));
            })
            .detach();
            animate_native_open(handle, glide, false, cx).await;
        })
        .detach();
        true
    }
}

fn clear_active_if_matches(signal: &FrameSignal) {
    ACTIVE_POPUP.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(&active.dismiss.0, &signal.0))
        {
            *slot = None;
        }
    });
}

#[derive(Clone, Default)]
struct FrameSignal(Arc<Mutex<(bool, Option<Waker>)>>);

impl FrameSignal {
    fn notify(&self) {
        if let Ok(mut guard) = self.0.lock()
            && !guard.0
        {
            guard.0 = true;
            if let Some(waker) = guard.1.take() {
                waker.wake();
            }
        }
    }
}

impl Future for FrameSignal {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<()> {
        let Ok(mut guard) = self.0.lock() else {
            return Poll::Ready(());
        };
        if guard.0 {
            Poll::Ready(())
        } else {
            guard.1 = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

async fn wait_for_vsync(cx: &mut gpui::AsyncApp) {
    let ok = cx
        .background_executor()
        .spawn(async {
            // SAFETY: `DwmFlush` synchronizes with the next DWM composition cycle.
            unsafe { DwmFlush() }.is_ok()
        })
        .await;
    if !ok {
        cx.background_executor().timer(FRAME_FALLBACK_STEP).await;
    }
}

/// Moves the cloaked popup to its starting offset via `SetWindowPos` (avoiding `SetWindowPlacement`
/// work-area clamping near the taskbar), paints frame 0 while cloaked (no blank Acrylic flash),
/// uncloaks, optionally activates (for standalone tray root menus), and runs a VSync-locked
/// `SWP_NOSIZE` Fluent deceleration glide (`cubic-bezier(0, 0, 0, 1)`, 167 ms) into its resting rect.
async fn animate_native_open(
    handle: gpui::WindowHandle<NativeMenuView>,
    glide_dip: (f32, f32),
    activate_foreground: bool,
    cx: &mut gpui::AsyncApp,
) {
    let setup = handle
        .update(cx, |_, window, _| {
            let hwnd = crate::material::native_hwnd(window)?;
            let mut rect = RECT::default();
            // SAFETY: `hwnd` is the live popup window on the UI thread.
            unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
            let scale = window.scale_factor();
            let dx = (glide_dip.0 * scale).round() as i32;
            let dy = (glide_dip.1 * scale).round() as i32;
            Some((hwnd.0 as isize, rect.left, rect.top, dx, dy))
        })
        .ok()
        .flatten();
    let Some((hwnd_raw, final_x, final_y, dx, dy)) = setup else {
        return;
    };
    let hwnd = HWND(hwnd_raw as *mut _);
    let start_x = final_x + dx;
    let start_y = final_y + dy;
    // Position at start offset and paint frame 0 while cloaked so the very first visible DWM frame
    // emerges cleanly from the trigger/taskbar with full tint, grain, and text.
    // SAFETY: Live popup on UI thread outside any GPUI window borrow.
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return;
        }
        if dx != 0 || dy != 0 {
            let _ = SetWindowPos(
                hwnd,
                None,
                start_x,
                start_y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
        let _ = SendMessageW(hwnd, WM_PAINT, Some(WPARAM(0)), Some(LPARAM(0)));
        set_cloaked(hwnd, false);
        if activate_foreground {
            let _ = SetForegroundWindow(hwnd);
        }
    }
    if activate_foreground {
        let _ = handle.update(cx, |view, window, cx| {
            view.armed = true;
            view.focus.focus(window, cx);
        });
    }
    if dx == 0 && dy == 0 {
        return;
    }
    let started = Instant::now();
    let mut last = (start_x, start_y);
    loop {
        wait_for_vsync(cx).await;
        let elapsed_ms = started.elapsed().as_secs_f32() * 1000.;
        let t = (elapsed_ms / FAST_MS as f32).clamp(0., 1.);
        let eased = bezier(t, (0., 0.), (0., 1.));
        let target_x = start_x + ((final_x - start_x) as f32 * eased).round() as i32;
        let target_y = start_y + ((final_y - start_y) as f32 * eased).round() as i32;
        if (target_x, target_y) != last {
            // SAFETY: Moves the fixed-size popup on the UI thread without resizing or activating.
            let ok = unsafe {
                IsWindow(Some(hwnd)).as_bool()
                    && SetWindowPos(
                        hwnd,
                        None,
                        target_x,
                        target_y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
                    )
                    .is_ok()
            };
            if !ok {
                break;
            }
            last = (target_x, target_y);
        }
        if t >= 1. {
            break;
        }
    }
}

struct NativeMenuView {
    depth: usize,
    label: SharedString,
    items: Rc<Vec<MenuFlyoutItem>>,
    cols: MenuColumns,
    icons: MenuIcons,
    light: bool,
    session: Rc<RefCell<CascadeSession>>,
    current: Option<usize>,
    open_sub_row: Option<usize>,
    surface: crate::MaterialSurface,
    scroll: ScrollHandle,
    focus: FocusHandle,
    standalone_root: bool,
    armed: bool,
    _key_sub: Option<Subscription>,
}

impl NativeMenuView {
    fn on_row_hover(&mut self, index: usize, cx: &mut gpui::Context<Self>) {
        let cursor = self
            .items
            .get(index)
            .is_some_and(MenuFlyoutItem::enabled)
            .then_some(index);
        if self.current != cursor {
            self.current = cursor;
            cx.notify();
        }
        let is_sub = self
            .items
            .get(index)
            .is_some_and(|item| item.sub_menu_items().is_some());
        let depth = self.depth;
        let delay = menu_show_delay();

        enum HoverAction {
            None,
            ScheduleOpen(u64),
            ScheduleClose(u64),
        }

        let action = {
            let mut s = self.session.borrow_mut();
            if s.finished {
                return;
            }
            s.active_depth = depth;
            if is_sub {
                s.close_timer_gen = s.close_timer_gen.wrapping_add(1);
                let already_same = s
                    .levels
                    .get(depth + 1)
                    .is_some_and(|l| l.parent_row_index == Some(index));
                if already_same {
                    HoverAction::None
                } else {
                    s.open_timer_gen = s.open_timer_gen.wrapping_add(1);
                    HoverAction::ScheduleOpen(s.open_timer_gen)
                }
            } else {
                s.open_timer_gen = s.open_timer_gen.wrapping_add(1);
                if s.levels.len() > depth + 1 {
                    s.close_timer_gen = s.close_timer_gen.wrapping_add(1);
                    HoverAction::ScheduleClose(s.close_timer_gen)
                } else {
                    s.close_timer_gen = s.close_timer_gen.wrapping_add(1);
                    HoverAction::None
                }
            }
        };

        let session = self.session.clone();
        match action {
            HoverAction::None => {}
            HoverAction::ScheduleOpen(token) => {
                cx.spawn(async move |view, cx| {
                    if !delay.is_zero() {
                        cx.background_executor().timer(delay).await;
                    }
                    let should_open = cx.update(|cx| {
                        let s = session.borrow();
                        if s.finished || s.open_timer_gen != token {
                            return false;
                        }
                        view.read_with(cx, |v, _| v.current == Some(index))
                            .unwrap_or(false)
                    });
                    if should_open {
                        cx.update(|cx| open_sub_menu(session, depth, index, false, cx));
                    }
                })
                .detach();
            }
            HoverAction::ScheduleClose(token) => {
                cx.spawn(async move |_, cx| {
                    if !delay.is_zero() {
                        cx.background_executor().timer(delay).await;
                    }
                    cx.update(|cx| {
                        let should_close = {
                            let s = session.borrow();
                            !s.finished && s.close_timer_gen == token
                        };
                        if should_close {
                            close_levels_from(&session, depth + 1, cx);
                        }
                    });
                })
                .detach();
            }
        }
    }
}

impl Drop for NativeMenuView {
    fn drop(&mut self) {
        if self.depth != 0 {
            return;
        }
        if let Ok(mut s) = self.session.try_borrow_mut() {
            s.finished = true;
            clear_active_if_matches(&s.dismiss_signal);
            if let SessionHost::InWindow { owner_state, .. } = &s.host
                && let Ok(mut st) = owner_state.try_borrow_mut()
            {
                st.native_open = false;
            }
        }
    }
}

impl Render for NativeMenuView {
    fn render(&mut self, _window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let border = self.surface.flyout_stroke(self.light);
        let open_sub_row = self.open_sub_row;
        let rows = div()
            .id("menu-rows")
            .flex()
            .flex_col()
            .size_full()
            .py(px(MENU_INSET))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(self.items.iter().enumerate().map(|(index, item)| {
                let is_sub = item.sub_menu_items().is_some();
                menu_row(
                    item,
                    index,
                    &self.icons,
                    self.cols,
                    self.light,
                    self.current,
                    open_sub_row == Some(index),
                )
                .on_mouse_move(cx.listener(move |view, _, _, cx| {
                    view.on_row_hover(index, cx);
                }))
                .when_some(item.command(), |row, id| {
                    row.on_click(cx.listener(move |view, _, _, cx| {
                        dismiss_session(&view.session, Some(id), true, cx);
                    }))
                })
                .when(is_sub, |row| {
                    row.on_click(cx.listener(move |view, _, _, cx| {
                        open_sub_menu(view.session.clone(), view.depth, index, false, cx);
                    }))
                })
            }));

        div()
            .id("desktop-acrylic-menu")
            .role(Role::Menu)
            .aria_label(self.label.clone())
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .border_1()
            .border_color(border)
            .overflow_hidden()
            .rounded(px(OVERLAY_CORNER_RADIUS))
            .bg(self.surface.background())
            .children(self.surface.grain())
            .font_family("Segoe UI Variable Text")
            .when(self.standalone_root, |el| {
                el.track_focus(&self.focus).on_key_down(cx.listener(
                    |view, event: &KeyDownEvent, _, cx| {
                        let key = event.keystroke.key.as_str();
                        let handled = matches!(
                            key,
                            "escape"
                                | "tab"
                                | "enter"
                                | "space"
                                | "up"
                                | "down"
                                | "left"
                                | "right"
                                | "home"
                                | "end"
                        );
                        if !handled {
                            return;
                        }
                        let reverse_tab = key == "tab" && event.keystroke.modifiers.shift;
                        handle_session_key(&view.session, key, reverse_tab, cx);
                        cx.stop_propagation();
                    },
                ))
            })
            .child(rows)
    }
}
