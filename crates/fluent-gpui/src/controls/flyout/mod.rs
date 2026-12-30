//! Shared WinUI 3 anchored overlay presenter (`FlyoutAnchor`, `DismissReason`) and `Flyout`.
use crate::generated::control_resources::{FAST_MS, MENU_CLOSE_MS, OVERLAY_CORNER_RADIUS};
use crate::primitives::colors::primary as text_color;
use crate::primitives::flyout_placement::{
    FlyoutPlacementMode, MajorPlacement, PlacementResult, place_around_target_with_gap,
};
use crate::primitives::motion::bezier;
use gpui::{
    AnchoredPositionMode, AnyElement, App, Bounds, ElementId, FocusHandle, IntoElement, Pixels,
    Point, Role, SharedString, Size, Window, WindowId, anchored, canvas, deferred, div, point,
    prelude::*, px, size,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

/// Overlay z-priority for `Flyout` and `TeachingTip` (below `MenuFlyout` at 2 and `ContentDialog` at 3).
pub(crate) const OVERLAY_PRIORITY: usize = 1;
pub(crate) const VIEWPORT_MARGIN: f32 = 8.0;
const ENTRANCE_OFFSET: f32 = 6.0;

/// Why an anchored overlay (`Flyout` or `TeachingTip`) was dismissed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DismissReason {
    Escape,
    LightDismiss,
    CloseButton,
    TargetLost,
}

pub(crate) type OnDismiss = Rc<dyn Fn(DismissReason, &mut Window, &mut App)>;

#[derive(Default)]
struct AnchorInner {
    window_id: Option<WindowId>,
    bounds: Option<Bounds<Pixels>>,
    /// True while a mounted overlay is watching this anchor for scroll/resize updates.
    watched: bool,
    /// Set to `false` at the start of a watched frame and set to `true` when
    /// `measure()` prepaints; lets deferred overlays detect unmounted targets.
    seen_this_frame: bool,
}

/// Reusable anchor handle for positioning `Flyout` and `TeachingTip` overlays
/// against an element in window coordinates.
#[derive(Clone, Default)]
pub struct FlyoutAnchor {
    inner: Rc<RefCell<AnchorInner>>,
}

