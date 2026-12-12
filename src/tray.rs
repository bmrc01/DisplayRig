//! Notification icon, context menu and native error messages.
use std::cell::RefCell;

use anyhow::{Context, Result};
use async_channel::Sender;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, MenuItemKind, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MessageBoxW, SM_CXSMICON, SM_CYSMICON,
};
use windows::core::{PCWSTR, w};

use crate::app::Command;
use crate::displays;
use crate::profiles::{Profiles, layout_matches};

const PROFILE_PREFIX: &str = "profile:";
const TRAY_ICON_RESOURCE: u16 = 2;

thread_local! {
    static PROFILE_MENU: RefCell<Option<ProfileMenu>> = const { RefCell::new(None) };
}

pub(crate) fn show_error(message: &str) {
    let wide: Vec<_> = message.encode_utf16().chain([0]).collect();
    // SAFETY: The message buffer and title are NUL terminated and stay valid for the call.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(wide.as_ptr()),
            w!("DisplayRig"),
            MB_OK | MB_ICONERROR,
        )
    };
}

pub(crate) fn create(send: Sender<Command>) -> Result<TrayIcon> {
    let menu = Menu::new();
    let home = MenuItem::new("Open", true, None);
    let profiles = Submenu::new("Profiles", true);
    let quit = MenuItem::new("Quit", true, None);
    menu.append_items(&[&home, &profiles, &quit])?;

    // SAFETY: These queries use the system DPI and the small-icon metric indices.
    let (width, height) = unsafe {
        let dpi = GetDpiForSystem();
        (
            GetSystemMetricsForDpi(SM_CXSMICON, dpi) as u32,
            GetSystemMetricsForDpi(SM_CYSMICON, dpi) as u32,
        )
    };
    let icon = Icon::from_resource(TRAY_ICON_RESOURCE, Some((width, height)))
        .context("Could not load the DisplayRig tray icon")?;
    let tray = TrayIconBuilder::new()
        .with_tooltip("DisplayRig")
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .context("Could not create the system tray icon")?;

    PROFILE_MENU.with_borrow_mut(|menu| {
        *menu = Some(ProfileMenu {
            submenu: profiles,
            names: None,
        });
    });

    let home_id = home.id().clone();
    let quit_id = quit.id().clone();
    let tray_id = tray.id().clone();
    let menu_send = send.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        let command = if event.id == home_id {
            Command::OpenHome
        } else if event.id == quit_id {
            Command::Quit
        } else if let Some(name) = event.id.0.strip_prefix(PROFILE_PREFIX) {
            Command::PreviewProfile(name.to_owned())
        } else {
            return;
        };
        let _ = menu_send.try_send(command);
    })));
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            id,
            button,
            button_state,
            rect,
            ..
        } = event
            && id == tray_id
        {
            match (button, button_state) {
                (MouseButton::Left, MouseButtonState::Up) => {
                    let _ = send.try_send(Command::ToggleTrayBrightness(rect));
                }
                (MouseButton::Right, MouseButtonState::Down) => {
                    // tray-icon calls this on the tray window's thread before showing the menu.
                    PROFILE_MENU.with_borrow_mut(|menu| {
                        if let Some(menu) = menu {
                            let _ = menu.refresh();
                        }
                    });
                }
                _ => {}
            }
        }
    }));

    Ok(tray)
}

struct ProfileMenu {
    submenu: Submenu,
    names: Option<Vec<String>>,
}

impl ProfileMenu {
    fn refresh(&mut self) -> Result<()> {
        let profiles = Profiles::load().ok();
        let names = profiles.as_ref().map(|profiles| {
            profiles
                .ordered()
                .into_iter()
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>()
        });
        if names.is_none() || self.names != names {
            self.rebuild(names)?;
        }

        if let Some(profiles) = profiles.filter(|profiles| !profiles.entries.is_empty()) {
            let state = displays::profile_state().ok();
            for (item, saved) in self
                .submenu
                .items()
                .into_iter()
                .zip(profiles.ordered().into_iter().map(|(_, layout)| layout))
            {
                if let MenuItemKind::Check(item) = item {
                    let checked = state
                        .as_ref()
                        .is_some_and(|s| layout_matches(saved, &s.active));
                    let available = state.as_ref().is_none_or(|s| s.available(saved));
                    if item.is_enabled() != available {
                        item.set_enabled(available);
                    }
                    // Windows toggles check items on selection. Always restore the layout's state.
                    if item.is_checked() != checked {
                        item.set_checked(checked);
                    }
                }
            }
        }
        Ok(())
    }

    fn rebuild(&mut self, names: Option<Vec<String>>) -> Result<()> {
        self.names = None;
        for index in (0..self.submenu.items().len()).rev() {
            self.submenu.remove_at(index);
        }
        match names.as_deref() {
            Some([]) => self
                .submenu
                .append(&MenuItem::new("No saved profiles", false, None))?,
            Some(names) => {
                for name in names {
                    self.submenu.append(&CheckMenuItem::with_id(
                        format!("{PROFILE_PREFIX}{name}"),
                        name.replace('&', "&&"),
                        true,
                        false,
                        None,
                    ))?;
                }
            }
            None => self
                .submenu
                .append(&MenuItem::new("Profiles unavailable", false, None))?,
        }
        self.names = names;
        Ok(())
    }
}
