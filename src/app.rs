use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::{
    Arc, LazyLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use crate::displays::{self, Display, Snapshot};
use crate::popover::{self, Popover};
use crate::profiles::{Layout, Profiles, layout_matches};
use crate::shortcuts::{Action as ShortcutAction, Hotkeys};
use crate::tray::{self, Command, show_error};
use crate::updates::Updates;
use anyhow::{Context as _, Result};
use gpui::{
    AnyWindowHandle, App, Bounds, Context, DisplayId, Div, ElementId, Entity, FocusHandle,
    FontWeight, GraphicalEnvironment, Image, ImageFormat, KeyBinding, Pixels, QuitMode, Role,
    ScrollDelta, SharedString, Size, Window, WindowBounds, WindowHandle, WindowId, WindowKind,
    WindowOptions, WindowingRequest, actions, canvas, div, img, prelude::*, px, size,
};
use raw_window_handle::RawWindowHandle;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsWindowVisible, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SetForegroundWindow, SetWindowPos,
};

mod brightness;
mod dropdown;
mod editor_view;
mod navigation;
#[cfg(test)]
mod performance;
mod welcome;
#[cfg(not(test))]
use crate::displays as switch_io;
#[cfg(test)]
use performance::switch_io;
pub(crate) mod power;
mod profile_confirmation;
mod profile_picker;
pub(crate) mod scrollbar;
mod shortcuts_view;
pub(crate) mod theme;
mod update_view;
use brightness::BrightnessUpdate;
use editor_view::Editor;
use navigation::{COMPACT_PANE_WIDTH, Page};
use profile_confirmation::{Confirmation, PopupStatus};
use scrollbar::Scrollbar;
use shortcuts_view::{ShortcutCapture, ShortcutTarget};
use theme::{
    BODY_FONT, ButtonStyle, Theme, ThemeChoice, WINDOW_BACKDROP, icon, page, section_title,
};

actions!(displayrig, [NextControl, PreviousControl]);
const CONFIRMATION: Duration = Duration::from_secs(15);
const PAGE_PADDING: f32 = 24.;
const BRIGHTNESS_SESSION: Duration = Duration::from_secs(2);
const RENDERER_IDLE_GRACE: Duration = Duration::from_secs(10);

static APP_ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../assets/displayrig.png").to_vec(),
    ))
});

pub(crate) fn run(first_run: bool) {
    gpui_platform::application()
        .with_windowing(WindowingRequest::Headless)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            fluent_gpui::bind_text_box_keys(cx);
            cx.bind_keys([
                KeyBinding::new("tab", NextControl, None),
                KeyBinding::new("shift-tab", PreviousControl, None),
            ]);
            let (send, commands) = async_channel::unbounded();
            let icon = match tray::create(send.clone()) {
                Ok(icon) => icon,
                Err(error) => {
                    show_error(&format!("Could not start DisplayRig.\n\n{error:#}"));
                    cx.quit();
                    return;
                }
            };
            let ui = Rc::new(RefCell::new(TrayUi {
                updates: Updates::start(cx),
                ..TrayUi::default()
            }));
            ui.borrow_mut().controls(cx).update(cx, |panel, _| {
                match Hotkeys::new(send.clone()) {
                    Ok(hotkeys) => panel.hotkeys = Some(hotkeys),
                    Err(error) => {
                        eprintln!("Could not start DisplayRig shortcuts: {error:#}");
                        panel.shortcut_service_error = Some(format!("{error:#}"));
                    }
                }
                panel.sync_shortcuts();
            });
            let on_close = Rc::clone(&ui);
            cx.on_window_closed(move |cx, closed| {
                let on_close = Rc::clone(&on_close);
                cx.defer(move |cx| {
                    let mut ui = on_close.borrow_mut();
                    if let Some(controls) = &ui.controls {
                        controls.update(cx, |panel, _| {
                            if panel
                                .brightness_drag
                                .as_ref()
                                .is_some_and(|(window, _)| *window == closed)
                            {
                                panel.brightness_drag = None;
                            }
                        });
                    }
                    if ui
                        .main_window
                        .is_some_and(|window| AnyWindowHandle::from(window).window_id() == closed)
                    {
                        ui.main_window = None;
                        if let Some(controls) = &ui.controls {
                            controls.update(cx, |panel, _| {
                                panel.editor = None;
                                panel.profile_name = None;
                                panel.close_requested = false;
                                panel.main_power_needed.store(false, Ordering::Relaxed);
                                panel.cancel_unused_power_refresh();
                                panel.navigation = Default::default();
                                panel.settings_icon = Default::default();
                                panel.home_scroll = Scrollbar::default();
                                panel.settings_scroll = Scrollbar::default();
                                panel.shortcuts_scroll = Scrollbar::default();

                                panel.shortcut_capture = None;
                            });
                        }
                    }
                    let closed_popover = ui
                        .popover
                        .is_some_and(|window| AnyWindowHandle::from(window).window_id() == closed);
                    let expired_popover = closed_popover && !ui.popover_visible.get();
                    if closed_popover {
                        ui.popover = None;
                        ui.popover_key = None;
                        ui.popover_visible.set(false);
                        if let Some(controls) = &ui.controls {
                            controls.update(cx, |panel, _| panel.tray_popover_hidden());
                        }
                    }
                    if ui
                        .picker
                        .is_some_and(|window| AnyWindowHandle::from(window).window_id() == closed)
                    {
                        ui.picker = None;
                    }
                    if ui
                        .confirmation
                        .is_some_and(|window| AnyWindowHandle::from(window).window_id() == closed)
                    {
                        ui.confirmation = None;
                        if let Some(controls) = &ui.controls {
                            controls.update(cx, |panel, cx| panel.cancel_popup(closed, cx));
                        }
                    }
                    if cx.windows().is_empty() {
                        if ui.quitting {
                            if let Some(panel) = &ui.controls {
                                panel.update(cx, Panel::quit_when_idle);
                            }
                        } else if expired_popover {
                            // The hidden popover already kept D3D warm for one grace period.
                            if cx.graphical_environment().is_some() {
                                cx.request_windowing(WindowingRequest::Headless).detach();
                            }
                        } else {
                            ui._renderer_idle =
                                Some(release_idle_renderer(RENDERER_IDLE_GRACE, cx));
                        }
                    }
                });
            })
            .detach();
            cx.spawn(async move |cx| {
                let _icon = icon;
                if first_run {
                    let awakened = cx
                        .update(|cx| {
                            cx.request_windowing(WindowingRequest::Windowed(
                                GraphicalEnvironment::detect(),
                            ))
                        })
                        .await;
                    let result = awakened.and_then(|_| cx.update(welcome::open));
                    if let Err(error) = result {
                        eprintln!("Could not open DisplayRig welcome window: {error:#}");
                        cx.update(|cx| {
                            if cx.windows().is_empty() {
                                cx.request_windowing(WindowingRequest::Headless).detach();
                            }
                        });
                    }
                }
                while let Ok(command) = commands.recv().await {
                    let command = match command {
                        Command::Shortcut(id, chord) => {
                            let Some(action) = cx.update(|cx| {
                                let ui = ui.borrow();
                                let panel = ui.controls.as_ref()?.read(cx);
                                if panel.is_recording_shortcut() || ui.quitting {
                                    return None;
                                }
                                panel.hotkeys.as_ref()?.pressed(id, chord)
                            }) else {
                                continue;
                            };
                            match action {
                                ShortcutAction::Decrease => Command::AdjustBrightness(-1),
                                ShortcutAction::Increase => Command::AdjustBrightness(1),
                                ShortcutAction::Picker => Command::ProfilePicker(chord),
                                ShortcutAction::Profile(name) => Command::DirectProfile(name),
                            }
                        }
                        command => command,
                    };
                    let result = async {
                        if matches!(command, Command::Popover(_)) {
                            cx.update(|cx| ui.borrow_mut().prepare_popover(cx));
                        }
                        if matches!(
                            command,
                            Command::Home
                                | Command::Popover(_)
                                | Command::Profile(_)
                                | Command::ProfilePicker(_)
                        ) && cx.update(|cx| cx.graphical_environment().is_none())
                        {
                            cx.update(|cx| {
                                cx.request_windowing(WindowingRequest::Windowed(
                                    GraphicalEnvironment::detect(),
                                ))
                            })
                            .await?;
                        }
                        cx.update(|cx| ui.borrow_mut().handle(command, &send, cx))
                    }
                    .await;
                    if let Err(error) = result {
                        show_error(&format!("Could not complete the tray action.\n\n{error:#}"));
                        cx.update(|cx| {
                            if cx.windows().is_empty() && cx.graphical_environment().is_some() {
                                cx.request_windowing(WindowingRequest::Headless).detach();
                            }
                        });
                    }
                }
            })
            .detach();
        });
}

