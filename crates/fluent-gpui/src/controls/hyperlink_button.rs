use crate::primitives::brush_transition::BrushTransition;
use crate::primitives::colors::{accent_opacity, system_fallback_accent};
use crate::primitives::control_chrome::{ControlBorder, FocusVisual, control_chrome_sized};
use crate::primitives::control_tokens::ControlTokens;
use crate::primitives::interaction::InteractionVisualState;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, MouseButton, Rgba, Role, SharedString,
    Window, div, prelude::*, px, rgba,
};
use std::{cell::RefCell, time::Duration, time::Instant};

const DURATION_MS: u64 = 83;
const CORNER_RADIUS: f32 = 4.0;
const FOCUS_MARGIN: f32 = -3.0;

#[derive(Clone, Copy)]
struct HyperlinkPaint {
    background: Rgba,
    foreground: Rgba,
}

fn resolve_paint(
    visual: InteractionVisualState,
    light: bool,
    accent: Rgba,
) -> HyperlinkPaint {
    let tokens = ControlTokens::for_theme(light);
    match visual {
        InteractionVisualState::Normal => HyperlinkPaint {
            background: rgba(0x00000000),
            foreground: accent,
        },
        InteractionVisualState::PointerOver => HyperlinkPaint {
            background: tokens.subtle_hover,
            foreground: accent_opacity(accent, 0.9),
        },
        InteractionVisualState::Pressed => HyperlinkPaint {
            background: tokens.subtle_pressed,
            foreground: accent_opacity(accent, 0.72),
        },
        InteractionVisualState::Disabled => HyperlinkPaint {
            background: rgba(0x00000000),
            foreground: tokens.text_disabled,
        },
    }
}

impl ControlTokens {
    pub(crate) fn for_theme(light: bool) -> Self {
        if light {
            Self::light()
        } else {
            Self::dark()
        }
    }
}

struct Interaction {
    focus: FocusHandle,
    pointer_hovered: bool,
    pointer_pressed: bool,
    key_pressed: bool,
    brush: BrushTransition,
}

type Customize = Box<dyn FnOnce(gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div>>;
type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A WinUI 3 `HyperlinkButton`: accent-colored link text with subtle hover/pressed
/// pill background, keyboard activation, and Fluent focus visual.
#[derive(IntoElement)]
pub struct HyperlinkButton {
    id: ElementId,
    label: SharedString,
    icon: Option<AnyElement>,
    light: bool,
    accent: Option<Rgba>,
    enabled: bool,
    compact: bool,
    role: Role,
    focus: Option<FocusHandle>,
    customize: Option<Customize>,
    on_click: Option<ClickHandler>,
}

impl HyperlinkButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            light: false,
            accent: None,
            enabled: true,
            compact: false,
            role: Role::Link,
            focus: None,
            customize: None,
            on_click: None,
        }
    }

    pub fn light_theme(mut self, light: bool) -> Self {
        self.light = light;
        self
    }

    pub fn with_accent(mut self, accent: Rgba) -> Self {
        self.accent = Some(accent);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Use tighter padding suitable for inline links and secondary card disclosures.
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    pub fn role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }

    pub fn icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(icon.into_any_element());
        self
    }

    pub fn focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn customize(
        mut self,
        f: impl FnOnce(gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> + 'static,
    ) -> Self {
        let previous = self.customize.take();
        self.customize = Some(Box::new(move |root| {
            f(match previous {
                Some(previous) => previous(root),
                None => root,
            })
        }));
        self
    }

    pub fn on_click(
        mut self,
        callback: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(callback));
        self
    }
}

