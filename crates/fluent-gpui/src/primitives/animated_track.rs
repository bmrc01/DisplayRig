//! Shared sampler for normalized Windows Composition tracks.
use crate::primitives::motion::bezier;

pub(crate) enum Curve {
    // At the next frame's time (HoldThenStep).
    Hold,
    // Immediately after the previous frame (StepThenHold).
    Jump,
    Bezier((f32, f32), (f32, f32)),
}

impl Curve {
    fn sample(&self, t: f32) -> f32 {
        match *self {
            Self::Hold => f32::from(t >= 1.),
            Self::Jump => f32::from(t > 0.),
            Self::Bezier(a, b) => bezier(t, a, b),
        }
    }
}

pub(crate) struct Frame {
    pub position: f32,
    pub value: [f32; 2],
    pub curve: Curve,
}

pub(crate) struct Marker {
    pub name: &'static str,
    pub position: f32,
}

pub(crate) struct Track {
    pub name: &'static str,
    pub frames: &'static [Frame],
}

impl Track {
    pub fn sample(&self, progress: f32) -> [f32; 2] {
        let first = &self.frames[0];
        if progress <= first.position {
            return first.value;
        }
        for pair in self.frames.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            if progress <= b.position {
                let t = b
                    .curve
                    .sample((progress - a.position) / (b.position - a.position));
                return [
                    a.value[0] + (b.value[0] - a.value[0]) * t,
                    a.value[1] + (b.value[1] - a.value[1]) * t,
                ];
            }
        }
        self.frames.last().unwrap().value
    }
}

pub(crate) struct Polyline {
    pub name: &'static str,
    pub points: &'static [[f32; 2]],
}

pub(crate) struct Asset {
    pub duration_ticks: u64,
    pub markers: &'static [Marker],
    pub tracks: &'static [Track],
    pub geometries: &'static [Polyline],
}

impl Asset {
    pub fn duration(self: &Self) -> f32 {
        self.duration_ticks as f32 / 10_000_000.
    }

    pub fn track(&self, name: &str) -> Option<&Track> {
        self.tracks.iter().find(|t| t.name == name)
    }

    pub fn polyline(&self, name: &str) -> Option<&Polyline> {
        self.geometries.iter().find(|g| g.name == name)
    }

    pub fn segment(&self, from: &str, to: &str) -> Option<[f32; 2]> {
        let marker = |name| {
            self.markers
                .iter()
                .find(|m| m.name == name)
                .map(|m| m.position)
        };
        Some([marker(from)?, marker(to)?])
    }
}

/// Length-based trim, independent of whether the shape is a tick or another
/// open line figure.
pub(crate) fn trimmed_polyline(points: &[[f32; 2]], fraction: f32) -> Vec<[f32; 2]> {
    let length = |p: &[[f32; 2]]| (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1]);
    let mut remaining = points.windows(2).map(length).sum::<f32>() * fraction.clamp(0., 1.);
    let Some(first) = points.first().copied() else {
        return Vec::new();
    };
    let mut result = vec![first];
    for pair in points.windows(2) {
        if remaining <= 0. {
            break;
        }
        let span = length(pair);
        if remaining >= span {
            result.push(pair[1]);
            remaining -= span;
        } else {
            let t = remaining / span;
            result.push([
                pair[0][0] + (pair[1][0] - pair[0][0]) * t,
                pair[0][1] + (pair[1][1] - pair[0][1]) * t,
            ]);
            break;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated::animated_tracks::{
        ANIMATED_ACCEPT_VISUAL_SOURCE as ACCEPT,
        ANIMATED_CHEVRON_DOWN_SMALL_VISUAL_SOURCE as CHEVRON,
    };

    #[test]
    fn one_sampler_reads_trim_and_offset_from_different_assets() {
        let [a, b] = ACCEPT
            .segment("NormalOffToNormalOn_Start", "NormalOffToNormalOn_End")
            .unwrap();
        let trim = ACCEPT.track("TrimEndScalarAnimation_0_to_1_4").unwrap();
        assert!(trim.sample(a)[0] < 0.01);
        assert!(trim.sample((a + b) / 2.)[0] > 0.);
        assert_eq!(trim.sample(b)[0], 1.);
        let offset = CHEVRON.track("OffsetVector2Animation_0").unwrap();
        assert_eq!(offset.sample(0.), [24., 24.]);
        assert_eq!(offset.sample(0.344827592), [24., 31.5]);
        assert_eq!(offset.sample(1.), [24., 24.]);
    }

    #[test]
    fn trim_uses_distance_across_segments() {
        let points = [[0., 0.], [4., 0.], [4., 2.]];
        assert_eq!(trimmed_polyline(&points, 0.5), [[0., 0.], [3., 0.]]);
        assert_eq!(trimmed_polyline(&points, 1.), points);
    }
}
