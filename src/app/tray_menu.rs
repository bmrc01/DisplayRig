//! Native GPUI Acrylic context menu anchored to the system tray icon.
//!
//! Follows WinUIEx's `TrayIcon` flyout model: anchors against the tray icon's
//! bounding rect (excluding the icon itself so it never overlaps), activates
//! directly via `SetForegroundWindow`, dismisses on focus loss, and keeps the
//! host window warm briefly across consecutive right-clicks.
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use async_channel::Sender;
use gpui::{
    AnyWindowHandle, App, Bounds, Context, DisplayId, FocusHandle, FontWeight, KeyDownEvent,
    Pixels, Role, ScrollHandle, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle,
    WindowKind, WindowOptions, div, point, prelude::*, px, rgba, size,
};
use tray_icon::Rect;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOW, SetForegroundWindow, ShowWindow};

use crate::app::components::popover::{
    self, FLUENT_ENTRANCE_DURATION, PopoverBackdrop, PopoverChrome, PopoverTokens,
    fluent_decelerate, move_native_by, wait_for_frame,
};
use crate::app::theme::{ICON_CHECK, Theme, ThemeChoice, icon};
use crate::app::{Command, native_window};
use crate::displays;
use crate::profiles::{Profiles, layout_matches};

const WIDTH: f32 = 232.;
const ITEM_HEIGHT: f32 = 32.;
const ITEM_STRIDE: f32 = 36.; // 32px row + 2px top/bottom margin
const SECTION_HEADER_HEIGHT: f32 = 24.;
const DIVIDER_STRIDE: f32 = 5.; // 1px line + 2px top/bottom margin
const MENU_PADDING_Y: f32 = 4.;
const MAX_VISIBLE_PROFILES: usize = 7;
const MARGIN: f32 = 8.;
const TRAY_GAP: f32 = 4.;
const HIDDEN_TRAY_MENU_GRACE: Duration = Duration::from_secs(60);

const ICON_HOME: &str = "\u{e80f}";
const ICON_QUIT: &str = "\u{e711}";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct PlacementKey {
    anchor: (i32, i32, i32, i32),
    display: Option<u64>,
    bounds_bits: [u32; 4],
}

fn placement_key(anchor: Rect, display: Option<DisplayId>, bounds: Bounds<Pixels>) -> PlacementKey {
    PlacementKey {
        anchor: (
            anchor.position.x as i32,
            anchor.position.y as i32,
            anchor.size.width as i32,
            anchor.size.height as i32,
        ),
        display: display.map(u64::from),
        bounds_bits: [
            bounds.origin.x.as_f32().to_bits(),
            bounds.origin.y.as_f32().to_bits(),
            bounds.size.width.as_f32().to_bits(),
            bounds.size.height.as_f32().to_bits(),
        ],
    }
}

