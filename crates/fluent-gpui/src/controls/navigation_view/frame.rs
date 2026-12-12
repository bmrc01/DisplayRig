use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

use gpui::{AnyElement, App, SharedString, Window, div, prelude::*, px};

use crate::primitives::motion::bezier;

const EXIT_MS: f32 = 150.;
const ENTER_MS: f32 = 300.;
const OFFSET_Y: f32 = 140.;

/// A content host that plays the WinUI entrance motion when its page key changes.
/// Pass the prior page element to include the outgoing fade.
#[derive(IntoElement)]
pub struct NavigationFrame<Key: Clone + Eq + 'static> {
    id: SharedString,
    page: Key,
    content: AnyElement,
    outgoing: Option<AnyElement>,
}

impl<Key: Clone + Eq + 'static> NavigationFrame<Key> {
    pub fn new(id: impl Into<SharedString>, page: Key, content: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            page,
            content: content.into_any_element(),
            outgoing: None,
        }
    }

    pub fn outgoing_content(mut self, content: impl IntoElement) -> Self {
        self.outgoing = Some(content.into_any_element());
        self
    }
}

struct State<Key> {
    page: Key,
    started: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Exit(f32),
    Enter(f32),
    Settled,
}

fn phase(elapsed: Duration, has_outgoing: bool) -> Phase {
    let ms = elapsed.as_secs_f32() * 1000.;
    let exit = if has_outgoing { EXIT_MS } else { 0. };
    if ms < exit {
        let opacity = 1. - bezier(ms / EXIT_MS, (0.7, 0.0), (1.0, 0.5));
        return Phase::Exit(opacity);
    }
    if ms >= exit + ENTER_MS {
        return Phase::Settled;
    }
    let progress = (ms - exit).max(0.) / ENTER_MS;
    let offset = OFFSET_Y * (1. - bezier(progress, (0.1, 0.9), (0.2, 1.0)));
    Phase::Enter(offset)
}

impl<Key: Clone + Eq + 'static> RenderOnce for NavigationFrame<Key> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            page,
            content,
            outgoing,
        } = self;
        let state = window.use_keyed_state(id.clone(), cx, |_, _| {
            RefCell::new(State {
                page: page.clone(),
                started: None,
            })
        });
        let now = Instant::now();
        let phase = {
            let mut state = state.read(cx).borrow_mut();
            if state.page != page {
                state.page = page;
                state.started = Some(now);
            }
            if cx.reduce_motion() {
                state.started = None;
            }
            let current = state.started.map_or(Phase::Settled, |started| {
                phase(now.saturating_duration_since(started), outgoing.is_some())
            });
            if current == Phase::Settled {
                state.started = None;
            }
            current
        };
        if phase != Phase::Settled {
            window.request_animation_frame();
        }
        let scene = div().id(id).relative().size_full().overflow_hidden();
        match phase {
            Phase::Exit(opacity) => scene
                .child(
                    div()
                        .size_full()
                        .opacity(opacity)
                        .child(outgoing.expect("outgoing phase requires content")),
                )
                .child(div().absolute().top_0().left_0().size_full().occlude()),
            Phase::Enter(offset) => scene.child(
                div()
                    .absolute()
                    .top(px(offset))
                    .left_0()
                    .size_full()
                    .child(content),
            ),
            Phase::Settled => scene.child(content),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incoming_page_uses_winui_offset_and_timing() {
        assert_eq!(phase(Duration::ZERO, true), Phase::Exit(1.0));
        assert_eq!(phase(Duration::from_millis(150), true), Phase::Enter(140.));
        let Phase::Enter(offset) = phase(Duration::from_millis(240), true) else {
            panic!()
        };
        assert!(offset > 0. && offset < 140.);
        assert_eq!(phase(Duration::from_millis(451), true), Phase::Settled);
    }

    #[test]
    fn can_enter_immediately_without_the_previous_page() {
        assert_eq!(phase(Duration::ZERO, false), Phase::Enter(140.));
        assert_eq!(phase(Duration::from_millis(301), false), Phase::Settled);
    }
}
