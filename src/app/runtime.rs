//! GPUI event loop and dispatch of tray and global shortcut commands.
use super::Command;
use crate::app::theme::ThemeChoice;
use crate::app::{
    AppSettings, ApplyMode, DisplayPanel, Hotkeys, NextControl, Page, PreviousControl, Scrollbar,
    ShortcutAction, Updates, WindowManager, brightness_hud, native_window, open_panel,
    profile_confirmation, profile_picker, show_hidden_window, tray_brightness, tray_menu, welcome,
};
use crate::displays;
use crate::profiles::Profiles;
use crate::tray::{self, show_error};
use anyhow::{Context as _, Result};
use gpui::{
    AnyWindowHandle, App, Entity, GraphicalEnvironment, KeyBinding, QuitMode, WindowingRequest,
    prelude::*,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const RENDERER_IDLE_GRACE: Duration = Duration::from_secs(60);

pub(crate) fn run(first_run: bool, packaged: bool) {
    gpui_platform::application()
        .with_windowing(WindowingRequest::Headless)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            cx.on_app_quit(|cx| {
                cx.background_executor()
                    .spawn(async { crate::analytics::shutdown() })
            })
            .detach();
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
            let ui = Rc::new(RefCell::new(WindowManager {
                packaged,
                updates: if packaged { None } else { Updates::start(cx) },
                ..WindowManager::default()
            }));
            ui.borrow_mut().panel(cx).update(cx, |panel, _| {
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
                    if let Some(controls) = &ui.panel {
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
                        if let Some(controls) = &ui.panel {
                            controls.update(cx, |panel, _| {
                                panel.editor = None;
                                panel.delete_profile = None;
                                panel.discard_editor = None;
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
                    let closed_tray_brightness = ui
                        .tray_brightness
                        .is_some_and(|window| AnyWindowHandle::from(window).window_id() == closed);
                    let expired_tray_brightness =
                        closed_tray_brightness && !ui.tray_brightness_visible.get();
                    if closed_tray_brightness {
                        ui.tray_brightness = None;
                        ui.tray_brightness_key = None;
                        ui.tray_brightness_visible.set(false);
                        if let Some(controls) = &ui.panel {
                            controls.update(cx, |panel, _| panel.tray_brightness_hidden());
                        }
                    }
                    let closed_brightness_hud = ui
                        .brightness_hud
                        .is_some_and(|window| AnyWindowHandle::from(window).window_id() == closed);
                    let expired_brightness_hud =
                        closed_brightness_hud && !ui.brightness_hud_visible.get();
                    if closed_brightness_hud {
                        ui.brightness_hud = None;
                        ui.brightness_hud_visible.set(false);
                    }
                    let closed_tray_menu = ui
                        .tray_menu
                        .is_some_and(|window| AnyWindowHandle::from(window).window_id() == closed);
                    let expired_tray_menu = closed_tray_menu && !ui.tray_menu_visible.get();
                    if closed_tray_menu {
                        ui.tray_menu = None;
                        ui.tray_menu_key = None;
                        ui.tray_menu_visible.set(false);
                    }
                    if ui
                        .profile_picker
                        .is_some_and(|window| AnyWindowHandle::from(window).window_id() == closed)
                    {
                        ui.profile_picker = None;
                    }
                    if ui
                        .profile_confirmation
                        .is_some_and(|window| AnyWindowHandle::from(window).window_id() == closed)
                    {
                        ui.profile_confirmation = None;
                        if let Some(controls) = &ui.panel {
                            controls.update(cx, |panel, cx| panel.cancel_confirmation(closed, cx));
                        }
                    }
                    if cx.windows().is_empty() {
                        if ui.quitting {
                            if let Some(panel) = &ui.panel {
                                panel.update(cx, DisplayPanel::quit_when_idle);
                            }
                        } else if ui.renderer_needs_recycle {
                            let delay = if expired_tray_brightness
                                || expired_brightness_hud
                                || expired_tray_menu
                            {
                                Duration::ZERO
                            } else {
                                RENDERER_IDLE_GRACE
                            };
                            ui._renderer_idle =
                                Some(recycle_idle_renderer(delay, Rc::clone(&on_close), cx));
                        }
                    }
                });
            })
            .detach();
            cx.spawn(async move |cx| {
                let _icon = icon;
                let warmed = cx
                    .update(|cx| {
                        cx.request_windowing(WindowingRequest::Windowed(
                            GraphicalEnvironment::detect(),
                        ))
                    })
                    .await;
                if let Err(error) = &warmed {
                    eprintln!("Could not pre-warm DisplayRig renderer: {error:#}");
                }
                let onboarding = first_run || (packaged && welcome::should_show_packaged());
                if onboarding || crate::analytics::needs_choice() {
                    let result = match warmed {
                        Ok(()) => match welcome::open(packaged, onboarding, cx).await {
                            Ok(()) => {
                                ui.borrow_mut().renderer_needs_recycle = true;
                                Ok(())
                            }
                            Err(error) => Err(error),
                        },
                        Err(error) => Err(error),
                    };
                    if let Err(error) = result {
                        eprintln!("Could not open DisplayRig welcome window: {error:#}");
                    }
                }
                while let Ok(command) = commands.recv().await {
                    let command = match command {
                        Command::ShortcutPressed(id, chord) => {
                            let Some(action) = cx.update(|cx| {
                                let ui = ui.borrow();
                                let panel = ui.panel.as_ref()?.read(cx);
                                if panel.is_recording_shortcut() || ui.quitting {
                                    return None;
                                }
                                panel.hotkeys.as_ref()?.pressed(id, chord)
                            }) else {
                                continue;
                            };
                            crate::analytics::capture(
                                "shortcut_used",
                                [(
                                    "action",
                                    match &action {
                                        ShortcutAction::Decrease | ShortcutAction::Increase => {
                                            "brightness"
                                        }
                                        ShortcutAction::ProfilePicker => "picker",
                                        ShortcutAction::Profile(_) => "profile",
                                    }
                                    .into(),
                                )],
                            );
                            match action {
                                ShortcutAction::Decrease => Command::AdjustBrightness(-1),
                                ShortcutAction::Increase => Command::AdjustBrightness(1),
                                ShortcutAction::ProfilePicker => {
                                    Command::OpenProfilePicker(Some(chord))
                                }
                                ShortcutAction::Profile(name) => {
                                    Command::ApplyProfileImmediately(name)
                                }
                            }
                        }
                        command => command,
                    };
                    let result = async {
                        if matches!(command, Command::ToggleTrayBrightness(_)) {
                            cx.update(|cx| ui.borrow_mut().prepare_tray_brightness(cx));
                        }
                        let needs_windowing =
                            matches!(
                                command,
                                Command::OpenHome
                                    | Command::ToggleTrayBrightness(_)
                                    | Command::ToggleTrayMenu(..)
                                    | Command::PreviewProfile(_)
                                    | Command::OpenProfilePicker(_)
                            ) || (matches!(command, Command::AdjustBrightness(_))
                                && cx.update(|cx| ui.borrow().should_show_brightness_hud(cx)));
                        if needs_windowing {
                            cx.update(|_| {
                                ui.borrow_mut()._renderer_idle = None;
                            });
                            if cx.update(|cx| cx.graphical_environment().is_none()) {
                                cx.update(|cx| {
                                    cx.request_windowing(WindowingRequest::Windowed(
                                        GraphicalEnvironment::detect(),
                                    ))
                                })
                                .await?;
                            }
                        }
                        WindowManager::handle(&ui, command, &send, cx).await
                    }
                    .await;
                    if let Err(error) = result {
                        show_error(&format!("Could not complete the tray action.\n\n{error:#}"));
                    }
                }
            })
            .detach();
        });
}

fn recycle_idle_renderer(
    delay: Duration,
    ui: Rc<RefCell<WindowManager>>,
    cx: &mut App,
) -> gpui::Task<()> {
    cx.spawn(async move |cx| {
        if !delay.is_zero() {
            cx.background_executor().timer(delay).await;
        }
        let should_recycle = cx.update(|cx| {
            let ui = ui.borrow();
            !ui.quitting
                && ui.renderer_needs_recycle
                && cx.windows().is_empty()
                && cx.graphical_environment().is_some()
        });
        if !should_recycle {
            return;
        }
        if cx
            .update(|cx| cx.request_windowing(WindowingRequest::Headless))
            .await
            .is_err()
        {
            return;
        }
        cx.update(|_| {
            ui.borrow_mut().renderer_needs_recycle = false;
        });
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
        let should_rewarm = cx.update(|cx| {
            let ui = ui.borrow();
            !ui.quitting && cx.windows().is_empty() && cx.graphical_environment().is_none()
        });
        if should_rewarm
            && let Err(error) = cx
                .update(|cx| {
                    cx.request_windowing(WindowingRequest::Windowed(GraphicalEnvironment::detect()))
                })
                .await
        {
            eprintln!("Could not re-warm DisplayRig renderer: {error:#}");
        }
    })
}

impl WindowManager {
    pub(super) fn prepare_tray_brightness(&mut self, cx: &mut App) {
        if self.quitting || self.tray_brightness.is_some() {
            return;
        }
        let controls = self.panel(cx);
        controls.update(cx, DisplayPanel::prepare_tray_scan);
    }

    pub(super) async fn handle(
        ui: &Rc<RefCell<Self>>,
        command: Command,
        send: &async_channel::Sender<Command>,
        cx: &mut gpui::AsyncApp,
    ) -> Result<()> {
        if ui.borrow().quitting {
            return Ok(());
        }
        if !matches!(command, Command::Quit | Command::PreviewShortcut(..)) {
            crate::analytics::active();
        }
        match command {
            Command::Quit => {
                cx.update(|cx| -> Result<()> {
                    let mut this = ui.borrow_mut();
                    // Keep the command loop live if the user cancels the discard prompt.
                    if let Some(window) = this.main_window
                        && window.update(cx, |panel, window, cx| {
                            if !panel
                                .editor
                                .as_ref()
                                .is_some_and(|e| e.dirty(panel.profiles.as_ref()))
                            {
                                return false;
                            }
                            panel.shortcut_capture = None;
                            panel.profile_name = None;
                            panel.cancel_editor(super::DiscardAction::Quit(send.clone()), cx);
                            window.activate_window();
                            true
                        })?
                    {
                        return Ok(());
                    }
                    this.quitting = true;
                    this._renderer_idle = None;
                    this.destroy_tray_brightness(cx);
                    this.destroy_tray_menu(cx);
                    this.destroy_brightness_hud(cx);
                    this.close_profile_picker(cx);
                    this.close_profile_confirmation(cx);
                    this.panel(cx).update(cx, |panel, _| {
                        panel.shortcut_capture = None;
                        panel.queued_profile = None;
                        panel.queued_brightness.clear();
                    });
                    if let Some(window) = this.main_window {
                        window.update(cx, |panel, window, cx| {
                            if panel.request_close(cx) {
                                window.remove_window();
                            }
                        })?;
                    } else {
                        this.panel(cx).update(cx, DisplayPanel::quit_when_idle);
                    }
                    Ok(())
                })?;
            }
            Command::ToggleTrayBrightness(anchor) => {
                let prepared = cx.update(|cx| {
                    let mut this = ui.borrow_mut();
                    if this.tray_brightness_visible.get() {
                        this.close_tray_brightness(cx);
                        return None;
                    }
                    this.destroy_tray_menu(cx);
                    this.destroy_brightness_hud(cx);
                    this.close_profile_picker(cx);
                    let controls = this.panel(cx);
                    controls.update(cx, DisplayPanel::prepare_tray_scan);
                    let cached = this.tray_brightness.zip(this.tray_brightness_key.clone());
                    Some((controls, cached, this.tray_brightness_visible.clone()))
                });
                if let Some((controls, cached, visible)) = prepared {
                    let (window, key) = tray_brightness::open(
                        anchor,
                        controls.clone(),
                        send.clone(),
                        cached,
                        visible,
                        cx,
                    )
                    .await?;
                    cx.update(|cx| {
                        let mut this = ui.borrow_mut();
                        this.tray_brightness = Some(window);
                        this.tray_brightness_key = Some(key);
                        controls.update(cx, DisplayPanel::watch_colors);
                    });
                }
            }
            Command::ToggleTrayMenu(anchor) => {
                let prepared = cx.update(|cx| {
                    let mut this = ui.borrow_mut();
                    if this.tray_menu_visible.get() {
                        this.close_tray_menu(cx);
                        return None;
                    }
                    this.destroy_tray_brightness(cx);
                    this.destroy_brightness_hud(cx);
                    this.close_profile_picker(cx);
                    let controls = this.panel(cx);
                    let (profiles, state, theme, needs_scan) = {
                        let panel = controls.read(cx);
                        (
                            panel.profiles.clone(),
                            panel.profile_state_snapshot(),
                            panel.theme_choice,
                            !panel.snapshot_loaded,
                        )
                    };
                    if needs_scan {
                        controls.update(cx, DisplayPanel::prepare_tray_scan);
                    }
                    let cached = this.tray_menu.zip(this.tray_menu_key.clone());
                    Some((
                        profiles,
                        state,
                        theme,
                        cached,
                        this.tray_menu_visible.clone(),
                    ))
                });
                if let Some((profiles, state, theme, cached, visible)) = prepared {
                    let (window, key) = tray_menu::open(
                        anchor,
                        profiles.as_ref(),
                        state.as_ref(),
                        theme,
                        send.clone(),
                        cached,
                        visible,
                        cx,
                    )
                    .await?;
                    let mut this = ui.borrow_mut();
                    this.tray_menu = Some(window);
                    this.tray_menu_key = Some(key);
                }
            }
            Command::OpenHome => {
                cx.update(|cx| {
                    let mut this = ui.borrow_mut();
                    this.destroy_tray_menu(cx);
                    this.destroy_tray_brightness(cx);
                    this.destroy_brightness_hud(cx);
                });
                Self::open_main(ui, Page::Home, cx).await?;
            }
            Command::PreviewProfile(name) => {
                let prepared = cx.update(|cx| -> Result<_> {
                    let mut this = ui.borrow_mut();
                    let controls = this.panel(cx);
                    let panel = controls.read(cx);
                    if panel.switching || panel.confirmation_in_progress() {
                        this.close_profile_picker(cx);
                        return Ok(None);
                    }
                    let layout = Profiles::load()?
                        .entries
                        .remove(&name)
                        .with_context(|| format!("The profile {name:?} could not be found."))?;
                    this.close_profile_confirmation(cx);
                    this.destroy_tray_brightness(cx);
                    this.destroy_tray_menu(cx);
                    this.destroy_brightness_hud(cx);
                    this.close_profile_picker(cx);
                    Ok(Some((controls, layout)))
                })?;
                if let Some((controls, layout)) = prepared {
                    let confirmation =
                        profile_confirmation::open(name, controls.clone(), cx).await?;
                    let id = AnyWindowHandle::from(confirmation).window_id();
                    cx.update(|cx| {
                        ui.borrow_mut().profile_confirmation = Some(confirmation);
                        controls.update(cx, |panel, cx| {
                            panel.apply_profile(layout, ApplyMode::Confirm(Some(id)), cx);
                        });
                    });
                }
            }
            Command::ApplyProfileImmediately(name) => {
                cx.update(|cx| -> Result<()> {
                    let mut this = ui.borrow_mut();
                    let layout = Profiles::load()?
                        .entries
                        .remove(&name)
                        .with_context(|| format!("The profile {name:?} could not be found."))?;
                    this.close_profile_picker(cx);
                    let headless = this.main_window.is_none();
                    this.panel(cx).update(cx, |panel, cx| {
                        panel.apply_profile(
                            layout,
                            ApplyMode::Immediate {
                                show_errors: headless,
                            },
                            cx,
                        );
                    });
                    Ok(())
                })?;
            }
            Command::OpenProfilePicker(chord) => {
                let prepared = cx.update(|cx| -> Result<_> {
                    let mut this = ui.borrow_mut();
                    let controls = this.panel(cx);
                    let panel = controls.read(cx);
                    if panel.switching || panel.confirmation_in_progress() {
                        return Ok(None);
                    }
                    if let Some(window) = this.profile_picker {
                        window.update(cx, |picker, _, cx| picker.advance(cx))?;
                        return Ok(None);
                    }
                    let (saved, snapshot, theme, needs_scan) = {
                        let panel = controls.read(cx);
                        (
                            panel.profiles.clone(),
                            panel.profile_state_snapshot(),
                            panel.theme_choice,
                            !panel.snapshot_loaded,
                        )
                    };
                    let saved = match saved {
                        Some(saved) => saved,
                        None => Profiles::load()?,
                    };
                    let state = snapshot.or_else(|| displays::profile_state().ok());
                    if needs_scan {
                        controls.update(cx, DisplayPanel::prepare_tray_scan);
                    }
                    let profiles: Vec<_> = saved
                        .ordered()
                        .into_iter()
                        .map(|(name, layout)| (name.clone(), layout.clone()))
                        .collect();
                    this.destroy_tray_brightness(cx);
                    this.destroy_tray_menu(cx);
                    this.destroy_brightness_hud(cx);
                    Ok(Some((profiles, state, theme)))
                })?;
                if let Some((profiles, state, theme)) = prepared {
                    let picker = profile_picker::open(
                        profiles,
                        state.as_ref(),
                        chord,
                        theme,
                        send.clone(),
                        cx,
                    )
                    .await?;
                    ui.borrow_mut().profile_picker = Some(picker);
                }
            }
            Command::AdjustBrightness(direction) => {
                let prepared = cx.update(|cx| {
                    let mut this = ui.borrow_mut();
                    let headless =
                        this.main_window.is_none() && !this.tray_brightness_visible.get();
                    let controls = this.panel(cx);
                    controls.update(cx, |panel, cx| {
                        panel.shortcut_brightness(direction, headless, cx)
                    });
                    if this.should_show_brightness_hud(cx) {
                        // Keep at most one cached popover swapchain alive at a time.
                        this.destroy_tray_brightness(cx);
                        if !this.tray_menu_visible.get() {
                            this.destroy_tray_menu(cx);
                        }
                        Some((
                            controls,
                            this.brightness_hud,
                            this.brightness_hud_visible.clone(),
                        ))
                    } else {
                        None
                    }
                });
                if let Some((controls, cached, visible)) = prepared {
                    let hud = brightness_hud::show(controls, cached, visible, cx).await?;
                    ui.borrow_mut().brightness_hud = Some(hud);
                }
            }
            Command::PreviewShortcut(token, chord) => {
                cx.update(|cx| {
                    ui.borrow_mut()
                        .panel(cx)
                        .update(cx, |panel, cx| panel.preview_shortcut(token, chord, cx));
                });
            }
            Command::ShortcutPressed(..) => {
                unreachable!("Shortcut commands are resolved before dispatch")
            }
        }
        Ok(())
    }

    fn panel(&mut self, cx: &mut App) -> Entity<DisplayPanel> {
        let controls = self.panel.get_or_insert_with(|| {
            cx.new(|cx| {
                if let Some(updates) = &self.updates {
                    cx.observe(updates, |panel: &mut DisplayPanel, _, cx| {
                        if panel.page == Page::Settings {
                            cx.notify();
                        }
                    })
                    .detach();
                }
                let entity = cx.weak_entity();
                cx.observe_displays(move |_, cx| {
                    let _ =
                        entity.update(cx, |panel: &mut DisplayPanel, cx| panel.request_refresh(cx));
                })
                .detach();
                DisplayPanel {
                    packaged: self.packaged,
                    updates: self.updates.clone(),
                    theme_choice: ThemeChoice::load(),
                    app_settings: AppSettings::load(),
                    profiles: Profiles::load().ok(),
                    ..DisplayPanel::default()
                }
            })
        });
        controls.clone()
    }

    async fn open_main(ui: &Rc<RefCell<Self>>, page: Page, cx: &mut gpui::AsyncApp) -> Result<()> {
        let controls = cx.update(|cx| -> Result<Option<Entity<DisplayPanel>>> {
            let mut this = ui.borrow_mut();
            this.destroy_tray_brightness(cx);
            if let Some(window) = this.main_window {
                window.update(cx, |panel, window, cx| {
                    panel.navigate(page, cx);
                    show_hidden_window(native_window(window)?)?;
                    window.activate_window();
                    Ok::<_, anyhow::Error>(())
                })??;
                return Ok(None);
            }
            let controls = this.panel(cx);
            controls.update(cx, |panel, cx| {
                panel.main_power_needed.store(true, Ordering::Relaxed);
                panel.navigate(page, cx);
                panel.request_refresh(cx);
            });
            Ok(Some(controls))
        })?;
        if let Some(controls) = controls {
            let window = open_panel(controls.clone(), cx).await?;
            cx.update(|cx| {
                let mut this = ui.borrow_mut();
                this.main_window = Some(window);
                this.renderer_needs_recycle = true;
                controls.update(cx, DisplayPanel::watch_colors);
            });
        }
        Ok(())
    }

    fn should_show_brightness_hud(&self, cx: &App) -> bool {
        !self.quitting
            && !self.tray_brightness_visible.get()
            && self
                .panel
                .as_ref()
                .is_none_or(|panel| panel.read(cx).app_settings.show_brightness_flyout)
    }

    pub(super) fn close_brightness_hud(&mut self, cx: &mut App) {
        if let Some(window) = self.brightness_hud {
            let _ = brightness_hud::hide(window, cx);
        } else {
            self.brightness_hud_visible.set(false);
        }
    }

    fn destroy_brightness_hud(&mut self, cx: &mut App) {
        self.close_brightness_hud(cx);
        if let Some(window) = self.brightness_hud.take() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }

    pub(super) fn close_tray_brightness(&mut self, cx: &mut App) {
        if let Some(window) = self.tray_brightness {
            let _ = tray_brightness::hide(window, cx);
        } else {
            self.tray_brightness_visible.set(false);
            if let Some(controls) = &self.panel {
                controls.update(cx, |panel, _| panel.tray_brightness_hidden());
            }
        }
    }

    pub(super) fn destroy_tray_brightness(&mut self, cx: &mut App) {
        self.close_tray_brightness(cx);
        if let Some(window) = self.tray_brightness.take() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        self.tray_brightness_key = None;
    }

    fn close_tray_menu(&mut self, cx: &mut App) {
        if let Some(window) = self.tray_menu {
            let _ = tray_menu::hide(window, cx);
        } else {
            self.tray_menu_visible.set(false);
        }
    }

    fn destroy_tray_menu(&mut self, cx: &mut App) {
        self.close_tray_menu(cx);
        if let Some(window) = self.tray_menu.take() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        self.tray_menu_key = None;
    }

    fn close_profile_picker(&mut self, cx: &mut App) {
        if let Some(window) = self.profile_picker.take() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }

    fn close_profile_confirmation(&mut self, cx: &mut App) {
        if let Some(window) = self.profile_confirmation.take() {
            let id = AnyWindowHandle::from(window).window_id();
            self.panel(cx)
                .update(cx, |panel, cx| panel.cancel_confirmation(id, cx));
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }
}
