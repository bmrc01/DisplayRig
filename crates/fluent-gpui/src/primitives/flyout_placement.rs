//! WinUI 3 FlyoutBase placement (`FlyoutBase_partial.cpp`) and MenuPopupThemeTransition
//! (`LayoutTransition_partial.cpp`, `MenuFlyout_Partial.cpp`).

use crate::generated::control_resources::{
    FLYOUT_MARGIN, MENU_CLOSE_MS, MENU_CLOSED_RATIO, MENU_OPEN_MS, MENU_SUBITEM_OVERLAP,
};
use crate::primitives::motion::bezier;
use gpui::{Bounds, Pixels, Point, Size, point, px, size};
use std::time::Instant;

/// Matches WinUI `Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlyoutPlacementMode {
    /// Centered above the placement target (WinUI `FlyoutBase` default).
    #[default]
    Top,
    Bottom,
    Left,
    Right,
    Full,
    TopEdgeAlignedLeft,
    TopEdgeAlignedRight,
    BottomEdgeAlignedLeft,
    BottomEdgeAlignedRight,
    LeftEdgeAlignedTop,
    LeftEdgeAlignedBottom,
    RightEdgeAlignedTop,
    RightEdgeAlignedBottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MajorPlacement {
    Top,
    Bottom,
    Left,
    Right,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Justification {
    Center,
    Left,
    Right,
    Top,
    Bottom,
}

/// Direction of `MenuPopupThemeTransition` reveal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenDirection {
    /// WinUI `AnimationDirection_Top`: anchored at top edge, unfolds downward.
    Down,
    /// WinUI `AnimationDirection_Bottom`: anchored at bottom edge, unfolds upward.
    Up,
}

