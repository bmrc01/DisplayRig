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
        UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GetWindowLongPtrW, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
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
        // SAFETY: This DWM capability query has no preconditions.
        && unsafe { DwmIsCompositionEnabled() }.is_ok_and(|x| x.as_bool());
    CACHE.with(|cell| cell.set(Some((now, allowed))));
    allowed
}

fn set<T>(hwnd: HWND, attr: DWMWINDOWATTRIBUTE, value: &T) -> bool {
    // SAFETY: The handle is borrowed from the live GPUI window, and DWM reads an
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

pub(super) fn apply(
    material: SystemMaterial,
    window: &Window,
    light: bool,
) -> Option<MaterialSurface> {
    let hwnd = hwnd(window)?;
    // GPUI paints a custom title bar, but DWM owns native caption buttons.
    // Keep their theme in sync even when going back to an opaque surface.
    set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &i32::from(!light));
    // GPUI's legacy HWND swapchain ignores alpha, so a backdrop would appear black.
    // SAFETY: The handle belongs to this live GPUI window.
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    let popup = ex_style & WS_EX_TOOLWINDOW.0 != 0;
    if popup {
        set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
        // Restore GPUI's popup default on material changes, including solid fallback.
        set(hwnd, DWMWA_BORDER_COLOR, &DWMWA_COLOR_NONE);
    }
    if material == SystemMaterial::Solid
        || ex_style & WS_EX_NOREDIRECTIONBITMAP.0 == 0
        || !effects_allowed()
    {
        clear_backdrop(hwnd, window);
        return None;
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

    // gpui-pre-d3d11 0.3.16 owns the lower DirectComposition target.
    // The upper target would cover GPUI, so use DWM for the live blur.
    let kind = match material {
        SystemMaterial::Solid => DWMSBT_NONE,
        SystemMaterial::Mica => DWMSBT_MAINWINDOW,
        SystemMaterial::MicaAlt => DWMSBT_TABBEDWINDOW,
        SystemMaterial::DesktopAcrylic | SystemMaterial::DesktopAcrylicThin => {
            DWMSBT_TRANSIENTWINDOW
        }
    };
    // Setting the final type must be last: GPUI's Mica mode sets a DWM
    // backdrop of its own, but we only use it to preserve the scene alpha.
    // DirectComposition covers the client area. Extending the frame here
    // would draw native caption glyphs over GPUI's custom title bar.
    let applied = set(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &kind) && backdrop(hwnd) == Some(kind);
    if !applied {
        clear_backdrop(hwnd, window);
        return None;
    }
    if kind == DWMSBT_TRANSIENTWINDOW {
        // GPUI extends the client over the caption, but leaves a narrow
        // non-client strip on the other three sides. Without a DWM stroke
        // those pixels show the unadjusted backdrop. COLORREF has no alpha.
        let native_border = popup && {
            let tokens = MaterialTokens::for_theme(light);
            let [r, g, b, _] = u32::from(tokens.base.blend(tokens.flyout_stroke)).to_be_bytes();
            set(hwnd, DWMWA_BORDER_COLOR, &u32::from_le_bytes([r, g, b, 0]))
        };
        Some(MaterialSurface::dwm_acrylic(material, light, native_border))
    } else {
        Some(MaterialSurface::Mica)
    }
}

fn backdrop(hwnd: HWND) -> Option<DWM_SYSTEMBACKDROP_TYPE> {
    let mut kind = DWMSBT_NONE;
    // SAFETY: DWM synchronously writes a single DWMWA_SYSTEMBACKDROP_TYPE value.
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
    set(hwnd, DWMWA_CAPTION_COLOR, &DWMWA_COLOR_DEFAULT);
}
