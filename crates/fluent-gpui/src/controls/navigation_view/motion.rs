//! Lateral NavigationView motion, based on the pinned upstream sources in README.
use crate::primitives::motion::bezier;
use std::time::{Duration, Instant};

const INDICATOR_TIME: Duration = Duration::from_millis(600);
const PANE_TIME: Duration = Duration::from_millis(350);
const TURN: f32 = 0.333;
pub(crate) const INDICATOR_HEIGHT: f32 = 16.;

fn settle(time: f32) -> f32 {
    bezier(time, (0.1, 0.9), (0.2, 1.0))
}

/// The incoming indicator stretches toward the next row, then collapses on that row.
pub(crate) fn indicator_frame(from: f32, to: f32, time: f32) -> (f32, f32) {
    let distance = (to - from).abs();
    if time < TURN {
        let stretched = distance * bezier(time / TURN, (0.9, 0.1), (1.0, 0.2));
        (
            if to >= from { from } else { from - stretched },
            INDICATOR_HEIGHT + stretched,
        )
    } else {
        let remaining = distance * (1. - settle((time - TURN) / (1. - TURN)));
        (
            if to >= from { to - remaining } else { to },
            INDICATOR_HEIGHT + remaining,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowAnchor {
    Menu(usize),
    Footer(usize),
}

impl RowAnchor {
    pub(crate) fn same_group(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Menu(_), Self::Menu(_)) | (Self::Footer(_), Self::Footer(_))
        )
    }
}

/// Each indicator stays in its own row and scales from the edge facing the transition.
pub(crate) fn grouped_indicator_frame(from: f32, to: f32, time: f32) -> [(f32, f32); 2] {
    let amount = settle(time.clamp(0., 1.));
    let outgoing = INDICATOR_HEIGHT * (1. - amount);
    let incoming = INDICATOR_HEIGHT * amount;
    if to >= from {
        [
            (from + INDICATOR_HEIGHT - outgoing, outgoing),
            (to, incoming),
        ]
    } else {
        [
            (from, outgoing),
            (to + INDICATOR_HEIGHT - incoming, incoming),
        ]
    }
}

#[derive(Default)]
pub(crate) struct Motion {
    width: Option<f32>,
    pane: Option<(f32, Instant)>,
    selection: Option<RowAnchor>,
    indicator: Option<(RowAnchor, Instant)>,
}

fn elapsed(now: Instant, started: Instant, duration: Duration) -> f32 {
    (now.saturating_duration_since(started).as_secs_f32() / duration.as_secs_f32()).min(1.)
}

impl Motion {
    pub(crate) fn pane(&mut self, target: f32, now: Instant, reduce: bool) -> (f32, bool) {
        let old = self.width.replace(target).unwrap_or(target);
        let current = self.pane.map_or(old, |(from, time)| {
            from + (old - from) * settle(elapsed(now, time, PANE_TIME))
        });
        if reduce {
            self.pane = None;
            return (target, false);
        }
        if old != target {
            self.pane = Some((current, now));
        }
        if let Some((from, time)) = self.pane {
            let progress = elapsed(now, time, PANE_TIME);
            if progress < 1. {
                return (from + (target - from) * settle(progress), true);
            }
        }
        self.pane = None;
        (target, false)
    }

    pub(crate) fn indicator(
        &mut self,
        target: Option<RowAnchor>,
        now: Instant,
        reduce: bool,
    ) -> Option<(RowAnchor, RowAnchor, f32)> {
        let old = std::mem::replace(&mut self.selection, target);
        let Some(new) = target else {
            self.indicator = None;
            return None;
        };
        if reduce {
            self.indicator = None;
            return Some((new, new, 1.));
        }
        if old != Some(new) {
            self.indicator = old.map(|from| (from, now));
        }
        if let Some((from, time)) = self.indicator {
            let progress = elapsed(now, time, INDICATOR_TIME);
            if progress < 1. {
                return Some((from, new, progress));
            }
        }
        self.indicator = None;
        Some((new, new, 1.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indicator_spans_the_rows_at_the_turn_in_both_directions() {
        assert_eq!(indicator_frame(10., 50., 0.), (10., 16.));
        assert_eq!(indicator_frame(50., 10., 0.), (50., 16.));
        assert_eq!(indicator_frame(10., 50., TURN), (10., 56.));
        assert_eq!(indicator_frame(50., 10., TURN), (10., 56.));
        assert_eq!(indicator_frame(10., 50., 1.), (50., 16.));
    }

    #[test]
    fn selection_animates_locally_between_menu_and_footer() {
        let now = Instant::now();
        let mut motion = Motion::default();
        let home = RowAnchor::Menu(0);
        let examples = RowAnchor::Menu(1);
        let settings = RowAnchor::Footer(0);
        motion.indicator(Some(home), now, false);
        assert_eq!(
            motion.indicator(Some(examples), now, false),
            Some((home, examples, 0.))
        );
        assert_eq!(
            motion.indicator(Some(settings), now, false),
            Some((examples, settings, 0.))
        );
        assert_eq!(
            motion.indicator(Some(home), now, false),
            Some((settings, home, 0.))
        );
    }

    #[test]
    fn grouped_indicators_never_draw_in_the_gap() {
        for (from, to) in [(10., 500.), (500., 10.)] {
            for step in 0..=100 {
                let [old, new] = grouped_indicator_frame(from, to, step as f32 / 100.);
                assert!(old.0 >= from && old.0 + old.1 <= from + INDICATOR_HEIGHT + 0.001);
                assert!(new.0 >= to && new.0 + new.1 <= to + INDICATOR_HEIGHT + 0.001);
            }
        }
        assert_eq!(
            grouped_indicator_frame(10., 500., 0.),
            [(10., 16.), (500., 0.)]
        );
        assert_eq!(grouped_indicator_frame(10., 500., 1.)[1], (500., 16.));
        let [(old_top, _), (new_top, new_height)] = grouped_indicator_frame(500., 10., 0.25);
        assert_eq!(old_top, 500.);
        assert!((new_top + new_height - 26.).abs() < 0.001);
    }

    #[test]
    fn pane_uses_reduced_motion_and_retargets_from_its_current_width() {
        let now = Instant::now();
        let mut motion = Motion::default();
        assert_eq!(motion.pane(48., now, false), (48., false));
        assert_eq!(motion.pane(320., now, false), (48., true));
        let then = now + Duration::from_millis(100);
        let (width, _) = motion.pane(320., then, false);
        assert!(width > 48. && width < 320.);
        assert_eq!(motion.pane(48., then, false), (width, true));
        assert_eq!(motion.pane(48., then, true), (48., false));
    }
}
