use gpui::{App, IntoElement, Rgba, Window, div, prelude::*, px, rgba};

/// Line layout used by WinUI navigation item separators.
#[derive(Debug, Default, Clone, Copy)]
pub enum NavigationViewItemSeparatorOrientation {
    /// Horizontal divider in the expanded or compact side pane.
    #[default]
    Horizontal,
    /// Vertical divider in top navigation.
    Vertical,
}

use crate::generated::navigation_tokens::{DIVIDER_DARK, DIVIDER_LIGHT, SEPARATOR_HEIGHT};
const STROKE: f32 = SEPARATOR_HEIGHT;
const BEFORE: f32 = 3.;
const AFTER: f32 = 4.;
const TOP_NAV_LINE_HEIGHT: f32 = 24.;

fn default_stroke(light: bool) -> Rgba {
    rgba(if light { DIVIDER_LIGHT } else { DIVIDER_DARK })
}

/// A decorative, non-focusable separator with WinUI's navigation metrics.
#[derive(IntoElement)]
pub struct NavigationViewItemSeparator {
    orientation: NavigationViewItemSeparatorOrientation,
    foreground: Rgba,
}

impl NavigationViewItemSeparator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn orientation(mut self, orientation: NavigationViewItemSeparatorOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    pub fn light_theme(self, light: bool) -> Self {
        self.foreground(default_stroke(light))
    }

    /// Overrides the default divider stroke, e.g. for a high-contrast palette.
    pub fn foreground(mut self, foreground: Rgba) -> Self {
        self.foreground = foreground;
        self
    }
}

impl Default for NavigationViewItemSeparator {
    fn default() -> Self {
        Self {
            orientation: NavigationViewItemSeparatorOrientation::Horizontal,
            foreground: default_stroke(false),
        }
    }
}

impl RenderOnce for NavigationViewItemSeparator {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let line = div().bg(self.foreground);
        let layout = div().flex_shrink_0();
        match self.orientation {
            NavigationViewItemSeparatorOrientation::Horizontal => layout
                .w_full()
                .pt(px(BEFORE))
                .pb(px(AFTER))
                .child(line.w_full().h(px(STROKE))),
            NavigationViewItemSeparatorOrientation::Vertical => layout
                .self_center()
                .pl(px(BEFORE))
                .pr(px(AFTER))
                .child(line.w(px(STROKE)).h(px(TOP_NAV_LINE_HEIGHT))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divider_resources_match_winui() {
        assert_eq!(default_stroke(false), rgba(0xffffff15));
        assert_eq!(default_stroke(true), rgba(0x0000000f));
        assert_eq!(BEFORE + STROKE + AFTER, 8.);
        assert_eq!(TOP_NAV_LINE_HEIGHT, 24.);
    }
}