impl RenderOnce for HyperlinkButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            label,
            icon,
            light,
            accent,
            enabled,
            compact,
            role,
            focus: external_focus,
            customize,
            on_click,
        } = self;
        let accent = accent.unwrap_or_else(|| system_fallback_accent(light));
        let tokens = ControlTokens::for_theme(light);
        let initial_visual = if enabled {
            InteractionVisualState::Normal
        } else {
            InteractionVisualState::Disabled
        };
        let now = Instant::now();
        let state = window.use_keyed_state(id.clone(), cx, |_, cx| {
            RefCell::new(Interaction {
                focus: cx.focus_handle().tab_stop(true),
                pointer_hovered: false,
                pointer_pressed: false,
                key_pressed: false,
                brush: BrushTransition::new(
                    resolve_paint(initial_visual, light, accent).background,
                    now,
                )
                .with_duration(Duration::from_millis(DURATION_MS)),
            })
        });
        let (focus, background, animating, paint) = {
            let mut state = state.read(cx).borrow_mut();
            if !external_focus
                .as_ref()
                .unwrap_or(&state.focus)
                .is_focused(window)
            {
                state.key_pressed = false;
            }
            if !enabled || !window.is_window_active() {
                state.pointer_hovered = false;
                state.pointer_pressed = false;
                state.key_pressed = false;
            }
            let pressed = state.key_pressed || (state.pointer_pressed && state.pointer_hovered);
            let visual = if !enabled {
                InteractionVisualState::Disabled
            } else if pressed {
                InteractionVisualState::Pressed
            } else if state.pointer_hovered {
                InteractionVisualState::PointerOver
            } else {
                InteractionVisualState::Normal
            };
            let paint = resolve_paint(visual, light, accent);
            let (background, animating) =
                state.brush.paint(paint.background, now, cx.reduce_motion());
            (
                external_focus.unwrap_or_else(|| state.focus.clone()),
                background,
                animating,
                paint,
            )
        };
        if animating {
            window.request_animation_frame();
        }
        let focus_inner = if light {
            rgba(0xffffffb3)
        } else {
            rgba(0x000000b3)
        };
        let focus_visual = (enabled
            && focus.is_focused(window)
            && window.last_input_was_keyboard())
        .then_some(FocusVisual {
            primary: tokens.focus_outer,
            secondary: Some(focus_inner),
            radius: None,
            margin: FOCUS_MARGIN,
        });
        let [px_h, pt_v, pb_v] = if compact {
            [6.0, 2.0, 3.0]
        } else {
            [12.0, 5.0, 6.0]
        };
        let hover = state.clone();
        let down = state.clone();
        let up = state.clone();
        let up_out = state.clone();
        let key_down = state.clone();
        let key_up = state;
        let action = if enabled { on_click } else { None };
        let view = div()
            .id(id)
            .role(role)
            .aria_label(label.clone())
            .flex_shrink_0()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .text_size(px(if compact { 13. } else { 14. }))
            .line_height(px(if compact { 18. } else { 19. }))
            .px(px(px_h))
            .pt(px(pt_v))
            .pb(px(pb_v))
            .rounded(px(CORNER_RADIUS))
            .border_1()
            .border_color(rgba(0))
            .child(control_chrome_sized(
                background,
                ControlBorder::Solid(rgba(0)),
                CORNER_RADIUS,
                focus_visual,
                true,
            ))
            .text_color(paint.foreground)
            .when_some(icon, |el, icon| el.child(icon))
            .when(!label.is_empty(), |el| el.child(label));
        let view = match customize {
            Some(f) => f(view),
            None => view,
        };
        view.when(enabled, |el| {
            el.cursor_pointer()
                .track_focus(&focus)
                .tab_stop(true)
                .on_hover(move |value, window, cx| {
                    hover.read(cx).borrow_mut().pointer_hovered = *value;
                    window.refresh();
                })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    let mut state = down.read(cx).borrow_mut();
                    state.pointer_hovered = true;
                    state.pointer_pressed = true;
                    window.refresh();
                })
                .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                    up.read(cx).borrow_mut().pointer_pressed = false;
                    window.refresh();
                })
                .on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
                    up_out.read(cx).borrow_mut().pointer_pressed = false;
                    window.refresh();
                })
                .on_key_down(move |event, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        key_down.read(cx).borrow_mut().key_pressed = true;
                        window.refresh();
                    }
                })
                .on_key_up(move |event, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        key_up.read(cx).borrow_mut().key_pressed = false;
                        window.refresh();
                    }
                })
        })
        .when_some(action, |el, action| el.on_click(action))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::rgb;

    #[test]
    fn hyperlink_paint_resolves_states_in_both_themes() {
        let accent = rgb(0x60cdff);
        for light in [false, true] {
            let normal = resolve_paint(InteractionVisualState::Normal, light, accent);
            let hover = resolve_paint(InteractionVisualState::PointerOver, light, accent);
            let pressed = resolve_paint(InteractionVisualState::Pressed, light, accent);
            let disabled = resolve_paint(InteractionVisualState::Disabled, light, accent);
            assert_eq!(normal.background, rgba(0x00000000));
            assert_eq!(normal.foreground, accent);
            assert_ne!(hover.background, normal.background);
            assert_ne!(pressed.background, hover.background);
            assert_eq!(disabled.background, rgba(0x00000000));
            assert!(pressed.foreground.a < hover.foreground.a);
        }
    }
}
