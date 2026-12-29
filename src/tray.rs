//! Notification icon and native error messages.
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use async_channel::Sender;
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MessageBoxW, SM_CXSMICON, SM_CYSMICON,
};
use windows::core::PCWSTR;

use crate::app::Command;

const TRAY_ICON_RESOURCE: u16 = 2;

pub(crate) fn show_error(message: &str) {
    let title: Vec<_> = tr!("brand").encode_utf16().chain([0]).collect();
    let wide: Vec<_> = message.encode_utf16().chain([0]).collect();
    // SAFETY: The message buffer and title are NUL terminated and stay valid for the call.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(wide.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR,
        )
    };
}

pub(crate) fn create(send: Sender<Command>) -> Result<TrayIcon> {
    // SAFETY: These queries use the system DPI and the small-icon metric indices.
    let (width, height) = unsafe {
        let dpi = GetDpiForSystem();
        (
            GetSystemMetricsForDpi(SM_CXSMICON, dpi) as u32,
            GetSystemMetricsForDpi(SM_CYSMICON, dpi) as u32,
        )
    };
    let icon =
        Icon::from_resource(TRAY_ICON_RESOURCE, Some((width, height))).context(tr!("tray_icon"))?;
    let tray = TrayIconBuilder::new()
        .with_tooltip(tr!("brand"))
        .with_icon(icon)
        .with_menu_on_left_click(false)
        .build()
        .context(tr!("tray_create"))?;

    let tray_id = tray.id().clone();
    let suppress_next_left_up = AtomicBool::new(false);
    TrayIconEvent::set_event_handler(Some(move |event| match event {
        TrayIconEvent::DoubleClick {
            id,
            button: MouseButton::Left,
            ..
        } if id == tray_id => {
            suppress_next_left_up.store(true, Ordering::Relaxed);
            let _ = send.try_send(Command::OpenHome);
        }
        TrayIconEvent::Click {
            id,
            button,
            button_state,
            rect,
            ..
        } if id == tray_id => match (button, button_state) {
            (MouseButton::Left, MouseButtonState::Down) => {
                suppress_next_left_up.store(false, Ordering::Relaxed);
            }
            (MouseButton::Left, MouseButtonState::Up) => {
                if !suppress_next_left_up.swap(false, Ordering::Relaxed) {
                    let _ = send.try_send(Command::ToggleTrayBrightness(rect));
                }
            }
            (MouseButton::Right, MouseButtonState::Up) => {
                let _ = send.try_send(Command::ToggleTrayMenu(rect));
            }
            _ => {}
        },
        _ => {}
    }));

    Ok(tray)
}