fn release_idle_renderer(delay: Duration, cx: &mut App) -> gpui::Task<()> {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(delay).await;
        cx.update(|cx| {
            if cx.windows().is_empty() && cx.graphical_environment().is_some() {
                cx.request_windowing(WindowingRequest::Headless).detach();
            }
        });
    })
}

#[derive(Default)]
struct TrayUi {
    updates: Option<Entity<Updates>>,
    controls: Option<Entity<Panel>>,
    main_window: Option<WindowHandle<Panel>>,
    popover: Option<WindowHandle<Popover>>,
    popover_key: Option<popover::PlacementKey>,
    popover_visible: Rc<Cell<bool>>,
    picker: Option<WindowHandle<profile_picker::Picker>>,
    confirmation: Option<WindowHandle<Confirmation>>,
    // Reopening shortly after close reuses D3D; release it when the tray is idle.
    _renderer_idle: Option<gpui::Task<()>>,
    quitting: bool,
}

impl TrayUi {
    fn prepare_popover(&mut self, cx: &mut App) {
        if self.quitting || self.popover.is_some() {
            return;
        }
        let controls = self.controls(cx);
        controls.update(cx, Panel::prepare_tray_scan);
    }

    fn handle(
        &mut self,
        command: Command,
        send: &async_channel::Sender<Command>,
        cx: &mut App,
    ) -> Result<()> {
        if self.quitting {
            return Ok(());
        }
        match command {
            Command::Quit => {
                self.quitting = true;
                self.destroy_popover(cx);
                self.close_picker(cx);
                self.close_confirmation(cx);
                self.controls(cx).update(cx, |panel, _| {
                    panel.shortcut_capture = None;
                    panel.queued_profile = None;
                    panel.queued_brightness.clear();
                });
                if let Some(window) = self.main_window {
                    window.update(cx, |panel, window, cx| {
                        if panel.request_close(cx) {
                            window.remove_window();
                        }
                    })?;
                } else {
                    self.controls(cx).update(cx, Panel::quit_when_idle);
                }
            }
            Command::Popover(anchor) => {
                if self.popover_visible.get() {
                    self.close_popover(cx);
                } else {
                    let controls = self.controls(cx);
                    controls.update(cx, Panel::prepare_tray_scan);
                    let cached = self.popover.zip(self.popover_key.clone());
                    let (window, key) = popover::open(
                        anchor,
                        controls.clone(),
                        send.clone(),
                        cached,
                        self.popover_visible.clone(),
                        cx,
                    )?;
                    self.popover = Some(window);
                    self.popover_key = Some(key);
                }
            }
            Command::Home => {
                self.open_main(Page::Home, cx)?;
                self.close_popover(cx);
            }
            Command::Profile(name) => {
                let controls = self.controls(cx);
                let panel = controls.read(cx);
                if panel.switching || panel.popup_in_progress() {
                    self.close_picker(cx);
                    return Ok(());
                }
                let layout = Profiles::load()?
                    .entries
                    .remove(&name)
                    .with_context(|| format!("The profile {name:?} could not be found."))?;
                self.close_confirmation(cx);
                let confirmation = profile_confirmation::open(name, controls.clone(), cx)?;
                let id = AnyWindowHandle::from(confirmation).window_id();
                self.confirmation = Some(confirmation);
                self.close_popover(cx);
                self.close_picker(cx);
                controls.update(cx, |panel, cx| {
                    panel.apply_profile(layout, ApplyMode::Confirm(Some(id)), cx);
                });
            }
            Command::DirectProfile(name) => {
                let layout = Profiles::load()?
                    .entries
                    .remove(&name)
                    .with_context(|| format!("The profile {name:?} could not be found."))?;
                self.close_picker(cx);
                let headless = self.main_window.is_none();
                self.controls(cx).update(cx, |panel, cx| {
                    panel.apply_profile(
                        layout,
                        ApplyMode::Immediate {
                            show_errors: headless,
                        },
                        cx,
                    );
                });
            }
            Command::ProfilePicker(chord) => {
                let controls = self.controls(cx);
                let panel = controls.read(cx);
                if panel.switching || panel.popup_in_progress() {
                    return Ok(());
                }
                if let Some(window) = self.picker {
                    window.update(cx, |picker, _, cx| picker.advance(cx))?;
                } else {
                    let profiles = Profiles::load()?.entries;
                    let active = displays::current_layout().ok();
                    let theme = panel.theme_choice;
                    self.close_popover(cx);
                    self.picker = Some(profile_picker::open(
                        profiles,
                        active.as_ref(),
                        chord,
                        theme,
                        send.clone(),
                        cx,
                    )?);
                }
            }
            Command::AdjustBrightness(direction) => {
                let headless = self.main_window.is_none() && !self.popover_visible.get();
                self.controls(cx).update(cx, |panel, cx| {
                    panel.shortcut_brightness(direction, headless, cx)
                });
            }
            Command::ShortcutPreview(token, chord) => {
                self.controls(cx)
                    .update(cx, |panel, cx| panel.preview_shortcut(token, chord, cx));
            }
            Command::Shortcut(..) => unreachable!("Shortcut commands are resolved before dispatch"),
        }
        Ok(())
    }