impl OpenDirection {
    /// Exact match to `MenuFlyout::PreparePopupTheme`:
    /// `(placementMode == MajorPlacementMode::Top) ? AnimationDirection_Bottom : AnimationDirection_Top`.
    pub(crate) fn from_major(major: MajorPlacement) -> Self {
        match major {
            MajorPlacement::Top => Self::Up,
            _ => Self::Down,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlacementResult {
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) major: MajorPlacement,
}

impl PlacementResult {
    pub(crate) fn open_direction(self) -> OpenDirection {
        OpenDirection::from_major(self.major)
    }
}

fn major_placement(mode: FlyoutPlacementMode) -> MajorPlacement {
    use FlyoutPlacementMode::*;
    match mode {
        Full => MajorPlacement::Full,
        Top | TopEdgeAlignedLeft | TopEdgeAlignedRight => MajorPlacement::Top,
        Bottom | BottomEdgeAlignedLeft | BottomEdgeAlignedRight => MajorPlacement::Bottom,
        Left | LeftEdgeAlignedTop | LeftEdgeAlignedBottom => MajorPlacement::Left,
        Right | RightEdgeAlignedTop | RightEdgeAlignedBottom => MajorPlacement::Right,
    }
}

fn justification(mode: FlyoutPlacementMode) -> Justification {
    use FlyoutPlacementMode::*;
    match mode {
        Full | Top | Bottom | Left | Right => Justification::Center,
        TopEdgeAlignedLeft | BottomEdgeAlignedLeft => Justification::Left,
        TopEdgeAlignedRight | BottomEdgeAlignedRight => Justification::Right,
        LeftEdgeAlignedTop | RightEdgeAlignedTop => Justification::Top,
        LeftEdgeAlignedBottom | RightEdgeAlignedBottom => Justification::Bottom,
    }
}

fn is_vertical(major: MajorPlacement) -> bool {
    matches!(major, MajorPlacement::Top | MajorPlacement::Bottom)
}

fn align_within_limits(
    anchor_pos: f32,
    anchor_size: f32,
    control_size: f32,
    low_limit: f32,
    high_limit: f32,
    just: Justification,
) -> (f32, bool) {
    if (high_limit - low_limit) >= control_size && anchor_size >= 0. && control_size >= 0. {
        let mut pos = match just {
            Justification::Center => anchor_pos + 0.5 * (anchor_size - control_size),
            Justification::Top | Justification::Left => anchor_pos,
            Justification::Bottom | Justification::Right => anchor_pos + (anchor_size - control_size),
        };
        if pos < low_limit {
            pos = low_limit;
        } else if pos + control_size > high_limit {
            pos = high_limit - control_size;
        }
        (pos, true)
    } else {
        (low_limit, false)
    }
}

fn test_against_limits(
    anchor_pos: f32,
    anchor_size: f32,
    increasing: bool,
    control_size: f32,
    gap: f32,
    low_limit: f32,
    high_limit: f32,
) -> (f32, bool) {
    let anchor_end = anchor_pos + anchor_size;
    let (mut pos, extra) = if increasing {
        (anchor_end + gap, high_limit - (anchor_end + gap) - control_size)
    } else {
        (anchor_pos - gap - control_size, (anchor_pos - gap) - low_limit - control_size)
    };
    let fits = extra >= 0.;
    if pos < low_limit {
        pos = low_limit;
    } else if pos + control_size > high_limit {
        pos = (high_limit - control_size).max(low_limit);
    }
    (pos, fits)
}

fn try_placement(
    target: Bounds<Pixels>,
    control: Size<Pixels>,
    container: Bounds<Pixels>,
    major: MajorPlacement,
    just: Justification,
    gap: f32,
) -> (Point<Pixels>, bool) {
    let (tx, ty, tw, th) = (
        f32::from(target.origin.x),
        f32::from(target.origin.y),
        f32::from(target.size.width),
        f32::from(target.size.height),
    );
    let (cw, ch) = (f32::from(control.width), f32::from(control.height));
    let (cl, ct, cr, cb) = (
        f32::from(container.left()),
        f32::from(container.top()),
        f32::from(container.right()),
        f32::from(container.bottom()),
    );
    if is_vertical(major) {
        let (y, fit_primary) = test_against_limits(
            ty,
            th,
            major == MajorPlacement::Bottom,
            ch,
            gap,
            ct,
            cb,
        );
        let (x, fit_secondary) = align_within_limits(tx, tw, cw, cl, cr, just);
        (point(px(x), px(y)), fit_primary && fit_secondary)
    } else {
        let (x, fit_primary) = test_against_limits(
            tx,
            tw,
            major == MajorPlacement::Right,
            cw,
            gap,
            cl,
            cr,
        );
        let (y, fit_secondary) = align_within_limits(ty, th, ch, ct, cb, just);
        (point(px(x), px(y)), fit_primary && fit_secondary)
    }
}

/// Port of `FlyoutBase::CalculatePlacementPrivate` & `PerformPlacementWithFallback`.
pub(crate) fn place_around_target(
    mode: FlyoutPlacementMode,
    target: Bounds<Pixels>,
    desired: Size<Pixels>,
    container: Bounds<Pixels>,
) -> PlacementResult {
    place_around_target_with_gap(mode, target, desired, container, FLYOUT_MARGIN)
}

/// Same as `place_around_target`, with a caller-specified gap between the target
/// and popup (e.g. to leave room for a `TeachingTip` beak).
pub(crate) fn place_around_target_with_gap(
    mode: FlyoutPlacementMode,
    target: Bounds<Pixels>,
    desired: Size<Pixels>,
    container: Bounds<Pixels>,
    gap: f32,
) -> PlacementResult {
    let clamped = size(
        desired.width.min(container.size.width).max(px(1.)),
        desired.height.min(container.size.height).max(px(1.)),
    );
    let initial = major_placement(mode);
    if initial == MajorPlacement::Full {
        let origin = point(
            container.left() + (container.size.width - clamped.width) / 2.,
            container.top() + (container.size.height - clamped.height) / 2.,
        );
        return PlacementResult {
            bounds: Bounds::new(origin, clamped),
            major: MajorPlacement::Full,
        };
    }
    let just = justification(mode);
    let order = match initial {
        MajorPlacement::Top => [
            MajorPlacement::Top,
            MajorPlacement::Bottom,
            MajorPlacement::Left,
            MajorPlacement::Right,
        ],
        MajorPlacement::Bottom => [
            MajorPlacement::Bottom,
            MajorPlacement::Top,
            MajorPlacement::Left,
            MajorPlacement::Right,
        ],
        MajorPlacement::Left => [
            MajorPlacement::Left,
            MajorPlacement::Right,
            MajorPlacement::Top,
            MajorPlacement::Bottom,
        ],
        MajorPlacement::Right => [
            MajorPlacement::Right,
            MajorPlacement::Left,
            MajorPlacement::Top,
            MajorPlacement::Bottom,
        ],
        MajorPlacement::Full => unreachable!(),
    };
    let (first_pos, fits) = try_placement(target, clamped, container, order[0], just, gap);
    if fits {
        return PlacementResult {
            bounds: Bounds::new(first_pos, clamped),
            major: order[0],
        };
    }
    for &fallback in &order[1..] {
        let (pos, ok) = try_placement(target, clamped, container, fallback, just, gap);
        if ok {
            return PlacementResult {
                bounds: Bounds::new(pos, clamped),
                major: fallback,
            };
        }
    }
    // None fit completely: keep first choice (already clamped inside container).
    PlacementResult {
        bounds: Bounds::new(first_pos, clamped),
        major: order[0],
    }
}

/// Which edge of a `TeachingTip` card carries the beak pointing at the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BeakSide {
    /// Card is below the target; beak points upward from the card's top edge.
    Top,
    /// Card is above the target; beak points downward from the card's bottom edge.
    Bottom,
    /// Card is to the right of the target; beak points left from the card's left edge.
    Left,
    /// Card is to the left of the target; beak points right from the card's right edge.
    Right,
}

impl PlacementResult {
    /// True when the placed popup intersects the target rect (e.g. tight no-fit fallback).
    pub(crate) fn overlaps(self, target: Bounds<Pixels>) -> bool {
        self.bounds.left() < target.right()
            && self.bounds.right() > target.left()
            && self.bounds.top() < target.bottom()
            && self.bounds.bottom() > target.top()
    }
}

/// Compute the beak edge and center offset along that edge from the resolved
/// placement and target center. Returns `None` when the target is offscreen,
/// overlapped by a no-fit fallback, or the card edge is too small for the beak.
pub(crate) fn resolve_beak(
    placed: PlacementResult,
    target: Bounds<Pixels>,
    visible_area: Bounds<Pixels>,
    corner_radius: f32,
    beak_half: f32,
) -> Option<(BeakSide, f32)> {
    // Suppress tail if the target is completely outside the visible container or overlapped.
    let target_visible = target.right() > visible_area.left()
        && target.left() < visible_area.right()
        && target.bottom() > visible_area.top()
        && target.top() < visible_area.bottom();
    if !target_visible || placed.overlaps(target) {
        return None;
    }
    let side = match placed.major {
        MajorPlacement::Top => BeakSide::Bottom,
        MajorPlacement::Bottom => BeakSide::Top,
        MajorPlacement::Left => BeakSide::Right,
        MajorPlacement::Right => BeakSide::Left,
        MajorPlacement::Full => return None,
    };
    let margin = corner_radius + beak_half + 2.;
    let (extent, raw_center) = match side {
        BeakSide::Top | BeakSide::Bottom => {
            let target_cx = f32::from(target.origin.x + target.size.width * 0.5);
            (
                f32::from(placed.bounds.size.width),
                target_cx - f32::from(placed.bounds.origin.x),
            )
        }
        BeakSide::Left | BeakSide::Right => {
            let target_cy = f32::from(target.origin.y + target.size.height * 0.5);
            (
                f32::from(placed.bounds.size.height),
                target_cy - f32::from(placed.bounds.origin.y),
            )
        }
    };
    if extent < margin * 2. {
        return None;
    }
    Some((side, raw_center.clamp(margin, extent - margin)))
}

/// Port of `FlyoutBase::UpdateTargetPosition` for point-anchored context menus.
pub(crate) fn place_at_point(
    anchor: Point<Pixels>,
    desired: Size<Pixels>,
    container: Bounds<Pixels>,
) -> PlacementResult {
    let clamped = size(
        desired.width.min(container.size.width).max(px(1.)),
        desired.height.min(container.size.height).max(px(1.)),
    );
    let fit = |at: Pixels, extent: Pixels, start: Pixels, end: Pixels| {
        let candidate = if at + extent > end {
            at - extent.min((at - start).max(px(0.)))
        } else {
            at
        };
        candidate.clamp(start, (end - extent).max(start))
    };
    let x = fit(anchor.x, clamped.width, container.left(), container.right());
    let y = fit(anchor.y, clamped.height, container.top(), container.bottom());
    // Exact match to FlyoutBase_partial.cpp:1886:
    // `(showAtVerticalOffset > presenterRect.Y) ? Top : Bottom`.
    let major = if anchor.y > y {
        MajorPlacement::Top
    } else {
        MajorPlacement::Bottom
    };
    PlacementResult {
        bounds: Bounds::new(point(x, y), clamped),
        major,
    }
}

/// Port of `CascadingMenuHelper::GetPositionAndDirection` (LTR) for `MenuFlyoutSubItem`.
/// Opens to the right of `parent_row` with `MENU_SUBITEM_OVERLAP` (4 DIP) horizontal overlap,
/// flipping left when right space is insufficient, and flipping upward when bottom space is insufficient.
pub(crate) fn place_sub_menu(
    parent_row: Bounds<Pixels>,
    desired: Size<Pixels>,
    container: Bounds<Pixels>,
) -> PlacementResult {
    let clamped = size(
        desired.width.min(container.size.width).max(px(1.)),
        desired.height.min(container.size.height).max(px(1.)),
    );
    let overlap = px(MENU_SUBITEM_OVERLAP);
    let right_space = container.right() - parent_row.right();
    let left_space = parent_row.left() - container.left();
    let raw_x = if clamped.width <= right_space {
        parent_row.right() - overlap
    } else if clamped.width <= left_space {
        parent_row.left() - clamped.width + overlap
    } else {
        container.right() - clamped.width
    };
    let x = raw_x.clamp(container.left(), (container.right() - clamped.width).max(container.left()));

    let bottom_space = container.bottom() - parent_row.top();
    let (raw_y, major) = if clamped.height <= bottom_space {
        (parent_row.top(), MajorPlacement::Bottom)
    } else {
        let top_space = parent_row.bottom() - container.top();
        if top_space >= clamped.height {
            (parent_row.bottom() - clamped.height, MajorPlacement::Top)
        } else {
            (container.top(), MajorPlacement::Top)
        }
    };
    let y = raw_y.clamp(container.top(), (container.bottom() - clamped.height).max(container.top()));
    PlacementResult {
        bounds: Bounds::new(point(x, y), clamped),
        major,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TransitionFrame {
    /// Top of the clipped flyout frame relative to final `bounds.top()`.
    pub(crate) clip_top: f32,
    /// Current visible height of the flyout frame.
    pub(crate) visible_height: f32,
    /// Y translation of the full-height content inside the clipped frame.
    pub(crate) content_offset_y: f32,
    /// Overall opacity (`1.0` during open/steady; linear `1.0 -> 0.0` during close).
    pub(crate) opacity: f32,
    /// Whether another animation frame is required.
    pub(crate) animating: bool,
    /// True once a closing transition has reached opacity 0.
    pub(crate) finished_closing: bool,
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Opening { started: Instant },
    Open,
    Closing { started: Instant, frozen_ratio: f32 },
}

/// Exact timing/geometry port of WinUI `MenuPopupThemeTransition`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MenuPopupTransition {
    direction: OpenDirection,
    phase: Phase,
}

impl MenuPopupTransition {
    pub(crate) fn opening(direction: OpenDirection, now: Instant, reduced_motion: bool) -> Self {
        Self {
            direction,
            phase: if reduced_motion {
                Phase::Open
            } else {
                Phase::Opening { started: now }
            },
        }
    }

    pub(crate) fn is_closing(&self) -> bool {
        matches!(self.phase, Phase::Closing { .. })
    }

    pub(crate) fn begin_close(&mut self, now: Instant, reduced_motion: bool) {
        if reduced_motion {
            self.phase = Phase::Closing {
                started: now,
                frozen_ratio: 1.,
            };
            return;
        }
        let frozen_ratio = self.open_ratio(now);
        self.phase = Phase::Closing {
            started: now,
            frozen_ratio,
        };
    }

    /// Fraction of full height currently revealed, in `[1 - MENU_CLOSED_RATIO, 1.0]`.
    fn open_ratio(&self, now: Instant) -> f32 {
        match self.phase {
            Phase::Open => 1.,
            Phase::Closing { frozen_ratio, .. } => frozen_ratio,
            Phase::Opening { started } => {
                let t = (now.saturating_duration_since(started).as_secs_f32() * 1000.
                    / MENU_OPEN_MS as f32)
                    .clamp(0., 1.);
                let eased = bezier(t, (0., 0.), (0., 1.));
                (1. - MENU_CLOSED_RATIO) + MENU_CLOSED_RATIO * eased
            }
        }
    }

    pub(crate) fn sample(
        &mut self,
        full_height: f32,
        now: Instant,
        reduced_motion: bool,
    ) -> TransitionFrame {
        let full_height = full_height.max(1.);
        if reduced_motion {
            return match self.phase {
                Phase::Closing { .. } => TransitionFrame {
                    clip_top: 0.,
                    visible_height: full_height,
                    content_offset_y: 0.,
                    opacity: 0.,
                    animating: false,
                    finished_closing: true,
                },
                Phase::Opening { .. } | Phase::Open => {
                    self.phase = Phase::Open;
                    TransitionFrame {
                        clip_top: 0.,
                        visible_height: full_height,
                        content_offset_y: 0.,
                        opacity: 1.,
                        animating: false,
                        finished_closing: false,
                    }
                }
            };
        }
        match self.phase {
            Phase::Opening { started } => {
                let elapsed_ms = now.saturating_duration_since(started).as_secs_f32() * 1000.;
                let t = (elapsed_ms / MENU_OPEN_MS as f32).clamp(0., 1.);
                let ratio = (1. - MENU_CLOSED_RATIO)
                    + MENU_CLOSED_RATIO * bezier(t, (0., 0.), (0., 1.));
                if t >= 1. {
                    self.phase = Phase::Open;
                }
                let visible_height = (full_height * ratio).max(1.);
                let (clip_top, content_offset_y) = match self.direction {
                    OpenDirection::Down => (0., -(full_height - visible_height)),
                    OpenDirection::Up => (full_height - visible_height, 0.),
                };
                TransitionFrame {
                    clip_top,
                    visible_height,
                    content_offset_y,
                    opacity: 1.,
                    animating: t < 1.,
                    finished_closing: false,
                }
            }
            Phase::Open => TransitionFrame {
                clip_top: 0.,
                visible_height: full_height,
                content_offset_y: 0.,
                opacity: 1.,
                animating: false,
                finished_closing: false,
            },
            Phase::Closing {
                started,
                frozen_ratio,
            } => {
                let elapsed_ms = now.saturating_duration_since(started).as_secs_f32() * 1000.;
                let t = (elapsed_ms / MENU_CLOSE_MS as f32).clamp(0., 1.);
                let visible_height = (full_height * frozen_ratio).max(1.);
                let (clip_top, content_offset_y) = match self.direction {
                    OpenDirection::Down => (0., -(full_height - visible_height)),
                    OpenDirection::Up => (full_height - visible_height, 0.),
                };
                TransitionFrame {
                    clip_top,
                    visible_height,
                    content_offset_y,
                    opacity: 1. - t,
                    animating: t < 1.,
                    finished_closing: t >= 1.,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn default_top_placement_centers_above_target_with_winui_margin_and_falls_back_to_bottom() {
        let container = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(720.)));
        let menu = size(px(160.), px(200.));

        let middle = Bounds::new(point(px(500.), px(400.)), size(px(32.), px(32.)));
        let placed = place_around_target(FlyoutPlacementMode::Top, middle, menu, container);
        assert_eq!(placed.major, MajorPlacement::Top);
        assert_eq!(placed.open_direction(), OpenDirection::Up);
        assert_eq!(placed.bounds.origin, point(px(436.), px(196.)));
        assert_eq!(placed.bounds.bottom(), px(396.));

        let near_top = Bounds::new(point(px(500.), px(80.)), size(px(32.), px(32.)));
        let flipped = place_around_target(FlyoutPlacementMode::Top, near_top, menu, container);
        assert_eq!(flipped.major, MajorPlacement::Bottom);
        assert_eq!(flipped.open_direction(), OpenDirection::Down);
        assert_eq!(flipped.bounds.origin, point(px(436.), px(116.)));
    }

    #[test]
    fn edge_aligned_placements_align_matching_button_edges() {
        let container = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(720.)));
        let button = Bounds::new(point(px(200.), px(300.)), size(px(80.), px(32.)));
        let menu = size(px(140.), px(120.));

        let bottom_left = place_around_target(
            FlyoutPlacementMode::BottomEdgeAlignedLeft,
            button,
            menu,
            container,
        );
        assert_eq!(bottom_left.major, MajorPlacement::Bottom);
        assert_eq!(bottom_left.bounds.left(), button.left());
        assert_eq!(bottom_left.bounds.top(), button.bottom() + px(FLYOUT_MARGIN));

        let bottom_right = place_around_target(
            FlyoutPlacementMode::BottomEdgeAlignedRight,
            button,
            menu,
            container,
        );
        assert_eq!(bottom_right.major, MajorPlacement::Bottom);
        assert_eq!(bottom_right.bounds.right(), button.right());
        assert_eq!(
            bottom_right.bounds.top(),
            button.bottom() + px(FLYOUT_MARGIN)
        );
    }

    #[test]
    fn point_placement_flips_direction_when_menu_opens_above_cursor() {
        let container = Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(600.)));
        let menu = size(px(150.), px(180.));

        let below = place_at_point(point(px(200.), px(200.)), menu, container);
        assert_eq!(below.bounds.origin, point(px(200.), px(200.)));
        assert_eq!(below.open_direction(), OpenDirection::Down);

        let flipped = place_at_point(point(px(950.), px(550.)), menu, container);
        assert_eq!(flipped.bounds.bottom_right(), point(px(950.), px(550.)));
        assert_eq!(flipped.open_direction(), OpenDirection::Up);
    }

