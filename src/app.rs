//! Shared panel state and coordination between application features.
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::{
    Arc, LazyLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

#[cfg(any(test, debug_assertions))]
use crate::displays;
use crate::displays::Display;
use crate::profiles::{Layout, Profiles};
use crate::shortcuts::{Action as ShortcutAction, Chord, Hotkeys};
use crate::updates::Updates;
use anyhow::{Context as _, Result};
use gpui::{Context, Entity, Image, ImageFormat, Window, WindowHandle, WindowId, actions};
use raw_window_handle::RawWindowHandle;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindowVisible, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SetWindowPos,
};

mod brightness;
mod components;
mod display_refresh;
#[cfg(debug_assertions)]
mod fluent_integration;
mod layout_thumbnail;
mod main_window;
mod navigation;
#[cfg(debug_assertions)]
mod store_preview;
use layout_thumbnail::layout_thumbnail;
mod pages;
#[cfg(test)]
mod performance;
mod power;
mod profile_switch;
mod runtime;
mod theme;
mod tray_menu;
mod welcome;

use brightness::{
    BrightnessTarget, BrightnessUpdate,
    brightness_hud::{self, BrightnessHud},
    tray_brightness::{self, TrayBrightness},
};
#[cfg(debug_assertions)]
pub(crate) use brightness_hud::preview as preview_brightness_hud;
use components::scrollbar::Scrollbar;
#[cfg(test)]
use main_window::create_panel_window;
use main_window::open_panel;
#[cfg(debug_assertions)]
pub(crate) use main_window::preview_settings;
use navigation::Page;
use pages::profile_editor::Editor;
use pages::settings::AppSettings;
use pages::shortcuts::{ShortcutCapture, ShortcutTarget};
use profile_switch::{
    ApplyMode, PendingPreview,
    profile_confirmation::{self, ConfirmationStatus, ProfileConfirmation},
    profile_picker::{self, ProfilePicker},
};
pub(crate) use runtime::run;
#[cfg(debug_assertions)]
pub(crate) use store_preview::run as preview_store_scene;
use theme::{BODY_FONT, MicaChrome, Theme, ThemeChoice, WINDOW_BACKDROP};
#[cfg(debug_assertions)]
pub(crate) use tray_brightness::frame_benchmark as tray_brightness_benchmark;
#[cfg(debug_assertions)]
pub(crate) use tray_brightness::preview as preview_tray_brightness;

/// Inputs from the tray, profile picker and global keyboard shortcuts.
pub(crate) enum Command {
    ToggleTrayBrightness(tray_icon::Rect),
    ToggleTrayMenu(tray_icon::Rect),
    OpenHome,
    OpenOnboarding,
    PreviewProfile(String),
    ApplyProfileImmediately(String),
    OpenProfilePicker(Option<Chord>),
    AdjustBrightness(i32),
    ShortcutPressed(i32, Chord),
    PreviewShortcut(u64, Option<Chord>),
    Quit,
}

actions!(displayrig, [NextControl, PreviousControl]);

static APP_ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../assets/displayrig.png").to_vec(),
    ))
});

/// Owns the window handles. The panel can outlive every visible window.
#[derive(Default)]
struct WindowManager {
    initial_settings: AppSettings,
    packaged: bool,
    updates: Option<Entity<Updates>>,
    panel: Option<Entity<DisplayPanel>>,
    main_window: Option<WindowHandle<DisplayPanel>>,
    tray_brightness: Option<WindowHandle<TrayBrightness>>,
    tray_brightness_key: Option<tray_brightness::PlacementKey>,
    tray_brightness_visible: Rc<Cell<bool>>,
    tray_menu: Option<fluent_gpui::StandaloneMenuHandle>,
    tray_menu_dismissed_at: Option<Instant>,
    brightness_hud: Option<WindowHandle<BrightnessHud>>,
    brightness_hud_visible: Rc<Cell<bool>>,
    profile_picker: Option<WindowHandle<ProfilePicker>>,
    profile_confirmation: Option<WindowHandle<ProfileConfirmation>>,
    // Keeps D3D warm for fast popover opens; recycles once after large windows
    // (main / welcome) close so their larger GPU buffers are released.
    renderer_needs_recycle: bool,
    _renderer_idle: Option<gpui::Task<()>>,
    quitting: bool,
}

fn native_window(window: &Window) -> Result<HWND> {
    let handle = raw_window_handle::HasWindowHandle::window_handle(window)
        .map_err(|error| anyhow::anyhow!(tr!("window_error", error = error)))?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        anyhow::bail!(tr!("windows_required"));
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
            .context(tr!("show_window"))?;
        }
    }
    Ok(())
}

enum DiscardAction {
    Cancel,
    Close,
    Quit(async_channel::Sender<Command>),
}