enum MenuEntry {
    Action {
        icon: &'static str,
        label: String,
        command: CommandKind,
    },
    Section(&'static str),
    Profile {
        name: String,
        in_use: bool,
        available: bool,
    },
    Empty(&'static str),
    Separator,
}

#[derive(Clone)]
enum CommandKind {
    OpenHome,
    PreviewProfile(String),
    Quit,
}

impl MenuEntry {
    fn is_enabled(&self) -> bool {
        matches!(
            self,
            Self::Action { .. }
                | Self::Profile {
                    available: true,
                    ..
                }
        )
    }

    fn command(&self) -> Option<CommandKind> {
        match self {
            Self::Action { command, .. } => Some(command.clone()),
            Self::Profile {
                name,
                available: true,
                ..
            } => Some(CommandKind::PreviewProfile(name.clone())),
            _ => None,
        }
    }

    fn height(&self) -> f32 {
        match self {
            Self::Action { .. } | Self::Profile { .. } | Self::Empty(_) => ITEM_STRIDE,
            Self::Section(_) => SECTION_HEADER_HEIGHT,
            Self::Separator => DIVIDER_STRIDE,
        }
    }
}

pub(in crate::app) struct TrayMenu {
    entries: Vec<MenuEntry>,
    cursor: Option<usize>,
    chrome: PopoverChrome,
    focus: FocusHandle,
    scroll: ScrollHandle,
    theme: ThemeChoice,
    send: Sender<Command>,
    visible: Rc<Cell<bool>>,
    entrance: (u64, (i32, i32)),
    eviction: Option<gpui::Task<()>>,
}

fn build_entries(
    profiles: Option<&Profiles>,
    state: Option<&displays::ProfileState>,
) -> Vec<MenuEntry> {
    let mut entries = vec![
        MenuEntry::Action {
            icon: ICON_HOME,
            label: "Open DisplayRig".into(),
            command: CommandKind::OpenHome,
        },
        MenuEntry::Separator,
        MenuEntry::Section("Profiles"),
    ];

    let loaded;
    let profiles = match profiles {
        Some(profiles) => Some(profiles),
        None => {
            loaded = Profiles::load().ok();
            loaded.as_ref()
        }
    };
    match profiles {
        Some(profiles) if !profiles.entries.is_empty() => {
            let queried;
            let state = match state {
                Some(state) => Some(state),
                None => {
                    queried = displays::profile_state().ok();
                    queried.as_ref()
                }
            };
            for (name, saved) in profiles.ordered() {
                let in_use = state
                    .as_ref()
                    .is_some_and(|state| layout_matches(saved, &state.active));
                let available = state.as_ref().is_none_or(|state| state.available(saved));
                entries.push(MenuEntry::Profile {
                    name: name.clone(),
                    in_use,
                    available,
                });
            }
        }
        Some(_) => entries.push(MenuEntry::Empty("No saved profiles")),
        None => entries.push(MenuEntry::Empty("Profiles unavailable")),
    }

    entries.push(MenuEntry::Separator);
    entries.push(MenuEntry::Action {
        icon: ICON_QUIT,
        label: "Quit".into(),
        command: CommandKind::Quit,
    });
    entries
}

fn menu_height(entries: &[MenuEntry]) -> Pixels {
    let mut profile_count = 0usize;
    let mut height = 2. * MENU_PADDING_Y + 2.;
    for entry in entries {
        if matches!(entry, MenuEntry::Profile { .. }) {
            profile_count += 1;
            if profile_count > MAX_VISIBLE_PROFILES {
                continue;
            }
        }
        height += entry.height();
    }
    px(height)
}

fn menu_placement(
    anchor: Rect,
    desired_height: Pixels,
    cx: &App,
) -> (Option<DisplayId>, Bounds<Pixels>, (i32, i32), f32) {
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
    // SAFETY: `rect` and `monitor_info` are initialized and valid for the calls.
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) };
    let valid = unsafe { GetMonitorInfoW(monitor, &mut monitor_info) }.as_bool();
    if !valid {
        return (
            None,
            Bounds::centered(None, size(px(WIDTH), desired_height), cx),
            (0, 0),
            1.0,
        );
    }
    let id = DisplayId::new(monitor.0 as u64);
    let Some(display) = cx.displays().into_iter().find(|display| display.id() == id) else {
        return (
            None,
            Bounds::centered(None, size(px(WIDTH), desired_height), cx),
            (0, 0),
            1.0,
        );
    };
    let physical_width = (monitor_info.rcMonitor.right - monitor_info.rcMonitor.left) as f32;
    let inv_scale = display.bounds().size.width.as_f32() / physical_width;
    let scale = if inv_scale > 0. { 1. / inv_scale } else { 1. };
    let icon_bounds = Bounds::new(
        point(
            px(rect.left as f32 * inv_scale),
            px(rect.top as f32 * inv_scale),
        ),
        size(
            px((rect.right - rect.left) as f32 * inv_scale),
            px((rect.bottom - rect.top) as f32 * inv_scale),
        ),
    );
    let monitor_bounds = display.bounds();
    let work = display.visible_bounds();
    let margin = px(MARGIN).min(work.size.width.min(work.size.height) / 4.);
    let gap = px(TRAY_GAP).min(margin);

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
        .min_by(|(_, (_, a)), (_, (_, b))| a.as_f32().total_cmp(&b.as_f32()))
        .map(|(index, _)| index)
        .unwrap_or(0);

    let (xm, ym) = match side {
        2 | 3 => (gap, margin),
        _ => (margin, gap),
    };
    let width = px(WIDTH).min(work.size.width - 2. * xm);
    let height = desired_height.min(work.size.height - 2. * ym);
    let slide = if cx.reduce_motion() {
        0
    } else {
        (25. * scale).round() as i32
    };

