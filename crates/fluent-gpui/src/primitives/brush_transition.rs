use std::time::{Duration, Instant};

use gpui::Rgba;

pub(crate) const CONTROL_BRUSH_DURATION: Duration = Duration::from_millis(83);

/// A solid brush transition, settling immediately with reduced motion.
pub(crate) struct BrushTransition {
    from: Rgba,
    to: Rgba,
    start: Instant,
    duration: Duration,
}

impl BrushTransition {
    pub(crate) fn new(color: Rgba, now: Instant) -> Self {
        Self {
            from: color,
            to: color,
            start: now,
            duration: CONTROL_BRUSH_DURATION,
        }
    }

    pub(crate) fn with_duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    fn sample(&self, now: Instant) -> (Rgba, bool) {
        if self.from == self.to {
            return (self.to, false);
        }
        let t = (now.saturating_duration_since(self.start).as_secs_f32()
            / self.duration.as_secs_f32())
        .min(1.);
        if t >= 1. {
            return (self.to, false);
        }
        let mix = |a, b| a + (b - a) * t;
        (
            Rgba {
                r: mix(self.from.r, self.to.r),
                g: mix(self.from.g, self.to.g),
                b: mix(self.from.b, self.to.b),
                a: mix(self.from.a, self.to.a),
            },
            true,
        )
    }

    pub(crate) fn paint(&mut self, target: Rgba, now: Instant, reduced: bool) -> (Rgba, bool) {
        if reduced {
            *self = Self::new(target, now).with_duration(self.duration);
            return (target, false);
        }
        if target != self.to {
            self.from = self.sample(now).0;
            self.to = target;
            self.start = now;
        }
        self.sample(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::rgba;

    #[test]
    fn retargets_without_a_jump_and_finishes_in_83_ms() {
        let time = Instant::now();
        let mut brush = BrushTransition::new(rgba(0xffffff0f), time);
        let hover = rgba(0xffffff15);
        assert!(brush.paint(hover, time, false).1);
        let then = time + Duration::from_millis(40);
        let (mid, _) = brush.paint(hover, then, false);
        assert_eq!(brush.paint(rgba(0xffffff08), then, false), (mid, true));
        assert_eq!(
            brush.paint(rgba(0xffffff08), then + CONTROL_BRUSH_DURATION, false),
            (rgba(0xffffff08), false)
        );
        assert_eq!(
            brush.paint(hover, then + CONTROL_BRUSH_DURATION, true),
            (hover, false)
        );
    }
}
