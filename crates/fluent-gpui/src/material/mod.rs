//! Source-backed paint and system backdrops. In-window GPUI paint never claims
//! to blur the rendered scene; native material is applied to HWNDs only.
use gpui::{Rgba, Window};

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
    Mica,
    MicaAlt,
    DesktopAcrylic,
}

impl SystemMaterial {
    /// Apply an OS backdrop to this window. Returns false whenever the caller
    /// should draw its opaque fallback instead. Call on setup or a change of
    /// requested material/system appearance, not for each individual element.
    pub fn apply(self, window: &Window, light: bool) -> bool {
        #[cfg(windows)]
        {
            platform::apply(self, window, light)
        }
        #[cfg(not(windows))]
        {
            let _ = (self, window, light);
            false
        }
    }

    pub fn fallback(self, tokens: MaterialTokens) -> Rgba {
        match self {
            Self::Solid | Self::Mica => tokens.base,
            Self::MicaAlt => tokens.base_alt,
            Self::DesktopAcrylic => tokens.desktop_fallback.fallback,
        }
    }
}

#[cfg(windows)]
mod platform;

#[cfg(windows)]
pub(crate) fn native_materials_available() -> bool {
    platform::effects_allowed()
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
    }
}