/// Shared GPUI entity and render root of the main window. Feature modules
/// implement the operations they own on this type.
#[derive(Default)]
struct DisplayPanel {
    packaged: bool,
    updates: Option<Entity<Updates>>,
    #[cfg(feature = "visual-tests")]
    preview_update_state: Option<crate::updates::State>,
    theme_choice: ThemeChoice,
    mica: MicaChrome,
    app_settings: AppSettings,
    preview_mock: bool,
    store_screenshot: bool,
    page: Page,
    quick_guide: pages::QuickGuide,
    anchors: pages::UiAnchors,
    home_power_confirm: Option<power::PowerConfirmState>,
    sdr_help_display: Option<String>,
    initial_profiles_checked: bool,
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
    startup_pending: bool,
    startup_error: Option<String>,
    displays: Vec<Display>,
    profiles: Option<Profiles>,
    active: Option<Layout>,
    editor: Option<Editor>,
    delete_profile: Option<String>,
    discard_editor: Option<DiscardAction>,
    profile_name: Option<(Entity<fluent_gpui::TextBox>, bool)>,
    pending: Option<PendingPreview>,
    confirmation_status: Option<(WindowId, ConfirmationStatus)>,
    switching: bool,
    close_requested: bool,
    brightness_drag: Option<(WindowId, BrightnessTarget)>,
    pending_restore: BTreeMap<String, u32>,
    brightness_updates: BTreeMap<BrightnessTarget, BrightnessUpdate>,
    color_watch: Option<gpui::Task<()>>,
    brightness_retry: Option<gpui::Task<()>>,
    brightness_attempt: usize,
    brightness_help_open: BTreeSet<String>,
    brightness_details_open: BTreeSet<String>,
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

impl DisplayPanel {
    #[cfg(test)]
    fn set_preview_monitor_count(&mut self, count: usize) {
        assert!(self.preview_mock);
        self.displays = displays::preview_displays()
            .into_iter()
            .take(count)
            .collect();
    }

    #[cfg(any(test, debug_assertions))]
    fn preview_panel() -> Self {
        Self {
            preview_mock: true,
            displays: displays::preview_displays(),
            ..Self::default()
        }
    }

    fn tray_brightness_hidden(&mut self) {
        self.tray_power_needed.store(false, Ordering::Relaxed);
        self.cancel_unused_power_refresh();
    }

    fn cancel_unused_power_refresh(&mut self) {
        if self.main_power_needed.load(Ordering::Relaxed)
            || self.tray_power_needed.load(Ordering::Relaxed)
        {
            return;
        }
        self.color_watch = None;
        if self.refresh_pending_power_only {
            self.refresh_pending = false;
            self.refresh_pending_power_only = false;
        }
    }

    fn active_displays(&self) -> impl Iterator<Item = &Display> {
        self.displays.iter().filter(|display| display.active)
    }

    fn profile_state_snapshot(&self) -> Option<crate::displays::ProfileState> {
        if !self.snapshot_loaded {
            return None;
        }
        let active = self.active.clone()?;
        let connected = self.displays.iter().map(|d| d.id.clone()).collect();
        Some(crate::displays::ProfileState { active, connected })
    }

    fn tray_brightness_message(&self) -> Option<&str> {
        if self.error {
            Some(&self.status)
        } else if self.active_displays().next().is_none() {
            Some(if self.busy {
                &self.status
            } else {
                tr!("no_active_displays")
            })
        } else {
            None
        }
    }

    fn request_close(&mut self, cx: &mut Context<Self>) -> bool {
        self.shortcut_capture = None;
        self.profile_name = None;
        if self
            .editor
            .as_ref()
            .is_some_and(|e| e.dirty(self.profiles.as_ref()))
        {
            self.cancel_editor(DiscardAction::Close, cx);
            return false;
        }
        if self.switching && !self.confirmation_in_progress() {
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
        if !self.refresh_in_flight && !self.busy && !self.switching {
            self.restore_saved_brightness(cx);
        }
        self.schedule_brightness_recovery(cx);
    }

    fn report_error(&mut self, error: anyhow::Error) {
        self.error = true;
        self.status = format!("{error:#}");
    }
}

#[cfg(debug_assertions)]
pub(crate) use fluent_integration::smoke as fluent_smoke;

#[cfg(debug_assertions)]
pub(crate) fn preview_welcome(theme: &str, onboarding: bool) {
    let choice = match theme {
        "light" => ThemeChoice::Light,
        "dark" => ThemeChoice::Dark,
        _ => ThemeChoice::System,
    };
    gpui_platform::application().run(move |cx| {
        cx.bind_keys([
            gpui::KeyBinding::new("tab", NextControl, None),
            gpui::KeyBinding::new("shift-tab", PreviousControl, None),
        ]);
        cx.spawn(async move |cx| {
            welcome::open_with_theme(choice, onboarding, cx)
                .await
                .expect("open welcome preview");
        })
        .detach();
    });
}
