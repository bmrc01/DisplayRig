use std::time::Instant;

pub(crate) fn bezier(time: f32, (x1, y1): (f32, f32), (x2, y2): (f32, f32)) -> f32 {
    if time <= 0. || time >= 1. {
        return time.clamp(0., 1.);
    }
    let coord = |t: f32, a: f32, b: f32| {
        let u = 1. - t;
        3. * u * u * t * a + 3. * u * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..20 {
        let midpoint = (lo + hi) * 0.5;
        if coord(midpoint, x1, x2) < time {
            lo = midpoint;
        } else {
            hi = midpoint;
        }
    }
    coord((lo + hi) * 0.5, y1, y2)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MotionSpec {
    pub(crate) target: f32,
    pub(crate) duration_ms: u64,
    pub(crate) curve: ((f32, f32), (f32, f32)),
}

#[derive(Clone, Copy)]
pub(crate) struct Motion {
    pub(crate) from: f32,
    pub(crate) spec: MotionSpec,
    pub(crate) since: Instant,
}

impl Motion {
    pub(crate) fn new(value: f32, at: Instant) -> Self {
        Self {
            from: value,
            spec: MotionSpec {
                target: value,
                duration_ms: 0,
                curve: ((0., 0.), (0., 1.)),
            },
            since: at,
        }
    }
    pub(crate) fn value(&self, time: Instant) -> (f32, bool) {
        if self.from == self.spec.target || self.spec.duration_ms == 0 {
            return (self.spec.target, false);
        }
        let t = (time.saturating_duration_since(self.since).as_secs_f32() * 1000.
            / self.spec.duration_ms as f32)
            .min(1.);
        if t == 1. {
            return (self.spec.target, false);
        }
        (
            self.from
                + (self.spec.target - self.from) * bezier(t, self.spec.curve.0, self.spec.curve.1),
            true,
        )
    }
    pub(crate) fn apply(&mut self, spec: MotionSpec, time: Instant, reduced: bool) -> (f32, bool) {
        if reduced {
            *self = Self::new(spec.target, time);
        } else if self.spec != spec {
            *self = Self {
                from: self.value(time).0,
                spec,
                since: time,
            };
        }
        self.value(time)
    }
    pub(crate) fn update(
        &mut self,
        target: f32,
        time: Instant,
        ms: u64,
        reduced: bool,
    ) -> (f32, bool) {
        self.apply(
            MotionSpec {
                target,
                duration_ms: ms,
                curve: ((0., 0.), (0., 1.)),
            },
            time,
            reduced,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn animations_retarget_without_a_jump_and_honor_reduced_motion() {
        let t = Instant::now();
        let mut value = Motion::new(0., t);
        assert_eq!(value.update(1., t, 100, false), (0., true));
        let middle = t + std::time::Duration::from_millis(35);
        let before = value.value(middle).0;
        assert_eq!(value.update(0., middle, 100, false), (before, true));
        assert_eq!(value.update(1., middle, 100, true), (1., false));
    }
}