    // Anchor centered against the tray icon's rect with the icon excluded
    // (WinUIEx ExclusionRect / TrayBrightness alignment).
    let (x, y, offset) = match side {
        1 => (
            center.x - width / 2.,
            icon_bounds.bottom().max(work.top()) + gap,
            (0, -slide),
        ),
        2 => (
            icon_bounds.right().max(work.left()) + gap,
            center.y - height / 2.,
            (-slide, 0),
        ),
        3 => (
            icon_bounds.left().min(work.right()) - width - gap,
            center.y - height / 2.,
            (slide, 0),
        ),
        _ => (
            center.x - width / 2.,
            icon_bounds.top().min(work.bottom()) - height - gap,
            (0, slide),
        ),
    };
    let bounds = Bounds::new(
        point(
            x.clamp(work.left() + xm, work.right() - width - xm),
            y.clamp(work.top() + ym, work.bottom() - height - ym),
        ),
        size(width, height),
    );
    (Some(id), bounds, offset, scale)
}

#[expect(
    clippy::too_many_arguments,
    reason = "tray menu opening keeps snapshot, cache, and placement inputs explicit"
)]
pub(in crate::app) fn open(
    anchor: Rect,
    profiles: Option<&Profiles>,
    state: Option<&displays::ProfileState>,
    theme: ThemeChoice,
    send: Sender<Command>,
    cached: Option<(WindowHandle<TrayMenu>, PlacementKey)>,
    visible: Rc<Cell<bool>>,
    cx: &mut App,
) -> anyhow::Result<(WindowHandle<TrayMenu>, PlacementKey)> {
    let entries = build_entries(profiles, state);
    let desired_height = menu_height(&entries);
    let (display_id, bounds, offset, scale) = menu_placement(anchor, desired_height, cx);
    let key = placement_key(anchor, display_id, bounds);

    let (handle, created) = if let Some((handle, old_key)) = cached {
        if old_key == key && handle.update(cx, |_, _, _| ()).is_ok() {
            (handle, false)
        } else {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
            let entering = Bounds::new(
                point(
                    bounds.origin.x + px(offset.0 as f32 / scale),
                    bounds.origin.y + px(offset.1 as f32 / scale),
                ),
                bounds.size,
            );
            (
                create_window(entering, display_id, theme, send, visible.clone(), cx)?,
                true,
            )
        }
    } else {
        let entering = Bounds::new(
            point(
                bounds.origin.x + px(offset.0 as f32 / scale),
                bounds.origin.y + px(offset.1 as f32 / scale),
            ),
            bounds.size,
        );
        (
            create_window(entering, display_id, theme, send, visible.clone(), cx)?,
            true,
        )
    };

    let (generation, start_offset) =
        handle.update(cx, |menu, window, cx| -> anyhow::Result<_> {
            menu.entries = entries;
            menu.cursor = None;
            menu.scroll.set_offset(point(px(0.), px(0.)));
            if menu.theme != theme {
                menu.theme = theme;
                menu.chrome.invalidate();
            }
            menu.stop_entrance(window);
            if created || move_native_by(window, offset).is_ok() {
                menu.entrance.1 = offset;
            }
            show_and_focus_native(window)?;
            menu.kept_visible();
            menu.focus.focus(window, cx);
            cx.notify();
            Ok(menu.entrance)
        })??;
    if start_offset != (0, 0) {
        animate_entrance(handle, generation, start_offset, cx);
    }
    Ok((handle, key))
}

fn create_window(
    bounds: Bounds<Pixels>,
    display_id: Option<DisplayId>,
    theme: ThemeChoice,
    send: Sender<Command>,
    visible: Rc<Cell<bool>>,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<TrayMenu>> {
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind: WindowKind::PopUp,
            show: true,
            focus: false,
            display_id,
            window_background: WindowBackgroundAppearance::Transparent,
            is_resizable: false,
            is_minimizable: false,
            is_movable: false,
            ..Default::default()
        },
        |window, cx| {
            window.set_window_title("DisplayRig menu");
            popover::apply_dwm_corners(window);
            cx.new(|cx| {
                let focus = cx.focus_handle();
                cx.observe_window_appearance(window, |menu: &mut TrayMenu, _, cx| {
                    menu.chrome.invalidate();
                    cx.notify();
                })
                .detach();
                cx.observe_window_activation(window, |menu: &mut TrayMenu, window, cx| {
                    if !window.is_window_active() && menu.visible.get() {
                        let _ = menu.hide_and_retire(window, cx);
                    }
                })
                .detach();
                TrayMenu {
                    entries: Vec::new(),
                    cursor: None,
                    chrome: PopoverChrome::new(PopoverBackdrop::Acrylic),
                    focus,
                    scroll: ScrollHandle::new(),
                    theme,
                    send,
                    visible,
                    entrance: (0, (0, 0)),
                    eviction: None,
                }
            })
        },
    )
}

