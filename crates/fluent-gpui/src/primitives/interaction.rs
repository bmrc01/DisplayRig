use super::motion::Motion;
use gpui::{Bounds, FocusHandle, Pixels};
use std::time::Instant;

#[derive(Clone, Copy)]
pub(crate) enum InteractionVisualState {
    Normal,
    PointerOver,
    Pressed,
    Disabled,
}

pub(crate) struct Pointer {
    pub(crate) focus: FocusHandle,
    pub(crate) hovered: bool,
    pub(crate) pressed: bool,
    pub(crate) position: Motion,
    pub(crate) width: Motion,
    pub(crate) height: Motion,
    pub(crate) bounds: Option<Bounds<Pixels>>,
    pub(crate) dragging: bool,
    pub(crate) switch_start: Option<Pixels>,
    pub(crate) switch_drag: Option<f32>,
    pub(crate) suppress_switch_click: bool,
}

impl Pointer {
    pub(crate) fn new(focus: FocusHandle, initial: f32, width: f32) -> Self {
        let now = Instant::now();
        Self {
            focus,
            hovered: false,
            pressed: false,
            position: Motion::new(initial, now),
            width: Motion::new(width, now),
            height: Motion::new(width, now),
            bounds: None,
            dragging: false,
            switch_start: None,
            switch_drag: None,
            suppress_switch_click: false,
        }
    }
    pub(crate) fn visual(&self, enabled: bool) -> InteractionVisualState {
        if !enabled {
            InteractionVisualState::Disabled
        } else if self.pressed || self.dragging {
            InteractionVisualState::Pressed
        } else if self.hovered {
            InteractionVisualState::PointerOver
        } else {
            InteractionVisualState::Normal
        }
    }
}