    fn controls(&mut self, cx: &mut App) -> Entity<Panel> {
        let controls = self.controls.get_or_insert_with(|| {
            cx.new(|cx| {
                if let Some(updates) = &self.updates {
                    cx.observe(updates, |panel: &mut Panel, _, cx| {
                        if panel.page == Page::Settings {
                            cx.notify();
                        }
                    })
                    .detach();
                }
                let entity = cx.weak_entity();
                cx.observe_displays(move |_, cx| {
                    let _ = entity.update(cx, |panel: &mut Panel, cx| panel.request_refresh(cx));
                })
                .detach();
                Panel {
                    updates: self.updates.clone(),
                    theme_choice: ThemeChoice::load(),
                    profiles: Profiles::load().ok(),
                    ..Panel::default()
                }
            })
        });
        controls.clone()
    }

    fn open_main(&mut self, page: Page, cx: &mut App) -> Result<()> {
        self.close_popover(cx);
        if let Some(window) = self.main_window {
            return window.update(cx, |panel, window, cx| {
                panel.navigate(page, cx);
                show_hidden_window(native_window(window)?)?;
                window.activate_window();
                Ok(())
            })?;
        }
        let controls = self.controls(cx);
        controls.update(cx, |panel, cx| {
            panel.main_power_needed.store(true, Ordering::Relaxed);
            panel.navigate(page, cx);
            panel.request_refresh(cx);
        });
        self.main_window = Some(open_panel(controls, cx)?);
        Ok(())
    }

    fn close_popover(&mut self, cx: &mut App) {
        if let Some(window) = self.popover {
            let _ = popover::hide(window, cx);
        } else {
            self.popover_visible.set(false);
            if let Some(controls) = &self.controls {
                controls.update(cx, |panel, _| panel.tray_popover_hidden());
            }
        }
    }

    fn destroy_popover(&mut self, cx: &mut App) {
        self.close_popover(cx);
        if let Some(window) = self.popover.take() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        self.popover_key = None;
    }

    fn close_picker(&mut self, cx: &mut App) {
        if let Some(window) = self.picker.take() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }

    fn close_confirmation(&mut self, cx: &mut App) {
        if let Some(window) = self.confirmation.take() {
            let id = AnyWindowHandle::from(window).window_id();
            self.controls(cx)
                .update(cx, |panel, cx| panel.cancel_popup(id, cx));
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }
}

#[cfg(debug_assertions)]
pub(crate) fn preview_settings() {
    gpui_platform::application().run(|cx| {
        fluent_gpui::bind_text_box_keys(cx);
        let panel = cx.new(|_| Panel {
            page: Page::Settings,
            preview_mock: true,
            startup_enabled: Some(false),
            displays: displays::preview_displays(),
            ..Panel::default()
        });
        open_panel(panel, cx).expect("open settings preview");
    });
}

fn open_panel(panel: Entity<Panel>, cx: &mut App) -> Result<WindowHandle<Panel>> {
    let window = create_panel_window(panel, true, cx)?;
    window.update(cx, |_, window, _| -> Result<()> {
        show_hidden_window(native_window(window)?)?;
        window.activate_window();
        Ok(())
    })??;
    Ok(window)
}

fn create_panel_window(
    panel: Entity<Panel>,
    show: bool,
    cx: &mut App,
) -> Result<WindowHandle<Panel>> {
    let bounds = Bounds::centered(None, size(px(700. + COMPACT_PANE_WIDTH), px(670.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(fluent_gpui::TitleBar::window_options("DisplayRig")),
            window_background: WINDOW_BACKDROP,
            show,
            focus: show,
            window_min_size: Some(size(px(480. + COMPACT_PANE_WIDTH), px(460.))),
            ..Default::default()
        },
        |window, cx| {
            let on_close = panel.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                on_close.update(cx, Panel::request_close).unwrap_or(true)
            });
            panel.update(cx, |_panel, cx| {
                cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                    .detach();
                cx.observe_window_activation(window, |panel, window, cx| {
                    if !window.is_window_active() {
                        panel.brightness_drag = None;
                        panel.pause_shortcut_capture(cx);
                    }
                })
                .detach();
            });
            panel
        },
    )
}

fn native_window(window: &Window) -> Result<HWND> {
    let handle = raw_window_handle::HasWindowHandle::window_handle(window)
        .map_err(|error| anyhow::anyhow!("Could not get the DisplayRig window: {error}"))?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        anyhow::bail!("DisplayRig requires a Windows window.");
    };
    Ok(HWND(handle.hwnd.get() as _))
}

fn show_hidden_window(hwnd: HWND) -> Result<()> {
    // SAFETY: The HWND belongs to a live window on this UI thread. Its placement is already set.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .context("Could not show the DisplayRig window")?;
        }
    }
    Ok(())
}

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
        window_background: WINDOW_BACKDROP,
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