pub(in crate::app) fn hide(handle: WindowHandle<TrayMenu>, cx: &mut App) -> anyhow::Result<()> {
    handle.update(cx, |menu, window, cx| menu.hide_and_retire(window, cx))??;
    Ok(())
}

fn show_and_focus_native(window: &Window) -> anyhow::Result<()> {
    let hwnd = native_window(window)?;
    // SAFETY: `hwnd` belongs to the live GPUI window on this UI thread.
    // Call `SetForegroundWindow` directly (like WinUIEx) without GPUI's
    // synthetic Alt keypress so clicking anywhere outside cleanly dismisses.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(())
}

fn hide_native(window: &Window) -> anyhow::Result<()> {
    let hwnd = native_window(window)?;
    // SAFETY: `hwnd` belongs to the live GPUI window on this UI thread.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    Ok(())
}

fn animate_entrance(
    handle: WindowHandle<TrayMenu>,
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
            let next = fluent_decelerate(offset, progress);
            let keep_going = handle.update(cx, |menu, window, _| {
                if !menu.visible.get() || menu.entrance.0 != generation {
                    return false;
                }
                let (x, y) = menu.entrance.1;
                if move_native_by(window, (next.0 - x, next.1 - y)).is_err() {
                    menu.stop_entrance(window);
                    return false;
                }
                menu.entrance.1 = next;
                progress < 1. && next != (0, 0)
            });
            if !keep_going.unwrap_or(false) {
                break;
            }
        }
    })
    .detach();
}

impl TrayMenu {
    fn kept_visible(&mut self) {
        self.eviction.take();
        self.visible.set(true);
    }

    fn hide_and_retire(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        if !self.visible.replace(false) {
            return Ok(());
        }
        let result = hide_native(window);
        self.stop_entrance(window);

        let visible = self.visible.clone();
        let grace = cx.background_executor().timer(HIDDEN_TRAY_MENU_GRACE);
        self.eviction = Some(cx.spawn_in(window, async move |_, cx| {
            grace.await;
            let _ = cx.update(|window, _| {
                if !visible.get() {
                    window.remove_window();
                }
            });
        }));
        result
    }

    fn stop_entrance(&mut self, window: &Window) {
        self.entrance.0 = self.entrance.0.wrapping_add(1);
        let (x, y) = self.entrance.1;
        if move_native_by(window, (-x, -y)).is_ok() {
            self.entrance.1 = (0, 0);
        }
    }

    fn invoke(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visible.get() {
            return;
        }
        let Some(command) = self.entries.get(index).and_then(MenuEntry::command) else {
            return;
        };
        let _ = self.hide_and_retire(window, cx);
        let command = match command {
            CommandKind::OpenHome => Command::OpenHome,
            CommandKind::PreviewProfile(name) => Command::PreviewProfile(name),
            CommandKind::Quit => Command::Quit,
        };
        let _ = self.send.try_send(command);
    }

    fn next_enabled(&self, key: &str) -> Option<usize> {
        let len = self.entries.len();
        if len == 0 {
            return None;
        }
        match key {
            "home" => self.entries.iter().position(MenuEntry::is_enabled),
            "end" => self.entries.iter().rposition(MenuEntry::is_enabled),
            "down" => {
                let start = self.cursor.map_or(0, |index| (index + 1) % len);
                (0..len)
                    .map(|step| (start + step) % len)
                    .find(|&index| self.entries[index].is_enabled())
            }
            "up" => {
                let start = self.cursor.map_or(len - 1, |index| (index + len - 1) % len);
                (0..len)
                    .map(|step| (start + len - step) % len)
                    .find(|&index| self.entries[index].is_enabled())
            }
            _ => None,
        }
    }
}

