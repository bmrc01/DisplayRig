use super::MaterialTokens;
#[cfg(any(windows, test))]
use super::SystemMaterial;
use gpui::{Bounds, IntoElement, RenderImage, Rgba, canvas, point, prelude::*, px, rgba, size};
use std::sync::{Arc, LazyLock};

/// What the window actually received. DWM supplies live blur but exposes
/// only one transient backdrop, so its Base/Thin adjustment is drawn by GPUI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MaterialSurface {
    Solid(Rgba),
    Mica,
    DwmAcrylic { tint: Rgba, native_border: bool },
}

impl MaterialSurface {
    #[cfg(any(windows, test))]
    pub(super) fn dwm_acrylic(material: SystemMaterial, light: bool, native_border: bool) -> Self {
        // Balance WinUI's luminosity target with live blur and chroma over
        // Windows 11's DWM transient ramp (measured 54..146 dark, 135..227
        // light). Source-over attenuates both luminosity and chroma, so keep
        // Base opacity moderate (50% dark / 60% light) while keeping text
        // contrast high and separating Base clearly from Thin.
        let color = match (material, light) {
            (SystemMaterial::DesktopAcrylic, false) => 0x1c1c1c80,
            (SystemMaterial::DesktopAcrylic, true) => 0xffffff99,
            (SystemMaterial::DesktopAcrylicThin, false) => 0x0000003e,
            (SystemMaterial::DesktopAcrylicThin, true) => 0,
            _ => unreachable!("only Acrylic uses the DWM transient backdrop"),
        };
        Self::DwmAcrylic {
            tint: rgba(color),
            native_border,
        }
    }

    pub fn is_native(self) -> bool {
        !matches!(self, Self::Solid(_))
    }

    pub fn background(self) -> Rgba {
        match self {
            Self::Solid(color) | Self::DwmAcrylic { tint: color, .. } => color,
            Self::Mica => rgba(0),
        }
    }

    /// Reserve the same inset when DWM already paints the single outer stroke.
    pub fn flyout_stroke(self, light: bool) -> Rgba {
        if matches!(
            self,
            Self::DwmAcrylic {
                native_border: true,
                ..
            }
        ) {
            rgba(0)
        } else {
            MaterialTokens::for_theme(light).flyout_stroke
        }
    }

    /// Insert as the first child of the window surface, below all controls.
    pub fn grain(self) -> Option<impl IntoElement> {
        matches!(self, Self::DwmAcrylic { .. }).then(|| {
            canvas(
                |_, _, _| (),
                |bounds, (), window, _| {
                    // A texel is one physical pixel, including at fractional DPI.
                    let side = px(TILE as f32 / window.scale_factor());
                    let mut y = bounds.top();
                    while y < bounds.bottom() {
                        let mut x = bounds.left();
                        while x < bounds.right() {
                            let tile = Bounds::new(point(x, y), size(side, side));
                            let _ = window.paint_image(
                                bounds,
                                tile,
                                Default::default(),
                                GRAIN.clone(),
                                0,
                                false,
                            );
                            x += side;
                        }
                        y += side;
                    }
                },
            )
            .absolute()
            .inset_0()
        })
    }
}

// WinUI AcrylicBrush uses a tiled 256px grayscale texture at 2% opacity.
// Generate the six-tone distribution once so grain stays still across frames.
const TILE: u32 = 256;
static GRAIN: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
    let mut seed = 0x51ed_270bu32;
    let pixels = image::RgbaImage::from_fn(TILE, TILE, |_, _| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let gray = match seed % 100 {
            0..=1 => 0,
            2..=15 => 51,
            16..=49 => 102,
            50..=83 => 153,
            84..=97 => 204,
            _ => 255,
        };
        image::Rgba([gray, gray, gray, 5])
    });
    Arc::new(RenderImage::new([image::Frame::new(pixels)]))
});

#[cfg(test)]
mod tests {
    use super::*;
    use SystemMaterial::{DesktopAcrylic as Base, DesktopAcrylicThin as Thin};

    #[test]
    fn dwm_correction_retains_live_blur_and_separates_base_from_thin() {
        for light in [false, true] {
            let base = MaterialSurface::dwm_acrylic(Base, light, false);
            let thin = MaterialSurface::dwm_acrylic(Thin, light, false);
            assert!(base.background().a < 1.);
            assert!(base.background().a > thin.background().a);
            assert!(base.grain().is_some() && thin.grain().is_some());
            let solid = MaterialSurface::Solid(Base.fallback(MaterialTokens::for_theme(light)));
            assert_eq!(solid.background().a, 1.);
            assert!(solid.grain().is_none());
        }
        assert!(MaterialSurface::Mica.grain().is_none());
    }

    #[test]
    fn base_preserves_chroma_and_stays_legible_across_dwm_ramp() {
        for (light, ramp, range) in [
            (false, [54., 100., 146.], 38.0..=92.0),
            (true, [135., 181., 227.], 200.0..=250.0),
        ] {
            let tint = MaterialSurface::dwm_acrylic(Base, light, false).background();
            assert!(
                tint.a <= 0.65,
                "light={light}: overlay alpha {} would wash out live blur and chroma",
                tint.a
            );
            for dwm in ramp {
                let actual = dwm + (tint.r * 255. - dwm) * tint.a;
                assert!(
                    range.contains(&actual),
                    "light={light} dwm={dwm}: composite {actual} outside {range:?}"
                );
            }
        }
    }

    #[test]
    fn flyout_has_only_one_stroke() {
        for (light, stroke) in [(false, 0x00000033), (true, 0x0000000f)] {
            let client = MaterialSurface::dwm_acrylic(Base, light, false);
            let native = MaterialSurface::dwm_acrylic(Base, light, true);
            assert_eq!(client.flyout_stroke(light), rgba(stroke));
            assert_eq!(native.flyout_stroke(light).a, 0.);
        }
    }

    #[test]
    fn grain_is_neutral_with_two_percent_opacity() {
        let pixels = GRAIN.as_bytes(0).unwrap();
        assert_eq!(pixels.len(), 256 * 256 * 4);
        let mut sum = 0.;
        let mut squares = 0.;
        for pixel in pixels.chunks_exact(4) {
            assert_eq!(pixel, [pixel[0], pixel[0], pixel[0], 5]);
            let sample = f64::from(pixel[0]);
            sum += sample;
            squares += sample * sample;
        }
        let count = (pixels.len() / 4) as f64;
        let mean = sum / count;
        let deviation = (squares / count - mean * mean).sqrt();
        assert!((mean - 128.).abs() < 1.);
        assert!((deviation - 52.8).abs() < 1.);
    }
}