#[derive(Default)]
pub(crate) struct Panel {
    updates: Option<Entity<Updates>>,
    pub(crate) theme_choice: ThemeChoice,
    preview_mock: bool,
    page: Page,
    navigation: fluent_gpui::NavigationPaneState,
    settings_icon: fluent_gpui::SettingsIcon,
    home_scroll: Scrollbar,
    settings_scroll: Scrollbar,
    shortcuts_scroll: Scrollbar,
    hotkeys: Option<Hotkeys>,
    shortcut_capture: Option<ShortcutCapture>,
    shortcut_capture_token: u64,
    shortcut_service_error: Option<String>,
    shortcut_edit_error: Option<(ShortcutTarget, String)>,
    shortcut_registration_errors: BTreeMap<ShortcutAction, String>,
    startup_enabled: Option<bool>,
    startup_error: Option<String>,
    displays: Vec<Display>,
    profiles: Option<Profiles>,
    active: Option<Layout>,
    editor: Option<Editor>,
    profile_name: Option<(Entity<fluent_gpui::TextBox>, bool)>,
    pending: Option<PendingPreview>,
    profile_popup: Option<(WindowId, PopupStatus)>,
    switching: bool,
    close_requested: bool,
    brightness_drag: Option<(WindowId, String)>,
    brightness_updates: BTreeMap<String, BrightnessUpdate>,
    refresh_pending: bool,
    refresh_pending_power_only: bool,
    refresh_in_flight: bool,
    refresh_published: bool,
    snapshot_loaded: bool,
    power_controls_fresh: bool,
    power_refresh_needed: bool,
    tray_power_needed: Arc<AtomicBool>,
    main_power_needed: Arc<AtomicBool>,
    power_probe_paused: Arc<AtomicBool>,
    queued_profile: Option<(Layout, ApplyMode)>,
    queued_brightness: Vec<i32>,
    last_brightness_shortcut: Option<Instant>,
    quit_requested: bool,
    status: String,
    busy: bool,
    error: bool,
}

struct PendingPreview {
    preview: displays::Preview,
    deadline: Instant,
    focus: FocusHandle,
    focus_on_render: bool,
    popup: Option<WindowId>,
}

#[derive(Clone, Copy)]
enum ApplyMode {
    Confirm(Option<WindowId>),
    Immediate { show_errors: bool },
}

impl ApplyMode {
    fn run(self, layout: &Layout) -> Result<(Option<displays::Preview>, bool)> {
        let preview = switch_io::preview(layout)?;
        match (self, preview) {
            (Self::Immediate { .. }, Some(preview)) => {
                preview.commit()?;
                Ok((None, true))
            }
            (_, preview) => Ok((preview, false)),
        }
    }

    fn popup(self) -> Option<WindowId> {
        match self {
            Self::Confirm(popup) => popup,
            Self::Immediate { .. } => None,
        }
    }
}

impl PendingPreview {
    fn seconds_remaining(&self) -> u32 {
        self.deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f32()
            .ceil() as u32
    }
}

impl Panel {
    #[cfg(test)]
    pub(crate) fn set_preview_monitor_count(&mut self, count: usize) {
        assert!(self.preview_mock);
        self.displays = displays::preview_displays()
            .into_iter()
            .take(count)
            .collect();
    }

    #[cfg(any(test, debug_assertions))]
    pub(crate) fn preview_panel() -> Self {
        Self {
            preview_mock: true,
            displays: displays::preview_displays(),
            ..Self::default()
        }
    }

    pub(crate) fn tray_popover_hidden(&mut self) {
        self.tray_power_needed.store(false, Ordering::Relaxed);
        self.cancel_unused_power_refresh();
    }

    fn cancel_unused_power_refresh(&mut self) {
        if self.refresh_pending_power_only
            && !self.main_power_needed.load(Ordering::Relaxed)
            && !self.tray_power_needed.load(Ordering::Relaxed)
        {
            self.refresh_pending = false;
            self.refresh_pending_power_only = false;
        }
    }

    pub(crate) fn active_displays(&self) -> impl Iterator<Item = &Display> {
        self.displays.iter().filter(|display| display.active)
    }

    pub(crate) fn popover_message(&self) -> Option<&str> {
        if self.error {
            Some(&self.status)
        } else if self.active_displays().next().is_none() {
            Some(if self.busy {
                &self.status
            } else {
                "No active displays"
            })
        } else {
            None
        }
    }

    fn request_close(&mut self, cx: &mut Context<Self>) -> bool {
        self.shortcut_capture = None;
        if self.switching && !self.popup_in_progress() {
            self.close_requested = true;
            self.finish_preview(false, cx);
            false
        } else {
            true
        }
    }

    fn quit_when_idle(&mut self, cx: &mut Context<Self>) {
        self.quit_requested = true;
        if self.switching {
            self.finish_preview(false, cx);
        } else {
            cx.quit();
        }
    }