    #[test]
    fn sub_menu_placement_overlaps_4dip_and_flips_left_and_up_near_screen_edges() {
        let work = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(720.)));
        let sub = size(px(180.), px(140.));

        // Room to right and bottom: opens right with 4 DIP overlap, aligned to row top.
        let mid_row = Bounds::new(point(px(300.), px(200.)), size(px(160.), px(36.)));
        let right_down = place_sub_menu(mid_row, sub, work);
        assert_eq!(right_down.bounds.left(), px(300. + 160. - MENU_SUBITEM_OVERLAP));
        assert_eq!(right_down.bounds.top(), px(200.));
        assert_eq!(right_down.open_direction(), OpenDirection::Down);

        // Near bottom-right corner (like a tray menu): flips left with 4 DIP overlap and opens upward.
        let tray_row = Bounds::new(point(px(1100.), px(640.)), size(px(172.), px(36.)));
        let left_up = place_sub_menu(tray_row, sub, work);
        assert_eq!(left_up.bounds.left(), px(1100. - 180. + MENU_SUBITEM_OVERLAP));
        assert_eq!(left_up.bounds.bottom(), px(640. + 36.));
        assert_eq!(left_up.open_direction(), OpenDirection::Up);
    }

    #[test]
    fn menu_popup_transition_matches_winui_durations_closed_ratio_and_directions() {
        let start = Instant::now();
        let mut down = MenuPopupTransition::opening(OpenDirection::Down, start, false);
        let f0 = down.sample(200., start, false);
        assert_eq!(f0.clip_top, 0.);
        assert_eq!(f0.visible_height, 100.);
        assert_eq!(f0.content_offset_y, -100.);
        assert_eq!(f0.opacity, 1.);
        assert!(f0.animating);

        let f_mid = down.sample(200., start + Duration::from_millis(80), false);
        assert!(f_mid.visible_height > 150. && f_mid.visible_height < 200.);
        assert_eq!(f_mid.content_offset_y, -(200. - f_mid.visible_height));

        let f_end = down.sample(200., start + Duration::from_millis(250), false);
        assert_eq!(f_end.visible_height, 200.);
        assert_eq!(f_end.content_offset_y, 0.);
        assert!(!f_end.animating);

        let mut up = MenuPopupTransition::opening(OpenDirection::Up, start, false);
        let u0 = up.sample(200., start, false);
        assert_eq!(u0.clip_top, 100.);
        assert_eq!(u0.visible_height, 100.);
        assert_eq!(u0.content_offset_y, 0.);

        let close_at = start + Duration::from_millis(40);
        up.begin_close(close_at, false);
        let c0 = up.sample(200., close_at, false);
        assert!(c0.visible_height > 100. && c0.visible_height < 200.);
        assert_eq!(c0.opacity, 1.);
        let c_end = up.sample(200., close_at + Duration::from_millis(83), false);
        assert_eq!(c_end.opacity, 0.);
        assert!(c_end.finished_closing);

        let mut reduced = MenuPopupTransition::opening(OpenDirection::Up, start, true);
        let r0 = reduced.sample(200., start, true);
        assert_eq!(r0.visible_height, 200.);
        assert!(!r0.animating);
    }

    #[test]
    fn resolve_beak_handles_all_four_directions_clamping_offscreen_and_overlap() {
        let container = Bounds::new(point(px(0.), px(0.)), size(px(800.), px(600.)));
        let card = size(px(280.), px(120.));
        let gap = 10.;

        for (mode, expected_side) in [
            (FlyoutPlacementMode::Top, BeakSide::Bottom),
            (FlyoutPlacementMode::Bottom, BeakSide::Top),
            (FlyoutPlacementMode::Left, BeakSide::Right),
            (FlyoutPlacementMode::Right, BeakSide::Left),
        ] {
            let target = Bounds::new(point(px(360.), px(280.)), size(px(80.), px(32.)));
            let placed = place_around_target_with_gap(mode, target, card, container, gap);
            let (side, center) =
                resolve_beak(placed, target, container, 8., 8.).expect("beak visible");
            assert_eq!(side, expected_side);
            assert!(center >= 18.);
        }

        // Clamps beak away from rounded corners when target sits near container edge.
        let left_edge = Bounds::new(point(px(4.), px(200.)), size(px(16.), px(24.)));
        let placed = place_around_target_with_gap(
            FlyoutPlacementMode::Bottom,
            left_edge,
            card,
            container,
            gap,
        );
        let (side, center) = resolve_beak(placed, left_edge, container, 8., 8.).expect("clamped");
        assert_eq!(side, BeakSide::Top);
        assert_eq!(center, 18.);

        // Suppresses beak when target is scrolled offscreen.
        let offscreen = Bounds::new(point(px(200.), px(-60.)), size(px(80.), px(32.)));
        assert_eq!(resolve_beak(placed, offscreen, container, 8., 8.), None);

        // Suppresses beak when tight container forces no-fit overlap.
        let tiny = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(150.)));
        let mid = Bounds::new(point(px(100.), px(60.)), size(px(100.), px(32.)));
        let overlapped = place_around_target_with_gap(FlyoutPlacementMode::Top, mid, card, tiny, gap);
        assert!(overlapped.overlaps(mid));
        assert_eq!(resolve_beak(overlapped, mid, tiny, 8., 8.), None);
    }
}