impl FlyoutAnchor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop any previously recorded bounds (e.g. when navigating to another page).
    pub fn clear(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.window_id = None;
        inner.bounds = None;
    }

    /// Return the latest measured bounds if recorded in `window`.
    pub fn bounds_in(&self, window: &Window) -> Option<Bounds<Pixels>> {
        let inner = self.inner.borrow();
        (inner.window_id == Some(window.window_handle().window_id()))
            .then_some(inner.bounds)
            .flatten()
    }

    /// Return the most recently recorded bounds regardless of window handle.
    pub fn last_bounds(&self) -> Option<Bounds<Pixels>> {
        self.inner.borrow().bounds
    }

    pub fn contains_in(&self, window: &Window, pos: Point<Pixels>) -> bool {
        self.bounds_in(window)
            .is_some_and(|bounds| bounds.contains(&pos))
    }

    pub(crate) fn set_watched(&self, watched: bool) {
        self.inner.borrow_mut().watched = watched;
    }

    pub(crate) fn begin_frame(&self) {
        self.inner.borrow_mut().seen_this_frame = false;
    }

    pub(crate) fn was_seen_this_frame(&self) -> bool {
        self.inner.borrow().seen_this_frame
    }

    /// Zero-layout absolute measurement child to place inside a `relative()` target container.
    pub fn measure(&self) -> impl IntoElement {
        let inner = self.inner.clone();
        canvas(
            move |bounds, window, _| {
                let win_id = window.window_handle().window_id();
                let mut data = inner.borrow_mut();
                let changed = data.window_id != Some(win_id)
                    || data.bounds.is_none_or(|prev| bounds_moved(prev, bounds));
                data.window_id = Some(win_id);
                data.bounds = Some(bounds);
                data.seen_this_frame = true;
                if changed && data.watched {
                    // GPUI ignores `window.refresh()` during prepaint; schedule next frame.
                    window.request_animation_frame();
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
    }
}

pub(crate) fn bounds_moved(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    (f32::from(a.origin.x) - f32::from(b.origin.x)).abs() > 0.5
        || (f32::from(a.origin.y) - f32::from(b.origin.y)).abs() > 0.5
        || (f32::from(a.size.width) - f32::from(b.size.width)).abs() > 0.5
        || (f32::from(a.size.height) - f32::from(b.size.height)).abs() > 0.5
}

pub(crate) fn size_changed(a: Size<Pixels>, b: Size<Pixels>) -> bool {
    (f32::from(a.width) - f32::from(b.width)).abs() > 0.5
        || (f32::from(a.height) - f32::from(b.height)).abs() > 0.5
}

pub(crate) fn viewport_container(window: &Window) -> Bounds<Pixels> {
    let vp = window.viewport_size();
    Bounds::new(
        point(px(VIEWPORT_MARGIN), px(VIEWPORT_MARGIN)),
        size(
            (vp.width - px(VIEWPORT_MARGIN * 2.)).max(px(1.)),
            (vp.height - px(VIEWPORT_MARGIN * 2.)).max(px(1.)),
        ),
    )
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OverlayMotionFrame {
    pub(crate) opacity: f32,
    pub(crate) offset: Point<Pixels>,
    pub(crate) animating: bool,
    pub(crate) finished_closing: bool,
}

#[derive(Clone, Copy, Debug)]
enum MotionPhase {
    Opening { started: Instant },
    Open,
    Closing { started: Instant },
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OverlayMotion {
    phase: MotionPhase,
}

impl OverlayMotion {
    pub(crate) fn opening(now: Instant, reduced: bool) -> Self {
        Self {
            phase: if reduced {
                MotionPhase::Open
            } else {
                MotionPhase::Opening { started: now }
            },
        }
    }

    pub(crate) fn is_closing(&self) -> bool {
        matches!(self.phase, MotionPhase::Closing { .. })
    }

    pub(crate) fn begin_close(&mut self, now: Instant) {
        if !self.is_closing() {
            self.phase = MotionPhase::Closing { started: now };
        }
    }

    pub(crate) fn sample(
        &mut self,
        major: MajorPlacement,
        now: Instant,
        reduced: bool,
    ) -> OverlayMotionFrame {
        if reduced {
            return match self.phase {
                MotionPhase::Closing { .. } => OverlayMotionFrame {
                    opacity: 0.,
                    offset: point(px(0.), px(0.)),
                    animating: false,
                    finished_closing: true,
                },
                MotionPhase::Opening { .. } | MotionPhase::Open => {
                    self.phase = MotionPhase::Open;
                    OverlayMotionFrame {
                        opacity: 1.,
                        offset: point(px(0.), px(0.)),
                        animating: false,
                        finished_closing: false,
                    }
                }
            };
        }
        match self.phase {
            MotionPhase::Opening { started } => {
                let elapsed = now.saturating_duration_since(started).as_secs_f32() * 1000.;
                let t = (elapsed / FAST_MS as f32).clamp(0., 1.);
                let eased = bezier(t, (0., 0.), (0., 1.));
                if t >= 1. {
                    self.phase = MotionPhase::Open;
                }
                let shift = (1. - eased) * ENTRANCE_OFFSET;
                let offset = match major {
                    MajorPlacement::Top => point(px(0.), px(shift)),
                    MajorPlacement::Bottom => point(px(0.), px(-shift)),
                    MajorPlacement::Left => point(px(shift), px(0.)),
                    MajorPlacement::Right => point(px(-shift), px(0.)),
                    MajorPlacement::Full => point(px(0.), px(shift)),
                };
                OverlayMotionFrame {
                    opacity: eased,
                    offset,
                    animating: t < 1.,
                    finished_closing: false,
                }
            }
            MotionPhase::Open => OverlayMotionFrame {
                opacity: 1.,
                offset: point(px(0.), px(0.)),
                animating: false,
                finished_closing: false,
            },
            MotionPhase::Closing { started } => {
                let elapsed = now.saturating_duration_since(started).as_secs_f32() * 1000.;
                let t = (elapsed / MENU_CLOSE_MS as f32).clamp(0., 1.);
                OverlayMotionFrame {
                    opacity: 1. - t,
                    offset: point(px(0.), px(0.)),
                    animating: t < 1.,
                    finished_closing: t >= 1.,
                }
            }
        }
    }
}

pub(crate) struct SharedOverlayState {
    pub(crate) focus: FocusHandle,
    pub(crate) previous_focus: Option<FocusHandle>,
    pub(crate) was_open: bool,
    pub(crate) measured: Option<Size<Pixels>>,
    pub(crate) motion: Option<OverlayMotion>,
    pub(crate) pending_dismiss: Option<(DismissReason, bool)>,
    pub(crate) dismiss_queued: bool,
}

impl SharedOverlayState {
    pub(crate) fn new(cx: &mut App) -> Self {
        Self {
            focus: cx.focus_handle(),
            previous_focus: None,
            was_open: false,
            measured: None,
            motion: None,
            pending_dismiss: None,
            dismiss_queued: false,
        }
    }

    pub(crate) fn begin_dismiss(&mut self, reason: DismissReason, restore_focus: bool, now: Instant) {
        if self.pending_dismiss.is_none() {
            self.pending_dismiss = Some((reason, restore_focus));
            if let Some(motion) = &mut self.motion {
                motion.begin_close(now);
            } else {
                let mut m = OverlayMotion::opening(now, true);
                m.begin_close(now);
                self.motion = Some(m);
            }
        }
    }
}

pub(crate) fn flyout_surface_colors(light: bool) -> (gpui::Rgba, gpui::Rgba, gpui::Rgba) {
    let tokens = crate::MaterialTokens::for_theme(light);
    let border = if light {
        gpui::rgba(0x0000001e)
    } else {
        gpui::rgba(0xffffff1f)
    };
    (tokens.desktop_fallback.fallback, border, text_color(light))
}

/// Generic WinUI 3 `Flyout` anchored to a `FlyoutAnchor`.
#[derive(IntoElement)]
pub struct Flyout {
    id: ElementId,
    anchor: FlyoutAnchor,
    content: AnyElement,
    placement: FlyoutPlacementMode,
    open: bool,
    light_dismiss: bool,
    light: bool,
    max_width: Pixels,
    initial_focus: Option<FocusHandle>,
    aria_label: SharedString,
    on_dismiss: Option<OnDismiss>,
}

impl Flyout {
    pub fn new(id: impl Into<ElementId>, content: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            anchor: FlyoutAnchor::new(),
            content: content.into_any_element(),
            placement: FlyoutPlacementMode::Bottom,
            open: false,
            light_dismiss: true,
            light: false,
            max_width: px(320.),
            initial_focus: None,
            aria_label: "".into(),
            on_dismiss: None,
        }
    }

    pub fn anchor(mut self, anchor: &FlyoutAnchor) -> Self {
        self.anchor = anchor.clone();
        self
    }

    pub fn placement(mut self, placement: FlyoutPlacementMode) -> Self {
        self.placement = placement;
        self
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn light_dismiss(mut self, enabled: bool) -> Self {
        self.light_dismiss = enabled;
        self
    }

    pub fn light_theme(mut self, light: bool) -> Self {
        self.light = light;
        self
    }

    pub fn max_width(mut self, width: Pixels) -> Self {
        self.max_width = width;
        self
    }

    pub fn initial_focus(mut self, focus: &FocusHandle) -> Self {
        self.initial_focus = Some(focus.clone());
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = label.into();
        self
    }

    pub fn on_dismiss(
        mut self,
        handler: impl Fn(DismissReason, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Flyout {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| {
            RefCell::new(SharedOverlayState::new(cx))
        });

        let now = Instant::now();
        let reduced = cx.reduce_motion();
        let (visible_now, focus_to_set) = {
            let mut st = state.read(cx).borrow_mut();
            let mut focus_to_set = None;
            if self.open && !st.was_open {
                st.was_open = true;
                st.pending_dismiss = None;
                st.dismiss_queued = false;
                st.previous_focus = window.focused(cx);
                st.motion = Some(OverlayMotion::opening(now, reduced));
                focus_to_set = Some(
                    self.initial_focus
                        .clone()
                        .unwrap_or_else(|| st.focus.clone()),
                );
            } else if !self.open && st.was_open {
                st.was_open = false;
                st.pending_dismiss = None;
                st.dismiss_queued = false;
                st.motion = None;
                st.previous_focus = None;
            }
            (self.open || st.pending_dismiss.is_some(), focus_to_set)
        };
        if let Some(target_focus) = focus_to_set {
            window.defer(cx, move |w, cx| {
                target_focus.focus(w, cx);
            });
        }

        self.anchor.set_watched(visible_now);
        if !visible_now {
            return div().into_any_element();
        }
        let had_anchor_bounds = self.anchor.bounds_in(window).is_some();
        self.anchor.begin_frame();

        let container = viewport_container(window);
        let anchor_bounds = self.anchor.bounds_in(window);
        let measured = state.read(cx).borrow().measured;
        let ready = anchor_bounds.is_some() && measured.is_some();
        let desired = measured.unwrap_or_else(|| size(self.max_width.min(container.size.width), px(120.)));
        let placed = match anchor_bounds {
            Some(target) => place_around_target_with_gap(
                self.placement,
                target,
                desired,
                container,
                crate::generated::control_resources::FLYOUT_MARGIN,
            ),
            None => PlacementResult {
                bounds: Bounds::new(
                    point(
                        container.left() + (container.size.width - desired.width) * 0.5,
                        container.top() + (container.size.height - desired.height) * 0.5,
                    ),
                    desired,
                ),
                major: MajorPlacement::Full,
            },
        };

        let (frame, closing, popup_focus, deferred_dismiss) = {
            let mut st = state.read(cx).borrow_mut();
            let closing = st.pending_dismiss.is_some();
            let frame = st
                .motion
                .as_mut()
                .map_or(
                    OverlayMotionFrame {
                        opacity: 1.,
                        offset: point(px(0.), px(0.)),
                        animating: false,
                        finished_closing: false,
                    },
                    |m| m.sample(placed.major, now, reduced),
                );
            let mut deferred_dismiss = None;
            if frame.finished_closing && !st.dismiss_queued {
                st.dismiss_queued = true;
                let dismissed = st.pending_dismiss.take();
                let previous = st.previous_focus.take();
                st.was_open = false;
                st.motion = None;
                if let Some((reason, restore)) = dismissed {
                    deferred_dismiss = Some((reason, restore, previous, self.on_dismiss.clone()));
                }
            }
            (frame, closing, st.focus.clone(), deferred_dismiss)
        };
        if let Some((reason, restore, previous, on_dismiss)) = deferred_dismiss {
            window.defer(cx, move |w, cx| {
                if restore && let Some(prev) = previous {
                    prev.focus(w, cx);
                }
                if let Some(cb) = on_dismiss {
                    cb(reason, w, cx);
                }
            });
        }

        if frame.animating {
            window.request_animation_frame();
        }

        let (bg, border, fg) = flyout_surface_colors(self.light);
        let max_h = container.size.height;
        let max_w = self.max_width.min(container.size.width);
        let measure_state = state.clone();
        let measure_anchor = self.anchor.clone();
        let out_state = state.clone();
        let key_state = state.clone();
        let anchor_for_out = self.anchor.clone();
        let light_dismiss = self.light_dismiss;
        let pos = point(
            placed.bounds.origin.x + frame.offset.x,
            placed.bounds.origin.y + frame.offset.y,
        );
        let opacity = if ready { frame.opacity } else { 0. };

        let card = div()
            .id((self.id.clone(), "flyout-card"))
            .role(Role::Dialog)
            .aria_label(self.aria_label)
            .track_focus(&popup_focus)
            .relative()
            .max_w(max_w)
            .max_h(max_h)
            .overflow_y_scroll()
            .p_3()
            .rounded(px(OVERLAY_CORNER_RADIUS))
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_color(fg)
            .font_family("Segoe UI Variable Text")
            .text_size(px(14.))
            .line_height(px(20.))
            .shadow_lg()
            .opacity(opacity)
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let mut st = measure_state.read(cx).borrow_mut();
                        if had_anchor_bounds && !measure_anchor.was_seen_this_frame() {
                            measure_anchor.clear();
                            st.begin_dismiss(DismissReason::TargetLost, false, Instant::now());
                            window.request_animation_frame();
                            return;
                        }
                        if st
                            .measured
                            .is_none_or(|prev| size_changed(prev, bounds.size))
                        {
                            st.measured = Some(bounds.size);
                            // GPUI ignores `window.refresh()` during prepaint; schedule next frame.
                            window.request_animation_frame();
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(self.content)
            .when(!closing, |el| {
                el.occlude()
                    .on_mouse_down_out(move |event, window, cx| {
                        if light_dismiss && !anchor_for_out.contains_in(window, event.position) {
                            out_state.read(cx).borrow_mut().begin_dismiss(
                                DismissReason::LightDismiss,
                                false,
                                Instant::now(),
                            );
                            window.refresh();
                        }
                    })
                    .on_key_down(move |event, window, cx| {
                        if event.keystroke.key == "escape" {
                            key_state.read(cx).borrow_mut().begin_dismiss(
                                DismissReason::Escape,
                                true,
                                Instant::now(),
                            );
                            cx.stop_propagation();
                            window.refresh();
                        }
                    })
            });

        deferred(
            anchored()
                .position_mode(AnchoredPositionMode::Window)
                .position(pos)
                .child(card),
        )
        .with_priority(OVERLAY_PRIORITY)
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn overlay_motion_animates_and_respects_reduced_motion() {
        let start = Instant::now();
        let mut motion = OverlayMotion::opening(start, false);
        let f0 = motion.sample(MajorPlacement::Bottom, start, false);
        assert_eq!(f0.opacity, 0.);
        assert_eq!(f0.offset.y, px(-ENTRANCE_OFFSET));
        assert!(f0.animating);

        let f_done = motion.sample(
            MajorPlacement::Bottom,
            start + Duration::from_millis(FAST_MS),
            false,
        );
        assert_eq!(f_done.opacity, 1.);
        assert_eq!(f_done.offset, point(px(0.), px(0.)));
        assert!(!f_done.animating);

        motion.begin_close(start + Duration::from_millis(200));
        let c_done = motion.sample(
            MajorPlacement::Bottom,
            start + Duration::from_millis(200 + MENU_CLOSE_MS),
            false,
        );
        assert_eq!(c_done.opacity, 0.);
        assert!(c_done.finished_closing);

        let mut reduced = OverlayMotion::opening(start, true);
        let r0 = reduced.sample(MajorPlacement::Top, start, true);
        assert_eq!(r0.opacity, 1.);
        assert!(!r0.animating);
    }
}
