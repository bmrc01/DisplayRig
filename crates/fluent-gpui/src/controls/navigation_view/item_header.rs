use std::time::Instant;

use gpui::{App, FontWeight, IntoElement, Rgba, SharedString, Window, div, prelude::*, px, rgba};

use crate::primitives::motion::bezier;

const HEIGHT: f32 = 40.;
const TRANSITION_END: f32 = 200.;
const FADE: f32 = 100.;

fn opacity(expanded: bool, elapsed_ms: f32) -> f32 {
    let t = if expanded {
        elapsed_ms - FADE
    } else {
        elapsed_ms
    };
    let eased = bezier((t / FADE).clamp(0., 1.), (0., 0.35), (0.15, 1.));
    if expanded { eased } else { 1. - eased }
}

struct Motion {
    expanded: bool,
    changed: Option<Instant>,
}

/// A noninteractive section label matching the WinUI NavigationView header template.
#[derive(IntoElement)]
pub struct NavigationViewItemHeader {
    id: SharedString,
    label: SharedString,
    expanded: bool,
    top: bool,
    foreground: Rgba,
}

impl NavigationViewItemHeader {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            expanded: true,
            top: false,
            foreground: rgba(0xffffffc5),
        }
    }

    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    pub fn top(mut self, top: bool) -> Self {
        self.top = top;
        self
    }

    pub fn light_theme(self, light: bool) -> Self {
        self.foreground(rgba(if light { 0x0000009e } else { 0xffffffc5 }))
    }

    pub fn foreground(mut self, foreground: Rgba) -> Self {
        self.foreground = foreground;
        self
    }
}

impl RenderOnce for NavigationViewItemHeader {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let reduced = cx.reduce_motion();
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| {
            std::cell::RefCell::new(Motion {
                expanded: self.expanded,
                changed: None,
            })
        });
        let mut state = state.read(cx).borrow_mut();
        if state.expanded != self.expanded {
            state.expanded = self.expanded;
            state.changed = Some(now);
        }
        let elapsed = state.changed.map_or(TRANSITION_END, |t| {
            now.duration_since(t).as_secs_f32() * 1000.
        });
        let moving = !reduced && elapsed < TRANSITION_END;
        if moving {
            window.request_animation_frame();
        } else {
            state.changed = None;
        }
        let alpha = opacity(self.expanded, if moving { elapsed } else { TRANSITION_END });
        let horizontal = if self.top { 12. } else { 16. };
        div()
            .relative()
            .h(px(if self.expanded { HEIGHT } else { 0. }))
            .flex_shrink_0()
            .when(self.expanded || moving, |el| {
                let label = div()
                    .h(px(HEIGHT))
                    .px(px(horizontal))
                    .flex()
                    .items_center()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(self.foreground)
                    .whitespace_nowrap()
                    .opacity(alpha)
                    .child(self.label);
                el.child(if self.expanded {
                    label
                } else {
                    label.absolute().top_0().left_0()
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_fades_with_winui_keyframes() {
        assert_eq!(opacity(true, 0.), 0.);
        assert_eq!(opacity(true, 100.), 0.);
        assert!(opacity(true, 150.) > 0.5);
        assert_eq!(opacity(true, 200.), 1.);
        assert_eq!(opacity(false, 0.), 1.);
        assert_eq!(opacity(false, 100.), 0.);
    }
}
