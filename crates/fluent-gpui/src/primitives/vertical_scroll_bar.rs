use std::{cell::RefCell, rc::Rc, time::Instant};

use gpui::{
    App, Bounds, DispatchPhase, IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent,
    PathBuilder, ScrollHandle, SharedString, Window, canvas, div, fill, point, prelude::*, px,
    size,
};

use crate::generated::scrollbar::{
    BAR, CONTRACT_OFFSET, CONTRACT_OPACITY, CONTRACT_WIDTH, EXPAND_OFFSET, EXPAND_OPACITY,
    EXPAND_WIDTH, INDICATOR_INSET, INDICATOR_WIDTH, MIN_INDICATOR, MIN_THUMB, STROKE, TRACK_RADIUS,
    paint,
};
use crate::primitives::motion::{MotionSpec, bezier};

#[derive(Clone, Copy)]
struct Thumb {
    top: f32,
    height: f32,
    travel: f32,
}

fn thumb(viewport: f32, limit: f32, offset: f32, buttons: f32, minimum: f32) -> Option<Thumb> {
    let track = viewport - 2. * buttons;
    if track <= 0. || limit <= 0. {
        return None;
    }
    let height = (track * viewport / (viewport + limit))
        .max(minimum)
        .min(track);
    let travel = track - height;
    Some(Thumb {
        top: buttons + travel * (offset / limit).clamp(0., 1.),
        height,
        travel,
    })
}

type Track = (u64, MotionSpec);

fn animate(from: f32, (delay, spec): Track, elapsed_ms: f32) -> f32 {
    if elapsed_ms < delay as f32 {
        return from;
    }
    let t = ((elapsed_ms - delay as f32) / spec.duration_ms.max(1) as f32).clamp(0., 1.);
    from + (spec.target - from) * bezier(t, spec.curve.0, spec.curve.1)
}

#[derive(Clone, Copy)]
struct Visual {
    width: f32,
    shift: f32,
    opacity: f32,
}

impl Default for Visual {
    fn default() -> Self {
        Self::sample(
            Self {
                width: 0.,
                shift: 0.,
                opacity: 0.,
            },
            false,
            f32::INFINITY,
        )
    }
}

impl Visual {
    fn sample(from: Self, expanded: bool, ms: f32) -> Self {
        let [width, shift, opacity] = tracks(expanded);
        Self {
            width: animate(from.width, width, ms),
            shift: animate(from.shift, shift, ms),
            opacity: animate(from.opacity, opacity, ms),
        }
    }

    fn gutter(self) -> f32 {
        let span = (EXPAND_WIDTH.1.target - CONTRACT_WIDTH.1.target).max(f32::EPSILON);
        BAR * ((self.width - CONTRACT_WIDTH.1.target) / span).clamp(0., 1.)
    }

    fn minimum(self) -> f32 {
        MIN_INDICATOR + (MIN_THUMB - MIN_INDICATOR) * self.gutter() / BAR
    }

    fn thumb_x_width(self) -> (f32, f32) {
        let width = (self.width - STROKE).max(INDICATOR_WIDTH);
        // GPUI uses the panning indicator inset at rest and moves toward the
        // expanded position with the X track, without a separate XAML transform.
        let travel = (CONTRACT_OFFSET.1.target - EXPAND_OFFSET.1.target).abs();
        let inset = if travel > 0. {
            let t = ((self.shift - EXPAND_OFFSET.1.target).abs() / travel).clamp(0., 1.);
            (BAR - width) / 2. * (1. - t) + INDICATOR_INSET * t
        } else {
            (BAR - width) / 2.
        };
        (BAR - inset - width, width)
    }
}

fn tracks(expanded: bool) -> [Track; 3] {
    if expanded {
        [EXPAND_WIDTH, EXPAND_OFFSET, EXPAND_OPACITY]
    } else {
        [CONTRACT_WIDTH, CONTRACT_OFFSET, CONTRACT_OPACITY]
    }
}

fn animation_duration(expanded: bool) -> u64 {
    tracks(expanded)
        .into_iter()
        .map(|(delay, spec)| delay + spec.duration_ms)
        .max()
        .unwrap_or(0)
}

