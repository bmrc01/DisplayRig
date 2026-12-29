//! WinUI TitleBarBackButtonStyle and AnimatedBackVisualSource.cpp.
use super::{Action, NavigationTheme, metrics};
use crate::generated::animated_tracks::ANIMATED_BACK_VISUAL_SOURCE as SOURCE;
use crate::primitives::interaction::InteractionVisualState as State;
use crate::{Button, ButtonVariant};
use gpui::{App, Rgba, Window, prelude::*, px};
use std::{
    cell::RefCell,
    collections::VecDeque,
    time::{Duration, Instant},
};

pub(super) fn button(theme: NavigationTheme, action: Option<Action>, height: f32) -> Button {
    Button::new("go-back", "")
        .variant(ButtonVariant::Subtle)
        .theme(super::command_theme(theme))
        .enabled(action.is_some())
        .state_icon(|state, color| BackIcon { state, color }.into_any_element())
        .customize(move |el| {
            el.aria_label(rust_i18n::t!("back").into_owned())
                .m(px(metrics::BACK_MARGIN))
                .w(px(metrics::BACK_WIDTH))
                .h(px(height - 2. * metrics::BACK_MARGIN))
                .p_0()
        })
        .when_some(action, |button, action| {
            button.on_click(move |_, w, cx| action(w, cx))
        })
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Pose {
    #[default]
    Normal,
    Hover,
    Pressed,
}

fn transition(from: Pose, to: Pose) -> [f32; 2] {
    use Pose::*;
    let (start, end) = match (from, to) {
        (Normal, Hover) => ("NormalToPointerOver_Start", "NormalToPointerOver_End"),
        (Hover, Normal) => ("PointerOverToNormal_Start", "PointerOverToNormal_End"),
        (Normal, Pressed) => ("NormalToPressed_Start", "NormalToPressed_End"),
        (Hover, Pressed) => ("PointerOverToPressed_Start", "PointerOverToPressed_End"),
        (Pressed, Normal) => ("PressedToNormal_Start", "PressedToNormal_End"),
        (Pressed, Hover) => ("PressedToPointerOver_Start", "PressedToPointerOver_End"),
        _ => unreachable!("duplicate states are coalesced"),
    };
    SOURCE.segment(start, end).unwrap()
}

struct Segment {
    range: [f32; 2],
    started: Instant,
    duration: Duration,
}

#[derive(Default)]
struct Motion {
    target: Pose,
    playing: Option<Segment>,
    queue: VecDeque<Pose>,
}

impl Motion {
    fn start(&mut self, next: Pose, now: Instant) {
        let range = transition(self.target, next);
        self.playing = Some(Segment {
            range,
            started: now,
            duration: Duration::from_secs_f32(SOURCE.duration() * (range[1] - range[0])),
        });
        self.target = next;
    }

    fn update(&mut self, state: State, now: Instant, reduced: bool) -> (f32, bool) {
        let next = match state {
            State::Pressed => Pose::Pressed,
            State::PointerOver => Pose::Hover,
            _ => Pose::Normal,
        };
        if reduced || matches!(state, State::Disabled) {
            self.playing = None;
            self.queue.clear();
            self.target = next;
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
        // AnimatedIcon.h defaults to QueueOne with a four-state queue.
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
            let t =
                now.duration_since(segment.started).as_secs_f32() / segment.duration.as_secs_f32();
            return (a + (b - a) * t, true);
        }
        let position = if next == Pose::Pressed {
            transition(Pose::Normal, next)[1]
        } else {
            0.
        };
        (position, false)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Geometry {
    head: f32,
    tail: f32,
    shaft_scale: f32,
}

fn geometry(position: f32) -> Geometry {
    let sample = |name| SOURCE.track(name).unwrap().sample(position)[0];
    // Hover uses the static layer. The animation layer holds the pressed
    // pose during PointerOverToNormal, so it must be hidden there.
    if sample("OpacityScalarAnimation_1_to_1_0") == 0. || position < 0.125 {
        return Geometry {
            head: 24.,
            tail: 24.,
            shaft_scale: 2.25,
        };
    }
    let mut tail = sample("OffsetVector2Animation_0");
    // The cap follows a spatial cubic on the return leg of each release.
    let t = sample("t0ScalarAnimation_0_to_1");
    if t > 0. && t < 1. {
        let u = 1. - t;
        tail =
            u * u * u * 20.25 + 3. * u * u * t * 20.094 + 3. * u * t * t * 23.375 + t * t * t * 24.;
    }
    Geometry {
        head: sample("OffsetVector2Animation_1"),
        tail,
        shaft_scale: sample("ScaleXScalarAnimation_2p25_to_2p25"),
    }
}

impl Geometry {
    fn rasterize(&self, renderer: &gpui::SvgRenderer, color: Rgba, dpi: f32) -> gpui::RenderImage {
        // GPUI samples straight-alpha BGRA. Filtering color against transparent
        // black darkens thin strokes twice. Average only the mask, then tint.
        const N: u32 = 4;
        let side = (16. * dpi).round() as u32;
        let extent = gpui::DevicePixels::from((side * N) as i32);
        let svg = renderer
            .parse_svg(self.svg().as_bytes())
            .expect("valid Back icon");
        let mask = renderer
            .render_parsed(&svg, gpui::SvgSize::ExactSize(gpui::size(extent, extent)))
            .expect("Back icon mask");
        let src = mask.as_bytes(0).unwrap();
        let [r, g, b, _] = u32::from(color).to_be_bytes();
        let pixels = image::RgbaImage::from_fn(side, side, |x, y| {
            let mut sum = 0u32;
            for row in y * N..(y + 1) * N {
                let offset = ((row * side * N + x * N) * 4) as usize;
                for col in 0..N as usize {
                    sum += src[offset + col * 4 + 3] as u32;
                }
            }
            let alpha = (sum as f32 * color.a / (N * N) as f32).round() as u8;
            image::Rgba([b, g, r, alpha])
        });
        gpui::RenderImage::new([image::Frame::new(pixels)])
    }

    fn svg(&self) -> String {
        // AnimatedBackVisualSource.cpp uses a 48-unit composition. Scale
        // the shaft about its right endpoint and move both ends independently.
        // Center the shaft and cap exactly to avoid asymmetric raster rounding at 150%.
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48">
                <path transform="translate({head} 24) scale(2.25)" d="M-.837 6.868
                    C-.633 7.054 -.317 7.04 -.131 6.836 C.055 6.632 .041 6.315 -.163 6.129
                    L-6.331 .499 -5.328 .489 -5.328 -.511 -6.328 -.501 -.163 -6.129
                    C.041 -6.315 .055 -6.632 -.131 -6.836 C-.317 -7.04 -.633 -7.054 -.837 -6.868
                    L-7.753 -.554 C-7.893 -.426 -7.973 -.258 -7.993 -.085
                    C-7.998 -.058 -8 -.03 -8 -.001 C-8 .026 -7.998 .052 -7.994 .078
                    C-7.976 .254 -7.895 .424 -7.753 .554 Z"/>
                <g transform="translate({tail} 24)">
                    <path transform="translate(16.875 0) scale({scale} 2.25) translate(-7.5 0)"
                          d="M-5.334 .499 H7.5 V-.499 H-5.331 Z"/>
                    <path transform="scale(2.25)" d="M7.5 .5 C7.776 .5 8 .276 8 0
                          C8 -.276 7.776 -.5 7.5 -.5 Z"/>
                </g>
            </svg>"##,
            head = self.head,
            tail = self.tail,
            scale = self.shaft_scale,
        )
    }
}

struct CachedFrame {
    key: (Geometry, Rgba, f32),
    image: std::sync::Arc<gpui::RenderImage>,
}

#[derive(IntoElement)]
struct BackIcon {
    state: State,
    color: Rgba,
}

impl RenderOnce for BackIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let motion = window.use_keyed_state("back-icon-motion", cx, |_, _| {
            RefCell::new(Motion::default())
        });
        let (position, running) =
            motion
                .read(cx)
                .borrow_mut()
                .update(self.state, Instant::now(), cx.reduce_motion());
        if running {
            window.request_animation_frame();
        }
        // The monochrome atlas applies text contrast correction on Windows.
        // Rasterize the vector in color at the current DPI to retain the
        // original edge coverage, including the centered 0.75 DIP shaft.
        let cache = window.use_keyed_state("back-icon-image", cx, |_, cx| {
            cx.on_release(|cache: &mut RefCell<Option<CachedFrame>>, cx| {
                if let Some(frame) = cache.take() {
                    cx.drop_image(frame.image, None);
                }
            })
            .detach();
            RefCell::new(None)
        });
        let key = (geometry(position), self.color, window.scale_factor());
        let mut cache = cache.read(cx).borrow_mut();
        if cache.as_ref().is_none_or(|frame| frame.key != key) {
            let image = std::sync::Arc::new(key.0.rasterize(&cx.svg_renderer(), self.color, key.2));
            if let Some(old) = cache.replace(CachedFrame { key, image }) {
                let _ = window.drop_image(old.image);
            }
        }
        let image = cache.as_ref().unwrap().image.clone();
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let _ = window.paint_image(bounds, bounds, Default::default(), image, 0, false);
            },
        )
        .size(px(16.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaft_coverage_is_centered_at_windows_display_scales() {
        let renderer = gpui::SvgRenderer::new(std::sync::Arc::new(()));
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let image = geometry(0.).rasterize(&renderer, gpui::rgb(0xffffff), scale);
            let width = i32::from(image.size(0).width) as usize;
            let pixels = image.as_bytes(0).unwrap();
            let coverage = |rows: std::ops::Range<usize>| {
                rows.map(|y| pixels[(y * width + width / 2) * 4 + 3] as f32 / 255.)
                    .sum::<f32>()
            };
            let top = coverage(0..width / 2);
            let bottom = coverage(width / 2..width);
            assert!(
                (top - bottom).abs() < 0.02,
                "scale {scale}: {top} vs {bottom}"
            );
            assert_eq!(width, (16. * scale) as usize);
            for pixel in pixels.chunks_exact(4) {
                assert_eq!(&pixel[..3], &[255; 3]);
            }
            if scale == 1. {
                let i = ((width / 2) * width + width / 2) * 4;
                let alpha = pixels[i + 3] as f32 / 255.;
                let blended = pixels[i] as f32 * alpha + 34. * (1. - alpha);
                assert!((blended - 117.).abs() <= 1., "shaft brightness {blended}");
            }
            assert!(((top + bottom) - 0.75 * scale).abs() < 0.07);
        }
    }

    fn close(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 0.001, "{actual} != {expected}");
    }

    #[test]
    fn both_press_and_release_paths_use_the_source_poses() {
        for idle in [Pose::Normal, Pose::Hover] {
            let [a, b] = transition(idle, Pose::Pressed);
            close((b - a) * SOURCE.duration(), 0.15);
            let pressed = geometry(b);
            close(pressed.head, 33.);
            close(pressed.tail, 24.938);
            close(pressed.shaft_scale, 1.62211);
            let [a, b] = transition(Pose::Pressed, idle);
            close((b - a) * SOURCE.duration(), 19. / 60.);
            let peak = if idle == Pose::Normal { 0.625 } else { 0.875 };
            close(geometry(peak).head, 19.984);
            close(geometry(peak).tail, 20.25);
            let returning = geometry(peak + 0.05);
            assert!((20.2..24.).contains(&returning.tail));
            close(geometry(b).head, 24.);
            close(geometry(b).tail, 24.);
        }
        for position in [0.05, 0.3] {
            close(geometry(position).head, 24.);
            close(geometry(position).tail, 24.);
        }
    }

    #[test]
    fn quick_release_queues_and_reduced_motion_clears_the_clock() {
        let mut motion = Motion::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        motion.update(State::Pressed, start, false);
        let (p, running) = motion.update(State::Normal, at(50), false);
        assert!(running && p < 0.24);
        assert_eq!(motion.queue.len(), 1);
        let (p, running) = motion.update(State::Normal, at(200), false);
        assert!(running && p > 0.5);
        assert_eq!(motion.update(State::Normal, at(470), false), (0., false));
        motion.update(State::PointerOver, at(480), false);
        motion.update(State::Pressed, at(490), false);
        let (p, running) = motion.update(State::Pressed, at(500), true);
        assert!(!running && motion.queue.is_empty());
        close(geometry(p).head, 33.);
        assert_eq!(motion.update(State::Disabled, at(510), false), (0., false));
    }
}