impl Render for TrayMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::for_window(window, self.theme);
        self.chrome.sync(window, theme.light);
        let tokens = PopoverTokens::for_theme(theme.light);
        let surface = self.chrome.surface_color(theme.light);
        let (hover_bg, pressed_bg, disabled_text) = if theme.light {
            (rgba(0x00000009), rgba(0x00000006), rgba(0x0000005c))
        } else {
            (rgba(0xffffff0f), rgba(0xffffff0a), rgba(0xffffff5d))
        };

        popover::shell("tray-menu", theme, surface, tokens)
            .role(Role::Menu)
            .aria_label("DisplayRig")
            .track_focus(&self.focus)
            .py(px(MENU_PADDING_Y))
            .on_key_down(cx.listener(|menu, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        let _ = menu.hide_and_retire(window, cx);
                    }
                    "enter" | "space" if !event.is_held => {
                        if let Some(index) = menu.cursor {
                            menu.invoke(index, window, cx);
                        }
                    }
                    key => {
                        let Some(next) = menu.next_enabled(key) else {
                            return;
                        };
                        menu.cursor = Some(next);
                        menu.scroll.scroll_to_item(next);
                        cx.notify();
                    }
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .id("tray-menu-items")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(self.entries.iter().enumerate().map(|(index, entry)| {
                        let row = div().id(("tray-menu-row", index)).flex_shrink_0();
                        match entry {
                            MenuEntry::Separator => row
                                .h(px(1.))
                                .my(px(2.))
                                .bg(tokens.divider)
                                .into_any_element(),
                            MenuEntry::Section(title) => row
                                .h(px(SECTION_HEADER_HEIGHT))
                                .px(px(15.))
                                .flex()
                                .items_center()
                                .text_size(px(11.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.secondary)
                                .child(*title)
                                .into_any_element(),
                            MenuEntry::Empty(label) => row
                                .h(px(ITEM_HEIGHT))
                                .mx(px(4.))
                                .my(px(2.))
                                .px(px(11.))
                                .flex()
                                .items_center()
                                .text_color(disabled_text)
                                .child(div().w(px(28.)).flex_shrink_0())
                                .child(*label)
                                .into_any_element(),
                            MenuEntry::Action {
                                icon: glyph, label, ..
                            } => {
                                let selected = self.cursor == Some(index);
                                row.role(Role::MenuItem)
                                    .aria_label(label.clone())
                                    .h(px(ITEM_HEIGHT))
                                    .mx(px(4.))
                                    .my(px(2.))
                                    .px(px(11.))
                                    .rounded(px(4.))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .when(selected, |el| el.bg(hover_bg))
                                    .hover(move |el| el.bg(hover_bg))
                                    .active(move |el| el.bg(pressed_bg))
                                    .on_mouse_move(cx.listener(move |menu, _, _, cx| {
                                        if menu.cursor != Some(index) {
                                            menu.cursor = Some(index);
                                            cx.notify();
                                        }
                                    }))
                                    .on_click(cx.listener(move |menu, _, window, cx| {
                                        menu.invoke(index, window, cx);
                                    }))
                                    .child(
                                        div()
                                            .w(px(28.))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .text_color(theme.secondary)
                                            .child(icon(glyph, 15.)),
                                    )
                                    .child(div().min_w_0().truncate().child(label.clone()))
                                    .into_any_element()
                            }
                            MenuEntry::Profile {
                                name,
                                in_use,
                                available,
                            } => {
                                let selected = *available && self.cursor == Some(index);
                                let a11y = if !*available {
                                    format!("{name}, Disconnected")
                                } else if *in_use {
                                    format!("{name}, In use")
                                } else {
                                    name.clone()
                                };
                                row.role(Role::MenuItem)
                                    .aria_label(a11y)
                                    .h(px(ITEM_HEIGHT))
                                    .mx(px(4.))
                                    .my(px(2.))
                                    .px(px(11.))
                                    .rounded(px(4.))
                                    .flex()
                                    .items_center()
                                    .text_color(if *available {
                                        theme.text
                                    } else {
                                        disabled_text
                                    })
                                    .when(*available, |el| {
                                        el.cursor_pointer()
                                            .when(selected, |el| el.bg(hover_bg))
                                            .hover(move |el| el.bg(hover_bg))
                                            .active(move |el| el.bg(pressed_bg))
                                            .on_mouse_move(cx.listener(move |menu, _, _, cx| {
                                                if menu.cursor != Some(index) {
                                                    menu.cursor = Some(index);
                                                    cx.notify();
                                                }
                                            }))
                                            .on_click(cx.listener(move |menu, _, window, cx| {
                                                menu.invoke(index, window, cx);
                                            }))
                                    })
                                    .child(div().w(px(28.)).flex_shrink_0().when(*in_use, |slot| {
                                        slot.flex()
                                            .items_center()
                                            .text_color(if *available {
                                                theme.accent
                                            } else {
                                                disabled_text
                                            })
                                            .child(icon(ICON_CHECK, 14.))
                                    }))
                                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                                    .when(!*available, |el| {
                                        el.child(
                                            div()
                                                .ml_2()
                                                .flex_shrink_0()
                                                .text_size(px(11.))
                                                .text_color(disabled_text)
                                                .child("Disconnected"),
                                        )
                                    })
                                    .into_any_element()
                            }
                        }
                    })),
            )
    }
}
