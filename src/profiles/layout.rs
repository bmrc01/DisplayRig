//! Saved monitor modes and matching rules.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Orientation {
    Landscape,
    Portrait,
    LandscapeFlipped,
    PortraitFlipped,
}

impl Orientation {
    pub const ALL: [Self; 4] = [
        Self::Landscape,
        Self::Portrait,
        Self::LandscapeFlipped,
        Self::PortraitFlipped,
    ];

    pub fn swaps_axes(self) -> bool {
        matches!(self, Self::Portrait | Self::PortraitFlipped)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Landscape => tr!("landscape"),
            Self::Portrait => tr!("portrait"),
            Self::LandscapeFlipped => tr!("landscape_flipped"),
            Self::PortraitFlipped => tr!("portrait_flipped"),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct DesktopMode {
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
}

impl DesktopMode {
    pub fn is_primary(self) -> bool {
        (self.x, self.y) == (0, 0)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct RefreshRate {
    pub numerator: u32,
    pub denominator: u32,
}

impl RefreshRate {
    pub fn hz(self) -> f64 {
        f64::from(self.numerator) / f64::from(self.denominator)
    }
}

// Legacy profiles and ad hoc selections can leave individual fields unspecified.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct DisplaySettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orientation: Option<Orientation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<DesktopMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_rate: Option<RefreshRate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale_percent: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hdr_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nominal_refresh_rate: bool,
}

impl DisplaySettings {
    pub fn resolution(self) -> Option<(u32, u32)> {
        self.mode.map(|mode| match self.orientation {
            // CCD stores the source dimensions before applying path rotation.
            Some(Orientation::Portrait | Orientation::PortraitFlipped) => (mode.height, mode.width),
            _ => (mode.width, mode.height),
        })
    }
}

pub(crate) type Layout = BTreeMap<String, DisplaySettings>;

pub(crate) fn layout_matches(requested: &Layout, actual: &Layout) -> bool {
    settings_match(requested, actual, true)
}

pub(crate) fn topology_matches(requested: &Layout, actual: &Layout) -> bool {
    settings_match(requested, actual, false)
}

fn settings_match(requested: &Layout, actual: &Layout, compare_settings: bool) -> bool {
    !requested.is_empty()
        && requested.len() == actual.len()
        && requested.iter().all(|(id, expected)| {
            actual.get(id).is_some_and(|current| {
                expected
                    .orientation
                    .is_none_or(|value| current.orientation == Some(value))
                    && expected.mode.is_none_or(|mode| current.mode == Some(mode))
                    && (!compare_settings
                        || expected
                            .hdr_enabled
                            .is_none_or(|hdr| current.hdr_enabled == Some(hdr)))
                    && (!compare_settings
                        || expected
                            .scale_percent
                            .is_none_or(|scale| current.scale_percent == Some(scale)))
                    && expected.refresh_rate.is_none_or(|rate| {
                        let tolerance = if expected.nominal_refresh_rate {
                            1.0
                        } else {
                            0.001
                        };
                        current
                            .refresh_rate
                            .is_some_and(|current| (rate.hz() - current.hz()).abs() < tolerance)
                    })
            })
        })
}
