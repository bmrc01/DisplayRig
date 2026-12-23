use super::*;
use gpui::WindowBackgroundAppearance as Background;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use std::time::{Duration, Instant};
use windows::{
    UI::ViewManagement::{AccessibilitySettings, UISettings},
    Win32::{Foundation::HWND, Graphics::Dwm::*, UI::Controls::MARGINS},
};

pub(super) fn hwnd(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as _)),
        _ => None,
    }
}

// Desktop composition and high contrast are queried, not changed.
pub(crate) fn effects_allowed() -> bool {
    const EFFECTS_TTL: Duration = Duration::from_secs(2);
    thread_local! {
        static CACHE: Cell<Option<(Instant, bool)>> = const { Cell::new(None) };
    }
    let now = Instant::now();
    if let Some((at, allowed)) = CACHE.with(Cell::get)
        && now.saturating_duration_since(at) < EFFECTS_TTL
    {
        return allowed;
    }
    let contrast = AccessibilitySettings::new().and_then(|a| a.HighContrast());
    let effects = UISettings::new().and_then(|s| s.AdvancedEffectsEnabled());
    let allowed = matches!(contrast, Ok(false))
        && matches!(effects, Ok(true))
        && unsafe { DwmIsCompositionEnabled() }.is_ok_and(|x| x.as_bool());
    CACHE.with(|cell| cell.set(Some((now, allowed))));
    allowed
}

fn set<T>(hwnd: HWND, attr: DWMWINDOWATTRIBUTE, value: &T) -> bool {
    // The handle is borrowed from the live GPUI window, and DWM reads an
    // exactly sized value synchronously.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attr,
            (value as *const T).cast(),
            std::mem::size_of::<T>() as u32,
        )
    }
    .is_ok()
}

pub fn apply(material: SystemMaterial, window: &Window, light: bool) -> bool {
    let Some(hwnd) = hwnd(window) else {
        return false;
    };
    let kind = match material {
        SystemMaterial::Solid => DWMSBT_NONE,
        SystemMaterial::Mica => DWMSBT_MAINWINDOW,
        SystemMaterial::MicaAlt => DWMSBT_TABBEDWINDOW,
        SystemMaterial::DesktopAcrylic => DWMSBT_TRANSIENTWINDOW,
    };
    // GPUI paints a custom title bar, but DWM owns native caption buttons.
    // Keep their theme in sync even when going back to an opaque surface.
    set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &i32::from(!light));
    if material == SystemMaterial::Solid || !effects_allowed() {
        clear_backdrop(hwnd, window);
        return false;
    }
    // Clear the legacy Windows accent policy first. GPUI's Transparent
    // mode would set ACCENT_ENABLE_TRANSPARENTGRADIENT, which competes
    // with DWM's system backdrop. Non-opaque Mica modes retain scene alpha.
    window.set_background_appearance(Background::Opaque);
    window.set_background_appearance(if material == SystemMaterial::MicaAlt {
        Background::MicaAltBackdrop
    } else {
        Background::MicaBackdrop
    });
    // Setting the final type must be last: GPUI's Mica mode sets a DWM
    // backdrop of its own, but we only use it to preserve the scene alpha.
    let applied = frame(hwnd, -1)
        && set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &kind)
        && backdrop(hwnd) == Some(kind);
    if applied && material == SystemMaterial::DesktopAcrylic {
        set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
    }
    if !applied {
        clear_backdrop(hwnd, window);
    }
    applied
}

fn backdrop(hwnd: HWND) -> Option<DWM_SYSTEMBACKDROP_TYPE> {
    let mut kind = DWMSBT_NONE;
    // DWM synchronously writes a single DWMWA_SYSTEMBACKDROP_TYPE value.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&mut kind as *mut DWM_SYSTEMBACKDROP_TYPE).cast(),
            std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        )
    }
    .ok()
    .map(|_| kind)
}

fn clear_backdrop(hwnd: HWND, window: &Window) {
    // Disable the GPUI alpha clear before removing the DWM surface.
    window.set_background_appearance(Background::Opaque);
    set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &DWMSBT_NONE);
    frame(hwnd, 0);
}

fn frame(hwnd: HWND, inset: i32) -> bool {
    let margins = MARGINS {
        cxLeftWidth: inset,
        cxRightWidth: inset,
        cyTopHeight: inset,
        cyBottomHeight: inset,
    };
    unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) }.is_ok()
}
