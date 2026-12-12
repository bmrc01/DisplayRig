use std::{cell::RefCell, time::Instant};

use gpui::{App, Bounds, Rgba, Window, canvas, fill, point, prelude::*, px, size};

use super::{Action, NavigationTheme};
use crate::generated::animated_tracks::ANIMATED_GLOBAL_NAVIGATION_BUTTON_VISUAL_SOURCE as SOURCE;
use crate::primitives::interaction::InteractionVisualState as State;
use crate::{Button, ButtonTheme, ButtonVariant};

// WinUI Gallery v3.0.4 (71b5f04d), MainWindow.xaml and MainWindow.xaml.cs:
// PaneToggleRequested only flips IsPaneOpen. TitleBar_themeresources.xaml
// drives AnimatedGlobalNavigationButtonVisualSource from Button.CommonStates.
pub(super) fn button(theme: NavigationTheme, action: Option<Action>, height: f32) -> Button {
    let mut colors = if theme.pane.r > 0.5 {
        ButtonTheme::light()
    } else {
        ButtonTheme::dark()
    };
    colors.subtle.foreground = theme.text;
    colors.subtle.hover = theme.hover;
    Button::new("pane-toggle", "")
        .variant(ButtonVariant::Subtle)
        .theme(colors)
        .enabled(action.is_some())
        .state_icon(|state, color| PaneIcon { state, color }.into_any_element())
        .customize(move |el| {
            use crate::generated::title_bar as metrics;
            el.aria_label("Toggle navigation pane")
                .m(px(metrics::PANE_MARGIN))
                .w(px(metrics::PANE_WIDTH))
                .h(px(height - 2. * metrics::PANE_MARGIN))
                .p_0()
        })
        .when_some(action, |button, action| {
            button.on_click(move |_, w, cx| action(w, cx))
        })
}

// AnimatedGlobalNavigationButtonVisualSource.cpp, 48-unit composition in a
// 16 DIP slot. ContainerShape_0/1 use pivots at +/-7.5, with radius
// 0.5 scaled by 3 around each pivot. Join the caps with a filled stroke.
fn width(position: f32) -> f32 {
    let x = |name| SOURCE.track(name).unwrap().sample(position)[0];
    let right = x("OffsetVector2Animation_0") + 7.5 + 1.5;
    let left = x("OffsetVector2Animation_1") - 7.5 - 1.5;
    (right - left) / 3.
}

struct Segment {
    started: Instant,
    range: [f32; 2],
    correction: f32,
}

impl Segment {
    fn sample(&self, now: Instant) -> (f32, bool) {
        let [start, end] = self.range;
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        let progress = elapsed / (SOURCE.duration() * (end - start));
        if progress >= 1. {
            return (width(end), false);
        }
        let position = start + (end - start) * progress;
        let length = width(position);
        if self.correction == 0. {
            return (length, true);
        }
        // Fade with the actual travel so a quick release can't amplify
        // the source overshoot or paint outside the icon slot.
        let remaining = ((width(end) - length) / (width(end) - width(start))).clamp(0., 1.);
        (length + self.correction * remaining, true)
    }
}

#[derive(Default)]
struct Motion {
    hovered: bool,
    pressed: bool,
    segment: Option<Segment>,
}

impl Motion {
    fn update(&mut self, state: State, now: Instant, reduced: bool) -> (f32, bool) {
        let pressed = matches!(state, State::Pressed);
        let hovered = matches!(state, State::PointerOver);
        if reduced || matches!(state, State::Disabled) {
            self.segment = None;
        } else if self.pressed != pressed {
            // Both hover-only segments are static. Moving off the button
            // after releasing it must not interrupt the rebound.
            let (start, end) = match (pressed, self.hovered, hovered) {
                (true, true, _) => ("PointerOverToPressed_Start", "PointerOverToPressed_End"),
                (true, false, _) => ("NormalToPressed_Start", "NormalToPressed_End"),
                (false, _, true) => ("PressedToPointerOver_Start", "PressedToPointerOver_End"),
                (false, _, false) => ("PressedToNormal_Start", "PressedToNormal_End"),
            };
            let range = SOURCE.segment(start, end).unwrap();
            // Decay any difference from the interrupted pose over this segment.
            let correction = self
                .segment
                .as_ref()
                .map_or(0., |previous| previous.sample(now).0 - width(range[0]));
            self.segment = Some(Segment {
                started: now,
                range,
                correction,
            });
        }
        self.hovered = hovered;
        self.pressed = pressed;
        if let Some(segment) = &self.segment {
            let frame = segment.sample(now);
            if !frame.1 {
                self.segment = None;
            }
            return frame;
        }
        let resting = if pressed {
            SOURCE
                .segment("NormalToPressed_Start", "NormalToPressed_End")
                .unwrap()[1]
        } else {
            0.
        };
        (width(resting), false)
    }
}

#[derive(IntoElement)]
struct PaneIcon {
    state: State,
    color: Rgba,
}

impl RenderOnce for PaneIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let motion = window.use_keyed_state("pane-icon-motion", cx, |_, _| {
            RefCell::new(Motion::default())
        });
        let (length, running) =
            motion
                .read(cx)
                .borrow_mut()
                .update(self.state, Instant::now(), cx.reduce_motion());
        if running {
            window.request_animation_frame();
        }
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                for y in [2., 7., 12.] {
                    let origin = bounds.origin + point(px((16. - length) / 2.), px(y));
                    let rect = Bounds::new(origin, size(px(length), px(1.)));
                    window.paint_quad(fill(rect, self.color).corner_radii(px(0.5)));
                }
            },
        )
        .size(px(16.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn hover_is_static_and_both_release_paths_rebound_then_stop() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        for idle in [State::Normal, State::PointerOver] {
            let mut motion = Motion::default();
            let (rest, active) = motion.update(idle, t, false);
            assert!(!active);
            assert!((rest - 15.).abs() < 0.01);
            assert!(motion.update(State::Pressed, t, false).1);
            let (mid, active) = motion.update(State::Pressed, at(75), false);
            assert!(active && mid < rest);
            let (held, active) = motion.update(State::Pressed, at(151), false);
            assert!(!active && (held - 8.333).abs() < 0.01);
            assert!(motion.update(idle, at(200), false).1);
            let (peak, active) = motion.update(idle, at(333), false);
            assert!(active && (peak - 15.665).abs() < 0.01);
            assert_eq!(motion.update(idle, at(517), false), (rest, false));
            assert!(motion.segment.is_none());
        }
    }

    #[test]
    fn rapid_retarget_preserves_pose_and_cancellation_drops_the_clock() {
        let t = Instant::now();
        let mut motion = Motion::default();
        motion.update(State::Pressed, t, false);
        for i in 1..20 {
            let now = t + Duration::from_millis(i * 12);
            let before = motion.segment.as_ref().unwrap().sample(now).0;
            let state = if i % 2 == 0 {
                State::Pressed
            } else {
                State::Normal
            };
            let (after, active) = motion.update(state, now, false);
            assert!(active && (before - after).abs() < 0.001);
            assert!((8.3..16.).contains(&after));
        }
        let end = t + Duration::from_millis(250);
        let (held, active) = motion.update(State::Pressed, end, true);
        assert!(!active && held < 9. && motion.segment.is_none());
        assert_eq!(motion.update(State::Pressed, end, false), (held, false));
        assert_eq!(
            motion.update(State::Disabled, end, false),
            (width(0.), false)
        );
    }
}
