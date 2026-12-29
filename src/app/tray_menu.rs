//! WinUI 3 `MenuFlyout` context menu anchored to the system tray icon.
//!
//! Uses `fluent_gpui::MenuFlyout::open_standalone` for native Windows 11 Desktop Acrylic,
//! `DWMWA_CLOAK` frame-0 paint, VSync-locked Fluent glide, and cascading `MenuFlyoutSubItem`
//! (`Profiles` -> `RadioMenuFlyoutItem` per saved profile).
use async_channel::Sender;
use fluent_gpui::{MenuFlyout, MenuFlyoutItem, StandaloneMenuHandle};
use gpui::App;
use tray_icon::Rect;

use crate::app::Command;
use crate::app::theme::ThemeChoice;
use crate::displays;
use crate::profiles::{Profiles, layout_matches};

const ICON_SETTINGS: char = '\u{e713}';
const ICON_PROFILES: char = '\u{e8fd}';
const ICON_QUIT: char = '\u{e711}';

const ID_OPEN_HOME: usize = 1;
const ID_QUIT: usize = 2;
const ID_EMPTY: usize = 3;
const ID_PROFILE_BASE: usize = 100;

fn build_menu_items(
    profiles: Option<&Profiles>,
    state: Option<&displays::ProfileState>,
) -> (Vec<MenuFlyoutItem>, Vec<String>) {
    let mut profile_names = Vec::new();
    let mut profile_items = Vec::new();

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
                let id = ID_PROFILE_BASE + profile_names.len();
                profile_names.push(name.clone());
                let mut item = MenuFlyoutItem::radio(id, name.clone(), in_use);
                if !available {
                    item = item.disabled().accelerator(tr!("disconnected"));
                }
                profile_items.push(item);
            }
        }
        Some(_) => {
            profile_items.push(MenuFlyoutItem::new(ID_EMPTY, tr!("no_profiles")).disabled());
        }
        None => {
            profile_items
                .push(MenuFlyoutItem::new(ID_EMPTY, tr!("profiles_unavailable")).disabled());
        }
    }

    let items = vec![
        MenuFlyoutItem::new(ID_OPEN_HOME, tr!("settings")).icon(ICON_SETTINGS),
        MenuFlyoutItem::sub_menu(tr!("profiles"), profile_items).icon(ICON_PROFILES),
        MenuFlyoutItem::separator(),
        MenuFlyoutItem::new(ID_QUIT, tr!("quit")).icon(ICON_QUIT),
    ];
    (items, profile_names)
}

pub(in crate::app) fn open(
    anchor: Rect,
    profiles: Option<&Profiles>,
    state: Option<&displays::ProfileState>,
    theme: ThemeChoice,
    send: Sender<Command>,
    on_close: impl Fn(&mut App) + 'static,
    cx: &mut App,
) -> StandaloneMenuHandle {
    let (items, profile_names) = build_menu_items(profiles, state);
    let left = anchor.position.x as i32;
    let top = anchor.position.y as i32;
    let rect = (
        left,
        top,
        left + anchor.size.width as i32,
        top + anchor.size.height as i32,
    );
    let light = match theme {
        ThemeChoice::Light => Some(true),
        ThemeChoice::Dark => Some(false),
        ThemeChoice::System => None,
    };
    MenuFlyout::open_standalone(
        tr!("brand"),
        items,
        rect,
        light,
        move |id, _| {
            let command = match id {
                ID_OPEN_HOME => Some(Command::OpenHome),
                ID_QUIT => Some(Command::Quit),
                id if id >= ID_PROFILE_BASE => profile_names
                    .get(id - ID_PROFILE_BASE)
                    .cloned()
                    .map(Command::PreviewProfile),
                _ => None,
            };
            if let Some(command) = command {
                let _ = send.try_send(command);
            }
        },
        on_close,
        cx,
    )
}