    fn prepare_tray_scan(&mut self, cx: &mut Context<Self>) {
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

    fn request_refresh(&mut self, cx: &mut Context<Self>) {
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

    fn request_power_refresh(&mut self, cx: &mut Context<Self>) {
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

    fn work<T: Send + 'static>(
        &mut self,
        message: &str,
        job: impl FnOnce() -> Result<T> + Send + 'static,
        complete: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.begin_work(message, cx) {
            return;
        }
        let worker = cx.background_executor().spawn(async move { job() });
        cx.spawn(async move |panel, cx| {
            let result = worker.await;
            let _ = panel.update(cx, |panel, cx| {
                panel.finish_work(result, complete, cx);
            });
        })
        .detach();
    }

    fn begin_work(&mut self, message: &str, cx: &mut Context<Self>) -> bool {
        if self.busy {
            return false;
        }
        self.busy = true;
        self.error = false;
        self.status = message.into();
        cx.notify();
        true
    }

    fn finish_work<T>(
        &mut self,
        result: Result<T>,
        complete: impl FnOnce(&mut Self, T, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        match result {
            Ok(value) => {
                self.status.clear();
                complete(self, value, cx);
            }
            Err(error) => self.report_error(error),
        }
        cx.notify();
        self.start_pending_work(cx);
    }

    fn start_pending_work(&mut self, cx: &mut Context<Self>) {
        if self.quit_requested && !self.switching {
            cx.quit();
            return;
        }
        if self.busy || self.switching || self.brightness_in_flight() {
            return;
        }
        if let Some((layout, mode)) = self.queued_profile.take() {
            self.apply_profile(layout, mode, cx);
        } else if self.refresh_pending && !self.refresh_in_flight {
            self.refresh_pending = false;
            if std::mem::take(&mut self.refresh_pending_power_only) {
                self.refresh_with_busy(cx, false, true);
            } else {
                self.refresh(cx);
            }
        } else if !self.queued_brightness.is_empty() {
            let steps = std::mem::take(&mut self.queued_brightness);
            self.step_all_brightness(&steps, cx);
        }
    }

    fn report_error(&mut self, error: anyhow::Error) {
        self.error = true;
        self.status = format!("{error:#}");
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh_with_busy(cx, true, false);
    }

    fn refresh_with_busy(&mut self, cx: &mut Context<Self>, show_busy: bool, power_only: bool) {
        if self.refresh_in_flight
            || (show_busy && !self.begin_work("Reading displays.", cx))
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
                        panel.status = "Checking monitor power controls.".into();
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
                        panel.report_error(anyhow::anyhow!("The display scan worker stopped."));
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

    fn update_displays(&mut self, snapshot: Result<Snapshot>) {
        self.brightness_updates.clear();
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
            }
            Err(error) => {
                self.displays.clear();
                self.active = None;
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

    fn apply(&mut self, layout: Layout, cx: &mut Context<Self>) {
        self.apply_profile(layout, ApplyMode::Confirm(None), cx);
    }

    fn apply_profile(&mut self, layout: Layout, mode: ApplyMode, cx: &mut Context<Self>) {
        let popup = mode.popup();
        if self.switching
            || (self.popup_in_progress() && self.popup_id() != popup)
            || popup.is_some_and(|id| self.popup_id() != Some(id))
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
        self.work(
            "Applying profile…",
            move || Ok(mode.run(&layout)),
            move |panel, result, cx| match result {
                Ok((Some(preview), _)) => panel.start_confirmation(preview, popup, cx),
                Ok((None, true)) => panel.refresh_completed_profile("Profile applied.", cx),
                Ok((None, false)) => {
                    panel.finish_profile_noop(popup);
                }
                Err(error) => {
                    panel.report_error(error);
                    panel.finish_popup(popup, Some(panel.status.clone()));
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

    fn start_confirmation(
        &mut self,
        preview: displays::Preview,
        popup: Option<WindowId>,
        cx: &mut Context<Self>,
    ) {
        self.active = Some(preview.layout.clone());
        self.pending = Some(PendingPreview {
            preview,
            deadline: Instant::now() + CONFIRMATION,
            focus: cx.focus_handle(),
            focus_on_render: true,
            popup,
        });
        if self.close_requested
            || self.quit_requested
            || popup.is_some_and(|id| self.popup_id() != Some(id))
        {
            self.finish_preview(false, cx);
            return;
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

    fn finish_profile_noop(&mut self, popup: Option<WindowId>) {
        self.switching = false;
        self.finish_popup(popup, None);
    }

    fn finish_preview(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some(PendingPreview {
            preview,
            deadline,
            popup,
            ..
        }) = self.pending.take()
        else {
            return;
        };
        let keep = keep && Instant::now() < deadline;
        let progress = if keep {
            "Keeping changes…"
        } else {
            "Restoring previous layout…"
        };
        if let Some((id, status)) = &mut self.profile_popup
            && Some(*id) == popup
        {
            *status = PopupStatus::Working(progress);
        }
        self.work(
            progress,
            move || {
                let result = if keep {
                    preview.commit()
                } else {
                    preview.restore().map_err(|error| {
                        error.context("Could not restore the previous display settings")
                    })
                };
                // Keep the old refresh and error ordering on failure.
                Ok(result.map_err(|error| (error, switch_io::scan())))
            },
            move |panel, result, cx| match result {
                Err((error, snapshot)) => {
                    panel.switching = false;
                    panel.update_displays(snapshot);
                    panel.report_error(error);
                    panel.finish_popup(popup, Some(panel.status.clone()));
                }
                Ok(()) => {
                    panel.finish_popup(popup, None);
                    let message = if keep {
                        "Changes kept."
                    } else {
                        "Previous layout restored."
                    };
                    panel.refresh_completed_profile(message, cx);
                }
            },
            cx,
        );
    }

    fn refresh_completed_profile(&mut self, message: &'static str, cx: &mut Context<Self>) {
        // The topology change is already committed or restored. Publish that
        // success now, but keep display writes serialized until fresh controls arrive.
        self.work(
            message,
            || Ok(switch_io::scan()),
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

    fn popup_id(&self) -> Option<WindowId> {
        self.profile_popup.as_ref().map(|(id, _)| *id)
    }

    fn popup_in_progress(&self) -> bool {
        matches!(self.profile_popup, Some((_, PopupStatus::Working(_))))
    }

    fn finish_popup(&mut self, popup: Option<WindowId>, error: Option<String>) {
        if let Some(id) = popup
            && self.popup_id() == Some(id)
        {
            self.profile_popup = error.map(|error| (id, PopupStatus::Failed(error)));
        }
    }

    fn cancel_popup(&mut self, id: WindowId, cx: &mut Context<Self>) {
        if self.popup_id() != Some(id) {
            return;
        }
        self.profile_popup = None;
        if self
            .queued_profile
            .as_ref()
            .is_some_and(|(_, mode)| mode.popup() == Some(id))
        {
            self.queued_profile = None;
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.popup == Some(id))
        {
            self.finish_preview(false, cx);
        }
        cx.notify();
    }

    fn main_preview(&self) -> Option<&PendingPreview> {
        self.pending
            .as_ref()
            .filter(|pending| pending.popup.is_none())
    }

    fn refresh_after_switch(&mut self, cx: &mut Context<Self>) {
        let message = std::mem::take(&mut self.status);
        self.work(
            "Reading displays…",
            || Ok(switch_io::scan()),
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

    pub(crate) fn brightness_control(
        &self,
        display: &Display,
        level: u32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let (slider, shown) = self.brightness_slider(display, level, theme, cx);
        div()
            .flex()
            .flex_1()
            .items_center()
            .gap_3()
            .child(slider)
            .child(
                theme
                    .muted()
                    .w(px(36.))
                    .text_right()
                    .child(format!("{shown}%")),
            )
    }

    fn brightness_slider(
        &self,
        display: &Display,
        level: u32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> (Div, u32) {
        let shown = self.brightness_level(&display.id).unwrap_or(level);
        let enabled = !self.busy && !self.switching;
        let weak = cx.entity().downgrade();
        let drag_owner = weak.clone();
        let id = display.id.clone();
        let drag_id = id.clone();
        let wheel_id = id.clone();
        let slider = fluent_gpui::Slider::new(
            (ElementId::from(id.clone()), "slider"),
            format!("{} brightness", display.name),
        )
        .value(shown as f32)
        .keyboard_step(5.)
        .fill_width()
        .enabled(enabled)
        .light_theme(theme.light)
        .with_accent(theme.accent)
        .on_changed(move |value, _, cx| {
            let _ = weak.update(cx, |panel, cx| {
                panel.brightness(&id, value.round() as u32, cx)
            });
        })
        .on_drag_changed(move |dragging, window, cx| {
            let _ = drag_owner.update(cx, |panel, _| {
                panel.brightness_drag =
                    dragging.then(|| (window.window_handle().window_id(), drag_id.clone()));
            });
        });
        let track = div().min_w_0().flex_1().child(slider).when(enabled, |el| {
            el.on_scroll(cx.listener(move |panel, event: &gpui::ScrollEvent, _, cx| {
                let steps = match event.delta {
                    ScrollDelta::Lines(delta) if delta.y != 0. => delta.y.signum() as i32 * 5,
                    ScrollDelta::Pixels(delta) if delta.y != px(0.) => {
                        let pixels = delta.y.as_f32();
                        pixels.signum() as i32 * (pixels.abs() / 8.).round().max(1.) as i32
                    }
                    _ => return,
                };
                cx.stop_propagation();
                panel.step_brightness(&wheel_id, steps, cx);
            }))
        });
        (track, shown)
    }

    fn display_row(&self, display: &Display, theme: Theme, wide: bool, cx: &Context<Self>) -> Div {
        let mut row = fluent_gpui::SettingsCard::new(
            SharedString::from(format!("brightness-card-{}", display.id)),
            display.name.clone(),
        )
        .header_icon(icon("\u{e7f4}", 20.))
        .light_theme(theme.light);
        let ready = self.power_ready();
        let id = display.id.clone();
        let power = popover::monitor_off_button(
            SharedString::from(format!("home-monitor-off-{id}")),
            theme,
            ready,
            popover::monitor_off_label(display, ready),
            cx.listener(move |panel, _, _, cx| panel.power_off(Some(id.clone()), cx)),
        );
        let mut control = div().flex().items_center().justify_end().gap_2();
        if let Some(level) = display.brightness {
            control = control.child(self.brightness_control(display, level, theme, cx));
        } else {
            row = row.description("Brightness unavailable");
        }
        control = control.child(power);
        if wide {
            row = row.content(control.w(px(300.)));
        } else {
            row = row
                .content_alignment(fluent_gpui::SettingsContentAlignment::Vertical)
                .content(control.w_full());
        }
        theme.control_card(row)
    }

    fn home(&self, theme: Theme, content_width: f32, cx: &Context<Self>) -> Div {
        let enabled = !self.busy && !self.switching;
        let wide = content_width >= 610.;
        let custom = self
            .active
            .as_ref()
            .zip(self.profiles.as_ref())
            .is_some_and(|(current, profiles)| {
                !profiles
                    .entries
                    .values()
                    .any(|saved| layout_matches(saved, current))
            });
        page("Display settings")
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_title("Brightness"))
                    .child(
                        theme
                            .styled_button(
                                "refresh",
                                ButtonStyle::Subtle,
                                enabled,
                                cx.listener(|panel, _, _, cx| panel.request_refresh(cx)),
                            )
                            .icon(icon("\u{e72c}", 14.))
                            .label("Refresh"),
                    ),
            )
            .when(
                !self.busy && !self.displays.iter().any(|display| display.active),
                |el| {
                    el.child(theme.control_card(theme.control_row(
                        icon("\u{e7f4}", 20.),
                        "No active displays found",
                        None,
                    )))
                },
            )
            .children(
                self.displays
                    .iter()
                    .filter(|display| display.active)
                    .map(|display| self.display_row(display, theme, wide, cx)),
            )
            .child(
                div()
                    .mt_6()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().child(section_title("Profiles")).when(custom, |el| {
                        el.child(theme.muted().child("Custom layout in use"))
                    }))
                    .child(
                        theme
                            .styled_button(
                                "new-profile",
                                ButtonStyle::Accent,
                                enabled && self.active.is_some() && self.profiles.is_some(),
                                cx.listener(|panel, _, _, cx| panel.open_editor(None, cx)),
                            )
                            .icon(icon("\u{e710}", 14.))
                            .label("New profile"),
                    ),
            )
            .when(
                self.profiles
                    .as_ref()
                    .is_some_and(|profiles| profiles.entries.is_empty()),
                |el| {
                    el.child(theme.control_card(theme.control_row(
                        icon("\u{e8a5}", 20.),
                        "No saved profiles",
                        Some("Create a profile to save a display layout.".into()),
                    )))
                },
            )
            .children(
                self.profiles
                    .iter()
                    .flat_map(|profiles| {
                        profiles.entries.iter().map(|(name, saved)| {
                            (name, saved, profiles.shortcuts.profiles.get(name))
                        })
                    })
                    .map(|(name, saved, chord)| {
                        let active = self
                            .active
                            .as_ref()
                            .is_some_and(|current| layout_matches(saved, current));
                        let id = ElementId::from(SharedString::from(name.clone()));
                        let edit_name = name.clone();
                        let apply_layout = saved.clone();
                        let subtitle = match (active, chord) {
                            (true, Some(chord)) => Some(format!("In use · {chord}").into()),
                            (true, None) => Some("In use".into()),
                            (false, Some(chord)) => Some(chord.to_string().into()),
                            (false, None) => None,
                        };
                        theme.control_card(
                            theme
                                .control_row(icon("\u{e8a5}", 20.), name.clone(), subtitle)
                                .child(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .child(theme.button(
                                            (id.clone(), "edit"),
                                            "Edit",
                                            enabled,
                                            cx.listener(move |panel, _, _, cx| {
                                                panel.open_editor(Some(edit_name.clone()), cx)
                                            }),
                                        ))
                                        .child(theme.button(
                                            (id, "apply"),
                                            "Apply",
                                            enabled && !saved.is_empty() && !active,
                                            cx.listener(move |panel, _, _, cx| {
                                                panel.apply(apply_layout.clone(), cx)
                                            }),
                                        )),
                                ),
                        )
                    }),
            )
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.close_requested && !self.switching {
            window.remove_window();
        }
        if let Some(pending) = self.pending.as_mut()
            && pending.popup.is_none()
            && std::mem::take(&mut pending.focus_on_render)
        {
            pending.focus.focus(window, cx);
        }
        let theme = Theme::for_window(window, self.theme_choice);
        if let Some((field, _)) = &self.profile_name {
            field.update(cx, |field, cx| {
                field.set_theme(theme.light, theme.accent, theme.selection, cx)
            });
        }
        let viewport = window.viewport_size();
        self.navigation
            .update_size(f32::from(viewport.width), f32::from(viewport.height));
        let owner = cx.entity().downgrade();
        div()
            .id("panel")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.backdrop)
            .font_family(BODY_FONT)
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(theme.text)
            .on_action(cx.listener(|panel, _: &NextControl, window, cx| {
                if panel.move_shortcut_focus(false, window, cx) {
                    return;
                }
                window.focus_next(cx);
            }))
            .on_action(cx.listener(|panel, _: &PreviousControl, window, cx| {
                if panel.move_shortcut_focus(true, window, cx) {
                    return;
                }
                window.focus_prev(cx);
            }))
            .on_key_down(
                cx.listener(|panel, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        if panel.cancel_shortcut_capture(window, cx)
                            || panel.navigation.dismiss_overlay()
                        {
                            cx.stop_propagation();
                            cx.notify();
                        } else if panel.main_preview().is_some() {
                            panel.finish_preview(false, cx);
                            cx.stop_propagation();
                        }
                    }
                }),
            )
            .child(
                fluent_gpui::TitleBar::new("DisplayRig")
                    .force_expanded_height(true)
                    .theme(theme.navigation_theme())
                    .icon(img(APP_ICON.clone()).size(px(16.)))
                    .custom_caption_glyphs(true)
                    .is_pane_toggle_button_visible(true)
                    .on_pane_toggle_requested(move |_, cx| {
                        let _ = owner.update(cx, |panel, cx| {
                            panel.shortcut_capture = None;
                            panel.navigation.toggle();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(self.navigation_view(theme, window, cx)),
            )
            .when_some(self.main_preview(), |el, pending| {
                let seconds = pending.seconds_remaining();
                el.child(
                    div()
                        .id("profile-confirmation")
                        .track_focus(&pending.focus)
                        .role(Role::Group)
                        .aria_label("Keep display changes")
                        .on_key_down(cx.listener(
                            |panel, event: &gpui::KeyDownEvent, window, cx| {
                                if event.keystroke.key == "enter"
                                    && !event.is_held
                                    && panel
                                        .main_preview()
                                        .is_some_and(|pending| pending.focus.is_focused(window))
                                {
                                    panel.finish_preview(true, cx);
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_5()
                        .py_3()
                        .border_t_1()
                        .border_color(theme.stroke)
                        .child(
                            div().flex_1().min_w(px(220.)).child(
                                fluent_gpui::InfoBar::new(
                                    "profile-countdown",
                                    "Keep changes?",
                                    format!("Reverting in {seconds}s"),
                                )
                                .severity(fluent_gpui::InfoSeverity::Warning)
                                .light_theme(theme.light),
                            ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(theme.button(
                                    "revert",
                                    "Revert",
                                    true,
                                    cx.listener(|panel, _, _, cx| panel.finish_preview(false, cx)),
                                ))
                                .child(
                                    theme
                                        .styled_button(
                                            "keep",
                                            ButtonStyle::Accent,
                                            true,
                                            cx.listener(|panel, _, _, cx| {
                                                panel.finish_preview(true, cx)
                                            }),
                                        )
                                        .label("Keep changes"),
                                ),
                        ),
                )
            })
            .when(!self.status.is_empty(), |el| {
                el.child(
                    fluent_gpui::InfoBar::new("displayrig-status", "", self.status.clone())
                        .light_theme(theme.light)
                        .with_accent(theme.accent)
                        .severity(if self.error {
                            fluent_gpui::InfoSeverity::Error
                        } else {
                            fluent_gpui::InfoSeverity::Informational
                        }),
                )
            })
            .when_some(self.profile_name_dialog(theme, cx), |el, dialog| {
                el.child(dialog)
            })
            .when_some(self.shortcut_dialog(theme, cx), |el, dialog| {
                el.child(dialog)
            })
    }
}

fn heading(title: &str) -> Div {
    div()
        .text_size(px(18.))
        .line_height(px(24.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.to_owned())
}

#[cfg(debug_assertions)]
mod fluent_integration {
    use super::*;

    fn check_page(name: &str, scroll: &gpui::ScrollHandle, w: &mut Window, cx: &mut App) {
        w.draw(cx).clear(cx);
        let theme = Theme::for_window(w, ThemeChoice::System);
        let nav = theme.navigation_theme();
        assert_eq!(nav.pane.a, theme.backdrop.a);
        assert!(nav.content.a < 1.);
        let opposite = if theme.light {
            ThemeChoice::Dark
        } else {
            ThemeChoice::Light
        };
        let fallback = Theme::for_window(w, opposite);
        assert_eq!(fallback.backdrop.a, 1.);
        assert_eq!(fallback.navigation_theme().pane, fallback.backdrop);

        let bounds = scroll.bounds();
        let limit = scroll.max_offset().y;
        let before = scroll.offset().y;
        assert!(
            bounds.size.height > px(0.) && bounds.bottom() <= w.viewport_size().height + px(1.),
            "{name}: {bounds:?}"
        );
        assert!(limit > px(0.), "{name}: fixture should overflow");
        w.dispatch_event(
            gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                position: bounds.center(),
                delta: gpui::ScrollDelta::Lines(gpui::point(0., -3.)),
                ..Default::default()
            }),
            cx,
        );
        w.draw(cx).clear(cx);
        let after = scroll.offset().y;
        eprintln!(
            "{name}: {bounds:?}, limit {limit:?}, wheel {before:?} -> {after:?}, backdrop {:?}",
            theme.backdrop
        );
        assert!(
            after < before && after >= -limit,
            "{name}: wheel did not scroll within bounds"
        );
    }

    struct ToolkitInputFixture {
        events: Rc<RefCell<Vec<bool>>>,
        clicks: Rc<Cell<usize>>,
        button_center: Rc<Cell<gpui::Point<Pixels>>>,
    }

    impl Render for ToolkitInputFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let events = self.events.clone();
            let clicks = self.clicks.clone();
            let center = self.button_center.clone();
            let action = fluent_gpui::Button::new("settings-fixture-action", "Action")
                .on_click(move |_, _, _| clicks.set(clicks.get() + 1));
            div().size_full().child(
                fluent_gpui::SettingsExpander::new("settings-fixture", "Fixture")
                    .content(
                        div().relative().child(action).child(
                            canvas(
                                move |bounds, _, _| center.set(bounds.center()),
                                |_, (), _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        ),
                    )
                    .item(fluent_gpui::SettingsCard::new(
                        "fixture-item",
                        "A child row",
                    ))
                    .on_expanded_changed(move |is_open, _, _| events.borrow_mut().push(is_open)),
            )
        }
    }

    fn click(position: gpui::Point<Pixels>, w: &mut Window, cx: &mut App) {
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                position,
                button: gpui::MouseButton::Left,
                click_count: 1,
                modifiers: Default::default(),
                first_mouse: false,
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                position,
                button: gpui::MouseButton::Left,
                click_count: 1,
                modifiers: Default::default(),
            }),
            cx,
        );
        w.draw(cx).clear(cx);
    }

    fn check_navigation(panel: &Entity<Panel>, w: &mut Window, cx: &mut App) {
        click(gpui::point(px(22.), px(24.)), w, cx);
        assert!(panel.read(cx).navigation.is_open());
        // The click focused the TitleBar button. GPUI activates on key up.
        for (key, open) in [("space", false), ("enter", true)] {
            let keystroke = gpui::Keystroke::parse(key).unwrap();
            w.dispatch_event(
                gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                }),
                cx,
            );
            w.draw(cx).clear(cx);
            assert_ne!(panel.read(cx).navigation.is_open(), open);
            w.dispatch_event(
                gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }),
                cx,
            );
            w.draw(cx).clear(cx);
            assert_eq!(panel.read(cx).navigation.is_open(), open, "{key}");
        }
        let footer = gpui::point(px(24.), w.viewport_size().height - px(24.));
        click(footer, w, cx);
        assert!(panel.read(cx).page == Page::Settings);
        assert!(!panel.read(cx).navigation.is_open());
        eprintln!("TitleBar click, Space, Enter and Settings overlay dismissal passed");
    }

    fn check_settings_expander(cx: &mut App) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let clicks = Rc::new(Cell::new(0));
        let center = Rc::new(Cell::new(gpui::point(px(0.), px(0.))));
        let bounds = Bounds::centered(None, size(px(540.), px(250.)), cx);
        let window = cx
            .open_window(
                WindowOptions {
                    show: false,
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: None,
                    ..Default::default()
                },
                |_, cx| {
                    cx.new(|_| ToolkitInputFixture {
                        events: events.clone(),
                        clicks: clicks.clone(),
                        button_center: center.clone(),
                    })
                },
            )
            .expect("create Toolkit fixture");
        AnyWindowHandle::from(window)
            .update(cx, |_, w, cx| {
                w.draw(cx).clear(cx);
                click(center.get(), w, cx);
                assert_eq!(clicks.get(), 1, "header action must be independent");
                assert!(
                    events.borrow().is_empty(),
                    "embedded control must not toggle the expander"
                );
                click(gpui::point(px(30.), px(35.)), w, cx);
                click(gpui::point(px(30.), px(35.)), w, cx);
                assert_eq!(
                    &*events.borrow(),
                    &[true, false],
                    "expander header toggles both directions"
                );
            })
            .expect("exercise Toolkit fixture");
        eprintln!("SettingsExpander: nested button independent, header toggled open and closed");
    }

    // Exercises the actual app render root with fixture data; does not show a
    // window, open the tray, load user profiles, register shortcuts, or touch displays.
    pub(crate) fn smoke() {
        gpui_platform::application()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                fluent_gpui::bind_text_box_keys(cx);
                let panel = cx.new(|_| Panel {
                    startup_enabled: Some(false),
                    profiles: Some(Profiles {
                        entries: (1..=8)
                            .map(|i| (format!("Desk {i}"), Layout::new()))
                            .collect(),
                        ..Default::default()
                    }),
                    startup_error: Some("Fixture message. ".repeat(24)),
                    ..Panel::preview_panel()
                });
                let root = panel.clone();
                let bounds = Bounds::centered(None, size(px(528.), px(460.)), cx);
                let window = cx
                    .open_window(
                        WindowOptions {
                            show: false,
                            window_background: WINDOW_BACKDROP,
                            window_bounds: Some(WindowBounds::Windowed(bounds)),
                            titlebar: Some(fluent_gpui::TitleBar::window_options(
                                "DisplayRig test",
                            )),
                            ..Default::default()
                        },
                        |_, _| root,
                    )
                    .expect("create hidden fixture window");
                let window = AnyWindowHandle::from(window);
                // Windows applies the requested client size asynchronously.
                window.update(cx, |_, w, _| w.resize(bounds.size)).unwrap();
                cx.spawn(async move |cx| {
                    for (name, page) in [
                        ("Home", Page::Home),
                        ("Shortcuts", Page::Shortcuts),
                        ("Settings", Page::Settings),
                    ] {
                        cx.update(|cx| {
                            if page == Page::Settings {
                                window
                                    .update(cx, |_, w, cx| check_navigation(&panel, w, cx))
                                    .expect("exercise navigation");
                            } else {
                                panel.update(cx, |panel, cx| panel.navigate(page, cx));
                            }
                            window.update(cx, |_, w, cx| w.draw(cx).clear(cx)).unwrap();
                        });
                        // Let NavigationFrame finish its entrance before hit testing.
                        cx.background_executor()
                            .timer(Duration::from_millis(400))
                            .await;
                        cx.update(|cx| {
                            let panel = panel.read(cx);
                            let scroll = match page {
                                Page::Home => &panel.home_scroll,
                                Page::Shortcuts => &panel.shortcuts_scroll,
                                Page::Settings => &panel.settings_scroll,
                            }
                            .scroll
                            .clone();
                            window
                                .update(cx, |_, w, cx| {
                                    check_page(name, &scroll, w, cx);
                                })
                                .expect("scroll page");
                        });
                    }
                    cx.update(|cx| {
                        panel.update(cx, |panel, cx| {
                            let field = cx.new(|cx| fluent_gpui::TextBox::new("Desk", cx));
                            panel.profile_name = Some((field, false));
                            cx.notify();
                        });
                        window
                            .update(cx, |_, w, cx| w.draw(cx).clear(cx))
                            .expect("draw name dialog");
                        crate::popover::draw_hidden_fixture(cx);
                        check_settings_expander(cx);
                    });
                    // Keep both hidden windows alive until GPUI shuts down.
                    cx.background_executor()
                        .timer(Duration::from_millis(150))
                        .await;
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
    }
}

#[cfg(debug_assertions)]
pub(crate) use fluent_integration::smoke as fluent_smoke;

#[cfg(debug_assertions)]
pub(crate) fn preview_welcome(theme: &str) {
    let choice = match theme {
        "light" => ThemeChoice::Light,
        "dark" => ThemeChoice::Dark,
        _ => ThemeChoice::System,
    };
    gpui_platform::application().run(move |cx| {
        welcome::open_with_theme(choice, cx).expect("open welcome preview");
    });
}
