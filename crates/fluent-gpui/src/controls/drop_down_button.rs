//! WinUI 3 `DropDownButton` (`DropDownButton.xaml`, `DropDownButton_themeresources.xaml`,
//! `DropDownButton.cpp`) with `AnimatedChevronDownSmallVisualSource` chevron motion and
//! attached `MenuFlyout`.

use crate::generated::animated_tracks::ANIMATED_CHEVRON_DOWN_SMALL_VISUAL_SOURCE as CHEVRON;
use crate::generated::control_resources::{
    DROPDOWN_CHEVRON_FONT_SIZE, DROPDOWN_CHEVRON_GAP, DROPDOWN_CHEVRON_GLYPH,
    DROPDOWN_CHEVRON_SIZE, dropdown_chevron_paint,
};
use crate::primitives::flyout_placement::FlyoutPlacementMode;
use crate::primitives::interaction::InteractionVisualState as State;
use crate::{Button, ButtonTheme, ButtonVariant, MenuFlyout, MenuFlyoutItem};
use gpui::{
    AnyElement, App, ElementId, Font, FontFallbacks, IntoElement, SharedString, Window, div, font,
    prelude::*, px,
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::Rc,
    time::{Duration, Instant},
};

type Invoked = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ChevronPose {
    #[default]
    Normal,
    Hover,
    Pressed,
}

fn chevron_segment(from: ChevronPose, to: ChevronPose) -> Option<[f32; 2]> {
    use ChevronPose::*;
    let (start, end) = match (from, to) {
        (Normal, Pressed) => ("NormalToPressed_Start", "NormalToPressed_End"),
        (Hover, Pressed) => ("PointerOverToPressed_Start", "PointerOverToPressed_End"),
        (Pressed, Normal) => ("PressedToNormal_Start", "PressedToNormal_End"),
        (Pressed, Hover) => ("PressedToPointerOver_Start", "PressedToPointerOver_End"),
        _ => return None,
    };
    CHEVRON.segment(start, end)
}

fn chevron_offset_dip(progress: f32) -> f32 {
    let value = CHEVRON
        .track("OffsetVector2Animation_0")
        .expect("generated chevron offset track")
        .sample(progress);
    (value[1] - 24.) / 4.
}

struct Segment {
    range: [f32; 2],
    started: Instant,
    duration: Duration,
}

#[derive(Default)]
struct ChevronMotion {
    target: ChevronPose,
    playing: Option<Segment>,
    queue: VecDeque<ChevronPose>,
}

impl ChevronMotion {
    fn start(&mut self, next: ChevronPose, now: Instant) {
        if let Some(range) = chevron_segment(self.target, next) {
            let span = (range[1] - range[0]).max(0.);
            if span > 0. {
                self.playing = Some(Segment {
                    range,
                    started: now,
                    duration: Duration::from_secs_f32(CHEVRON.duration() * span),
                });
            }
        }
        self.target = next;
    }

    fn update(&mut self, state: State, now: Instant, reduced: bool) -> (f32, bool) {
        let next = match state {
            State::Pressed => ChevronPose::Pressed,
            State::PointerOver => ChevronPose::Hover,
            _ => ChevronPose::Normal,
        };
        if reduced || matches!(state, State::Disabled) {
            self.playing = None;
            self.queue.clear();
            self.target = next;
            return (0., false);
        }
        while let Some(segment) = &self.playing {
            let end = segment.started + segment.duration;
            if now < end {
                break;
            }
            self.playing = None;
            if let Some(queued) = self.queue.pop_front() {
                self.start(queued, end);
            }
        }
        if next != self.queue.back().copied().unwrap_or(self.target) {
            if self.playing.is_none() {
                self.start(next, now);
            } else {
                if self.queue.len() == 4 {
                    let oldest = self.queue.pop_front().unwrap();
                    self.start(oldest, now);
                }
                self.queue.push_back(next);
            }
        }
        if let Some(segment) = &self.playing {
            let [a, b] = segment.range;
            let t = (now.saturating_duration_since(segment.started).as_secs_f32()
                / segment.duration.as_secs_f32())
            .clamp(0., 1.);
            return (chevron_offset_dip(a + (b - a) * t), true);
        }
        let pos = if self.target == ChevronPose::Pressed {
            chevron_segment(ChevronPose::Normal, ChevronPose::Pressed)
                .map_or(0., |range| chevron_offset_dip(range[1]))
        } else {
            0.
        };
        (pos, false)
    }
}

#[derive(IntoElement)]
struct DropDownChevron {
    id: ElementId,
    state: State,
    light: bool,
}

