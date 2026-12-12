use super::*;
use gpui::WindowBackgroundAppearance as Background;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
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
    let contrast = AccessibilitySettings::new().and_then(|a| a.HighContrast());
    let effects = UISettings::new().and_then(|s| s.AdvancedEffectsEnabled());
    matches!(contrast, Ok(false))
        && matches!(effects, Ok(true))
        && unsafe { DwmIsCompositionEnabled() }.is_ok_and(|x| x.as_bool())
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
    if material == SystemMaterial::Solid || !effects_allowed() {
        set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &DWMSBT_NONE);
        frame(hwnd, 0);
        window.set_background_appearance(Background::Opaque);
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
    set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &i32::from(!light));
    if frame(hwnd, -1) && set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &kind) {
        true
    } else {
        set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &DWMSBT_NONE);
        frame(hwnd, 0);
        window.set_background_appearance(Background::Opaque);
        false
    }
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
