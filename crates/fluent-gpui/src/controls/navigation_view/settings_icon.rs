use std::time::{Duration, Instant};

use gpui::{App, Transformation, Window, prelude::*, px, radians, svg};

use super::NavigationTheme;

/// Gallery-style Settings motion. Keep one per navigation host and invoke
/// even on reselection. The caller invalidates its view on navigation.
#[derive(Default)]
pub struct SettingsIcon {
    started: Option<Instant>,
}

impl SettingsIcon {
    pub fn invoke(&mut self, cx: &App) {
        self.started = (!cx.reduce_motion()).then(Instant::now);
    }

    // AnimatedSettingsVisualSource.cpp (WinUI 68e78f22), PressedToNormal
    // and PressedToPointerOver. The Gallery restarts this segment on invoke.
    fn angle(&mut self, now: Instant, reduced: bool) -> Option<f32> {
        let elapsed = now.saturating_duration_since(self.started?);
        const DURATION: Duration = Duration::from_millis(650);
        if reduced || elapsed >= DURATION {
            self.started = None;
            return None;
        }
        // Invert x(t) = t³ for cubic-bezier(0,0,0,1).
        let t = (elapsed.as_secs_f32() / DURATION.as_secs_f32()).cbrt();
        Some(-20. + 380. * (3. * t * t - 2. * t * t * t))
    }

    pub fn icon(
        &mut self,
        theme: NavigationTheme,
        window: &mut Window,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let angle = self.angle(Instant::now(), cx.reduce_motion());
        if angle.is_some() {
            window.request_animation_frame();
        }
        // Shared with the Gallery, licensed alongside the SVG.
        svg()
            .data(include_bytes!(
                "../../../examples/assets/fluent-settings-16.svg"
            ))
            .size(px(16.))
            .text_color(theme.text)
            .with_transformation(Transformation::rotate(radians(
                angle.unwrap_or_default().to_radians(),
            )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_release_curve_stops_and_reduced_motion_cancels() {
        let t = Instant::now();
        let mut gear = SettingsIcon::default();
        assert_eq!(gear.angle(t, false), None);
        gear.started = Some(t);
        assert_eq!(gear.angle(t, false), Some(-20.));
        assert_eq!(
            gear.angle(t + Duration::from_micros(81250), false),
            Some(170.)
        );
        assert_eq!(gear.angle(t + Duration::from_millis(650), false), None);
        assert!(gear.started.is_none());
        gear.started = Some(t);
        assert_eq!(gear.angle(t, true), None);
        assert_eq!(gear.angle(t, false), None);
    }
}