#[derive(Default)]
struct State {
    over_track: bool,
    expanded: bool,
    changed: Option<Instant>,
    from: Visual,
    current: Visual,
    had_overflow: bool,
    drag: Option<(f32, f32, f32, f32)>,
}

#[derive(IntoElement)]
pub(crate) struct VerticalScrollBar {
    id: SharedString,
    scroll: ScrollHandle,
    light: bool,
}

impl VerticalScrollBar {
    pub fn new(id: impl Into<SharedString>, scroll: &ScrollHandle, light: bool) -> Self {
        Self {
            id: id.into(),
            scroll: scroll.clone(),
            light,
        }
    }
}

fn move_to(scroll: &ScrollHandle, offset: f32) {
    let max = f32::from(scroll.max_offset().y);
    scroll.set_offset(point(scroll.offset().x, px(-offset.clamp(0., max))));
}

impl RenderOnce for VerticalScrollBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window
            .use_keyed_state(self.id.clone(), cx, |_, _| {
                Rc::new(RefCell::new(State::default()))
            })
            .read(cx)
            .clone();
        let interactive = state.borrow().had_overflow;
        let clicks = state.clone();
        let hover = state.clone();
        let press_scroll = self.scroll.clone();
        let paint_scroll = self.scroll;
        let reduced = cx.reduce_motion();
        let light = self.light;
        let (color, track) = paint(light);
        div()
            .id(self.id)
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .w(px(BAR))
            .when(interactive, |el| {
                el.on_hover(move |over, window, _| {
                    hover.borrow_mut().over_track = *over;
                    window.refresh();
                })
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    let bounds = press_scroll.bounds();
                    let height = f32::from(bounds.size.height);
                    let limit = f32::from(press_scroll.max_offset().y);
                    let offset = -f32::from(press_scroll.offset().y);
                    let local_y = f32::from(event.position.y - bounds.origin.y);
                    let visual = clicks.borrow().current;
                    let gutter = visual.gutter();
                    let minimum = visual.minimum();
                    let Some(t) = thumb(height, limit, offset, gutter, minimum) else {
                        return;
                    };
                    if local_y >= t.top && local_y <= t.top + t.height && t.travel > 0. {
                        clicks.borrow_mut().drag =
                            Some((f32::from(event.position.y), offset, t.travel, limit));
                    } else if visual.opacity > 0. && gutter > 0. {
                        let delta = if local_y < gutter {
                            -40.
                        } else if local_y >= height - gutter {
                            40.
                        } else if local_y < t.top {
                            -height
                        } else {
                            height
                        };
                        move_to(&press_scroll, offset + delta);
                    } else {
                        // Thin indicator doesn't intercept the rest of the collapsed track.
                        return;
                    }
                    cx.stop_propagation();
                    window.refresh();
                })
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let viewport = paint_scroll.bounds();
                        let height = f32::from(viewport.size.height);
                        let limit = f32::from(paint_scroll.max_offset().y);
                        let offset = -f32::from(paint_scroll.offset().y);
                        let mut model = state.borrow_mut();
                        let overflow = limit > 0. && height > 0.;
                        if model.had_overflow != overflow {
                            model.had_overflow = overflow;
                            window.request_animation_frame();
                        }
                        if !overflow {
                            model.drag = None;
                            *model = State::default();
                            return;
                        }
                        let expanded = model.over_track || model.drag.is_some();
                        let now = Instant::now();
                        if model.expanded != expanded {
                            model.expanded = expanded;
                            model.from = model.current;
                            model.changed = Some(now);
                        }
                        if reduced {
                            model.current = Visual::sample(model.from, expanded, f32::INFINITY);
                            model.changed = None;
                        } else if let Some(started) = model.changed {
                            let ms = now.duration_since(started).as_secs_f32() * 1000.;
                            model.current = Visual::sample(model.from, expanded, ms);
                            if ms < animation_duration(expanded) as f32 {
                                window.request_animation_frame();
                            } else {
                                model.changed = None;
                            }
                        }
                        let visual = model.current;
                        let dragging = model.drag.is_some();
                        drop(model);

                        if dragging {
                            let drag = state.clone();
                            let scroll = paint_scroll.clone();
                            window.on_mouse_event(
                                move |event: &MouseMoveEvent, phase, window, _| {
                                    if phase != DispatchPhase::Capture {
                                        return;
                                    }
                                    if let Some((start, offset, travel, limit)) = drag.borrow().drag
                                    {
                                        move_to(
                                            &scroll,
                                            offset
                                                + (f32::from(event.position.y) - start) * limit
                                                    / travel,
                                        );
                                        window.refresh();
                                    }
                                },
                            );
                            let released = state.clone();
                            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, _| {
                                if phase == DispatchPhase::Capture
                                    && event.button == MouseButton::Left
                                {
                                    released.borrow_mut().drag = None;
                                    window.refresh();
                                }
                            });
                        }
                        let gutter = visual.gutter();
                        let Some(t) = thumb(height, limit, offset, gutter, visual.minimum()) else {
                            return;
                        };
                        let (x, width) = visual.thumb_x_width();
                        if visual.opacity > 0. {
                            let track_bounds =
                                Bounds::new(bounds.origin, size(px(BAR), px(height)));
                            let mut track = track;
                            track.a *= visual.opacity;
                            window.paint_quad(
                                fill(track_bounds, track).corner_radii(px(TRACK_RADIUS)),
                            );
                            if height > BAR * 2. {
                                let center_x = bounds.origin.x + px(BAR / 2.);
                                let mut arrow_color = color;
                                arrow_color.a *= visual.opacity;
                                for (center_y, sign) in [
                                    (viewport.origin.y + px(8.), 1.),
                                    (viewport.origin.y + px(height - 8.), -1.),
                                ] {
                                    let mut path = PathBuilder::stroke(px(1.));
                                    path.move_to(point(center_x - px(2.5), center_y + px(sign)));
                                    path.line_to(point(center_x, center_y - px(sign)));
                                    path.line_to(point(center_x + px(2.5), center_y + px(sign)));
                                    if let Ok(path) = path.build() {
                                        window.paint_path(path, arrow_color);
                                    }
                                }
                            }
                        }
                        let rect = Bounds::new(
                            point(bounds.origin.x + px(x), viewport.origin.y + px(t.top)),
                            size(px(width), px(t.height)),
                        );
                        window.paint_quad(fill(rect, color).corner_radii(px(width / 2.)));
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumb_stops_at_both_ends_and_hides_without_overflow() {
        assert!(thumb(100., 0., 0., 12., 30.).is_none());
        let top = thumb(100., 500., 0., 12., 30.).unwrap();
        let bottom = thumb(100., 500., 500., 12., 30.).unwrap();
        assert_eq!(top.top, 12.);
        assert_eq!(top.height, 30.);
        assert_eq!(bottom.top + bottom.height, 88.);
    }

    #[test]
    fn scrollbar_expands_and_contracts_after_template_delays() {
        let rest = Visual::default();
        assert_eq!(rest.thumb_x_width().1, 2.);
        let start = Visual::sample(rest, true, 400.);
        assert_eq!(start.opacity, 0.);
        assert_eq!(start.width, 8.);
        let halfway = Visual::sample(rest, true, 483.);
        assert_eq!(halfway.opacity, 1.);
        assert!(halfway.width < 12.);
        let full = Visual::sample(rest, true, 567.);
        assert_eq!(full.width, 12.);
        assert_eq!(full.gutter(), 12.);
        assert_eq!(Visual::sample(full, false, 500.).opacity, 1.);
        assert_eq!(Visual::sample(full, false, 583.).opacity, 0.);
        assert_eq!(Visual::sample(full, false, 667.).width, 8.);
    }

    #[test]
    fn reversing_retains_each_animated_channel_during_the_new_delay() {
        let midway = Visual::sample(Visual::default(), true, 440.);
        let reversed = Visual::sample(midway, false, 300.);
        assert_eq!(midway.width, reversed.width);
        assert_eq!(midway.shift, reversed.shift);
        assert_eq!(midway.opacity, reversed.opacity);
    }
}
