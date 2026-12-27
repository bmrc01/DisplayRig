use super::*;
use gpui::WindowBackgroundAppearance as Background;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use std::time::{Duration, Instant};
use windows::{
    UI::ViewManagement::{AccessibilitySettings, UISettings},
    Win32::{
        Foundation::HWND,
        Graphics::Dwm::*,
        UI::{
            Controls::MARGINS,
            WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongPtrW, WS_EX_NOREDIRECTIONBITMAP},
        },
    },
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
    // Suppress DWM's native caption fill before extending the frame so
    // Windows' "Show accent color on title bars and window borders" setting
    // does not paint an accent strip across the top of the client area while
    // preserving the outer accent border.
    set(hwnd, DWMWA_CAPTION_COLOR, &DWMWA_COLOR_NONE);

    if let Some(tokens) = material.acrylic_tokens(light) {
        if apply_composition_acrylic(hwnd, tokens) {
            return true;
        }
        // Fallback to inbox DWM transient Acrylic if Composition HostBackdrop is unavailable.
        composition::detach(hwnd);
        set(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &0i32);
    } else {
        composition::detach(hwnd);
        set(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &0i32);
    }

    let kind = match material {
        SystemMaterial::Solid => DWMSBT_NONE,
        SystemMaterial::Mica => DWMSBT_MAINWINDOW,
        SystemMaterial::MicaAlt => DWMSBT_TABBEDWINDOW,
        SystemMaterial::DesktopAcrylic | SystemMaterial::DesktopAcrylicThin => DWMSBT_TRANSIENTWINDOW,
    };
    // Setting the final type must be last: GPUI's Mica mode sets a DWM
    // backdrop of its own, but we only use it to preserve the scene alpha.
    let applied = ensure_backdrop_frame(hwnd)
        && set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &kind)
        && backdrop(hwnd) == Some(kind);
    if applied
        && matches!(
            material,
            SystemMaterial::DesktopAcrylic | SystemMaterial::DesktopAcrylicThin
        )
    {
        set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
    }
    if !applied {
        clear_backdrop(hwnd, window);
    }
    applied
}

fn apply_composition_acrylic(hwnd: HWND, tokens: AcrylicTokens) -> bool {
    if !ensure_backdrop_frame(hwnd) {
        return false;
    }
    // Disable DWM's own system backdrop so our WinUI-recipe Composition
    // HostBackdropBrush renders cleanly in the non-topmost visual slot.
    set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &DWMSBT_NONE);
    if !set(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &1i32) {
        return false;
    }
    set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
    composition::apply(hwnd, tokens)
}

/// DirectComposition (`WS_EX_NOREDIRECTIONBITMAP`) windows already composite
/// backdrops edge-to-edge without `DwmExtendFrameIntoClientArea(-1)`. Calling
/// it on them causes DWM to paint native 32px caption glyphs over GPUI's
/// custom `TitleBar`. Only extend the frame for legacy non-DComp windows.
fn ensure_backdrop_frame(hwnd: HWND) -> bool {
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    if (ex_style & WS_EX_NOREDIRECTIONBITMAP.0) != 0 {
        true
    } else {
        frame(hwnd, -1)
    }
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
    composition::detach(hwnd);
    // Disable the GPUI alpha clear before removing the DWM surface.
    window.set_background_appearance(Background::Opaque);
    set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &DWMSBT_NONE);
    set(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &0i32);
    set(hwnd, DWMWA_CAPTION_COLOR, &DWMWA_COLOR_DEFAULT);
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