impl RenderOnce for DropDownChevron {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let motion = window.use_keyed_state((self.id, "chevron-motion"), cx, |_, _| {
            RefCell::new(ChevronMotion::default())
        });
        let (offset_y, animating) = motion.read(cx).borrow_mut().update(
            self.state,
            Instant::now(),
            cx.reduce_motion(),
        );
        if animating {
            window.request_animation_frame();
        }
        let color = dropdown_chevron_paint(self.state, self.light);
        let glyph_font = Font {
            fallbacks: Some(FontFallbacks::from_fonts(vec!["Segoe MDL2 Assets".into()])),
            ..font("Segoe Fluent Icons")
        };
        div()
            .w(px(DROPDOWN_CHEVRON_SIZE))
            .h(px(DROPDOWN_CHEVRON_SIZE))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .relative()
                    .top(px(offset_y))
                    .text_size(px(DROPDOWN_CHEVRON_FONT_SIZE))
                    .line_height(px(DROPDOWN_CHEVRON_SIZE))
                    .text_color(color)
                    .font(glyph_font)
                    .child(DROPDOWN_CHEVRON_GLYPH),
            )
    }
}

/// WinUI `DropDownButton`: a button with an animated down chevron that opens a `MenuFlyout`.
#[derive(IntoElement)]
pub struct DropDownButton {
    id: ElementId,
    label: SharedString,
    accessible_label: Option<SharedString>,
    icon: Option<AnyElement>,
    items: Vec<MenuFlyoutItem>,
    invoked: Invoked,
    variant: ButtonVariant,
    enabled: bool,
    light: bool,
    theme: Option<ButtonTheme>,
    placement: FlyoutPlacementMode,
    native_acrylic: bool,
}

impl DropDownButton {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        items: impl IntoIterator<Item = MenuFlyoutItem>,
        invoked: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            accessible_label: None,
            icon: None,
            items: items.into_iter().collect(),
            invoked: Rc::new(invoked),
            variant: ButtonVariant::Standard,
            enabled: true,
            light: false,
            theme: None,
            placement: FlyoutPlacementMode::BottomEdgeAlignedLeft,
            native_acrylic: true,
        }
    }

    /// Leading content icon (e.g. for an icon-only `DropDownButton` with empty label).
    pub fn icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(icon.into_any_element());
        self
    }

    /// Accessible name when `label` is empty (e.g. icon-only `DropDownButton`).
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn light_theme(mut self, light: bool) -> Self {
        self.light = light;
        self
    }

    pub fn theme(mut self, theme: ButtonTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Preferred flyout placement (defaults to `BottomEdgeAlignedLeft`, matching WinUI Gallery).
    pub fn placement(mut self, placement: FlyoutPlacementMode) -> Self {
        self.placement = placement;
        self
    }

    pub fn native_acrylic(mut self, enabled: bool) -> Self {
        self.native_acrylic = enabled;
        self
    }
}

impl RenderOnce for DropDownButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let theme = self.theme.unwrap_or_else(|| {
            if self.light {
                ButtonTheme::light()
            } else {
                ButtonTheme::dark()
            }
        });
        let flyout_label = self
            .accessible_label
            .clone()
            .filter(|label| !label.is_empty())
            .unwrap_or_else(|| self.label.clone());
        let chevron_id = self.id.clone();
        let light = self.light;
        let aria = self.accessible_label;
        let mut button = Button::new((self.id.clone(), "btn"), self.label)
            .variant(self.variant)
            .theme(theme)
            .enabled(self.enabled)
            .trailing_state_icon(move |state, _| {
                DropDownChevron {
                    id: chevron_id,
                    state,
                    light,
                }
                .into_any_element()
            })
            .customize(move |el| {
                el.gap(px(DROPDOWN_CHEVRON_GAP))
                    .when_some(aria, |el, label| el.aria_label(label))
            });
        if let Some(icon) = self.icon {
            button = button.icon(icon);
        }
        let invoked = self.invoked;
        MenuFlyout::new(
            (self.id, "flyout"),
            flyout_label,
            self.items,
            move |action, window, cx| invoked(action, window, cx),
        )
        .placement(self.placement)
        .light_theme(self.light)
        .native_acrylic(self.native_acrylic)
        .button(button)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chevron_press_and_release_follow_generated_winui_keyframes() {
        let mut motion = ChevronMotion::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);

        assert_eq!(motion.update(State::Normal, start, false), (0., false));
        assert_eq!(motion.update(State::PointerOver, at(10), false), (0., false));

        let (pressed_start, running) = motion.update(State::Pressed, at(20), false);
        assert!(running);
        assert_eq!(pressed_start, 0.);

        // At the end of PointerOverToPressed (~151 ms), chevron settles down at +1.875 DIP.
        let (pressed_end, running) = motion.update(State::Pressed, at(20 + 160), false);
        assert!(!running);
        assert!((pressed_end - 1.875).abs() < 0.05, "got {pressed_end}");

        // Releasing queues/plays PressedToNormal which rebounds slightly upward then rests at 0.
        let (_, running) = motion.update(State::Normal, at(200), false);
        assert!(running);
        let (mid_release, running) = motion.update(State::Normal, at(200 + 90), false);
        assert!(running);
        assert!(mid_release < 0., "expected upward overshoot, got {mid_release}");
        let (settled, running) = motion.update(State::Normal, at(200 + 320), false);
        assert!(!running);
        assert!(settled.abs() < 0.01, "got {settled}");

        // Reduced motion snaps immediately.
        let (reduced, running) = motion.update(State::Pressed, at(600), true);
        assert_eq!((reduced, running), (0., false));
    }
}
