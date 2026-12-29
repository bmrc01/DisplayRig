//! Source-backed paint and system backdrops. In-window GPUI paint never claims
//! to blur the rendered scene; native material is applied to HWNDs only.
use gpui::{Rgba, Window};

mod surface;
pub use surface::MaterialSurface;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AcrylicTokens {
    pub tint: Rgba,
    pub tint_opacity: f32,
    pub luminosity_opacity: f32,
    pub fallback: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialTokens {
    pub combo: AcrylicTokens,
    pub tooltip: AcrylicTokens,
    pub desktop_fallback: AcrylicTokens,
    pub flyout_stroke: Rgba,
    pub base: Rgba,
    pub base_alt: Rgba,
    pub layer: Rgba,
    pub smoke: Rgba,
    pub dialog_top: Rgba,
}

impl MaterialTokens {
    pub fn for_theme(light: bool) -> Self {
        crate::generated::materials::winui_materials(light)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SystemMaterial {
    #[default]
    Solid,
    /// Native Windows 11 Mica (`DWMSBT_MAINWINDOW`, WinUI `MicaKind::Base`).
    Mica,
    /// Native Windows 11 Mica Alt (`DWMSBT_TABBEDWINDOW`, WinUI `MicaKind::BaseAlt`).
    MicaAlt,
    /// WinUI 3 `DesktopAcrylicKind::Base` (higher luminosity opacity, calm legibility).
    DesktopAcrylic,
    /// WinUI 3 `DesktopAcrylicKind::Thin` (lighter, airier frosted glass).
    DesktopAcrylicThin,
}

impl SystemMaterial {
    /// Apply an OS backdrop to this window. Returns false whenever the caller
    /// should draw its opaque fallback instead. Call on setup or a change of
    /// requested material/system appearance, not for each individual element.
    pub fn apply(self, window: &Window, light: bool) -> bool {
        self.apply_surface(window, light).is_native()
    }

    /// Configure the window and return the matching GPUI background. Keep the
    /// result with the window and render its grain before the foreground content.
    pub fn apply_surface(self, window: &Window, light: bool) -> MaterialSurface {
        #[cfg(windows)]
        if let Some(surface) = platform::apply(self, window, light) {
            return surface;
        }
        #[cfg(not(windows))]
        let _ = window;
        MaterialSurface::Solid(self.fallback(MaterialTokens::for_theme(light)))
    }

    /// WinUI Desktop Acrylic recipe (Base or Thin) for the given theme.
    pub fn acrylic_tokens(self, light: bool) -> Option<AcrylicTokens> {
        let base = MaterialTokens::for_theme(light).desktop_fallback;
        match self {
            Self::DesktopAcrylic => Some(base),
            Self::DesktopAcrylicThin => Some(AcrylicTokens {
                luminosity_opacity: if light { 0.44 } else { 0.64 },
                ..base
            }),
            Self::Solid | Self::Mica | Self::MicaAlt => None,
        }
    }

    pub fn fallback(self, tokens: MaterialTokens) -> Rgba {
        match self {
            Self::Solid | Self::Mica => tokens.base,
            Self::MicaAlt => tokens.base_alt,
            Self::DesktopAcrylic | Self::DesktopAcrylicThin => tokens.desktop_fallback.fallback,
        }
    }
}

#[cfg(windows)]
mod platform;

#[cfg(windows)]
pub(crate) fn native_materials_available() -> bool {
    platform::effects_allowed()
}

#[cfg(windows)]
pub(crate) fn native_hwnd(window: &Window) -> Option<windows::Win32::Foundation::HWND> {
    platform::hwnd(window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_backed_materials_are_not_interchangeable() {
        let dark = MaterialTokens::for_theme(false);
        let light = MaterialTokens::for_theme(true);
        assert_eq!(dark.combo, dark.tooltip);
        assert_eq!(dark.combo.tint_opacity, 0.15);
        assert_eq!(light.combo.luminosity_opacity, 0.85);
        assert_ne!(dark.combo.fallback, light.combo.fallback);
        assert_ne!(dark.base, dark.base_alt);
        assert_eq!(dark.smoke, gpui::rgba(0x0000004d));
        assert_eq!(
            SystemMaterial::DesktopAcrylic.fallback(light),
            light.desktop_fallback.fallback
        );
        assert_eq!(
            SystemMaterial::DesktopAcrylicThin.fallback(dark),
            dark.desktop_fallback.fallback
        );
    }

    #[test]
    fn desktop_acrylic_thin_is_more_translucent_than_base() {
        for light in [false, true] {
            let base = SystemMaterial::DesktopAcrylic
                .acrylic_tokens(light)
                .expect("base tokens");
            let thin = SystemMaterial::DesktopAcrylicThin
                .acrylic_tokens(light)
                .expect("thin tokens");
            assert_eq!(base.tint, thin.tint);
            assert_eq!(base.tint_opacity, thin.tint_opacity);
            assert_eq!(base.fallback, thin.fallback);
            assert!(
                thin.luminosity_opacity < base.luminosity_opacity,
                "light={light}: thin luminosity {} should be less than base {}",
                thin.luminosity_opacity,
                base.luminosity_opacity
            );
            assert!(SystemMaterial::Mica.acrylic_tokens(light).is_none());
            assert!(SystemMaterial::MicaAlt.acrylic_tokens(light).is_none());
            assert!(SystemMaterial::Solid.acrylic_tokens(light).is_none());
        }
    }
}
