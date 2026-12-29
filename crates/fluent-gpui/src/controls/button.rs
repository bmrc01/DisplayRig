use crate::generated::button::{metrics, paint};
use crate::primitives::control_chrome::{ControlBorder, FocusVisual, control_chrome_sized};
use crate::primitives::interaction::InteractionVisualState;
use crate::primitives::{brush_transition::BrushTransition, control_tokens::ControlTokens};
use gpui::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, MouseButton, Rgba, Role, SharedString,
    Window, div, prelude::*, px, rgb, rgba,
};
use std::{cell::RefCell, time::Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    #[default]
    Standard,
    Accent,
    Subtle,
}

#[derive(Clone, Copy)]
pub struct ButtonColors {
    pub background: Rgba,
    pub hover: Rgba,
    pub pressed: Rgba,
    pub disabled_background: Rgba,
    pub foreground: Rgba,
    pub pressed_foreground: Rgba,
    pub disabled_foreground: Rgba,
    pub border: Rgba,
    pub focus: Rgba,
    pub focus_inner: Rgba,
    pub elevation_edge: Rgba,
    pub elevation_bottom: bool,
}

#[derive(Clone, Copy)]
pub struct ButtonTheme {
    pub standard: ButtonColors,
    pub accent: ButtonColors,
    pub subtle: ButtonColors,
}

impl ButtonTheme {
    fn from_tokens(control: ControlTokens, dark: bool) -> Self {
        let standard = ButtonColors {
            background: control.fill,
            hover: control.fill_hover,
            pressed: control.fill_pressed,
            disabled_background: control.fill_disabled,
            foreground: control.text,
            pressed_foreground: control.text_secondary,
            disabled_foreground: control.text_disabled,
            border: control.stroke,
            focus: control.focus_outer,
            focus_inner: if dark {
                rgba(0x000000b3)
            } else {
                rgba(0xffffffb3)
            },
            elevation_edge: control.stroke_secondary,
            elevation_bottom: !dark,
        };
        let accent = if dark {
            ButtonColors {
                disabled_background: rgba(0xffffff28),
                foreground: rgb(0x000000),
                pressed_foreground: rgba(0x00000080),
                disabled_foreground: rgba(0xffffff87),
                border: rgba(0xffffff14),
                elevation_edge: rgba(0x00000023),
                elevation_bottom: true,
                ..standard
            }
        } else {
            ButtonColors {
                disabled_background: rgba(0x00000037),
                foreground: rgb(0xffffff),
                pressed_foreground: rgba(0xffffffb3),
                disabled_foreground: rgb(0xffffff),
                border: rgba(0xffffff14),
                elevation_edge: rgba(0x00000066),
                elevation_bottom: true,
                ..standard
            }
        };
        Self {
            standard,
            accent,
            subtle: ButtonColors {
                background: rgba(0x00000000),
                disabled_background: rgba(0x00000000),
                hover: control.subtle_hover,
                pressed: control.subtle_pressed,
                border: rgba(0x00000000),
                ..standard
            },
        }
        .with_accent(if dark { rgb(0x60cdff) } else { rgb(0x005fb8) })
    }

    pub fn dark() -> Self {
        Self::from_tokens(ControlTokens::dark(), true)
    }
    pub fn light() -> Self {
        Self::from_tokens(ControlTokens::light(), false)
    }

    pub fn with_accent(mut self, accent: Rgba) -> Self {
        self.accent.background = accent;
        self.accent.hover = Rgba {
            a: accent.a * 0.9,
            ..accent
        };
        self.accent.pressed = Rgba {
            a: accent.a * 0.8,
            ..accent
        };
        self
    }

    fn colors(self, variant: ButtonVariant) -> ButtonColors {
        match variant {
            ButtonVariant::Standard => self.standard,
            ButtonVariant::Accent => self.accent,
            ButtonVariant::Subtle => self.subtle,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct StatePaint {
    pub background: Rgba,
    pub foreground: Rgba,
    pub border: ControlBorder,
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

enum ButtonIcon {
    Fixed(AnyElement),
    Stateful(Box<dyn FnOnce(InteractionVisualState, Rgba) -> AnyElement>),
}

/// A WinUI-inspired push button. Use an element ID stable across renders.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    icon: Option<ButtonIcon>,
    trailing_icon: Option<ButtonIcon>,
    variant: ButtonVariant,
    enabled: bool,
    theme: ButtonTheme,
    on_click: Option<ClickHandler>,
    focus: Option<gpui::FocusHandle>,
    customize: Option<Customize>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            trailing_icon: None,
            variant: ButtonVariant::Standard,
            enabled: true,
            theme: ButtonTheme::dark(),
            on_click: None,
            focus: None,
            customize: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }

    pub fn icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(ButtonIcon::Fixed(icon.into_any_element()));
        self
    }

    pub(crate) fn state_icon(
        mut self,
        icon: impl FnOnce(InteractionVisualState, Rgba) -> AnyElement + 'static,
    ) -> Self {
        self.icon = Some(ButtonIcon::Stateful(Box::new(icon)));
        self
    }

    pub(crate) fn trailing_state_icon(
        mut self,
        icon: impl FnOnce(InteractionVisualState, Rgba) -> AnyElement + 'static,
    ) -> Self {
        self.trailing_icon = Some(ButtonIcon::Stateful(Box::new(icon)));
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn theme(mut self, theme: ButtonTheme) -> Self {
        self.theme = theme;
        self
    }

    /// Use a caller-owned focus handle for programmatic focus.
    pub fn focus(mut self, focus: &gpui::FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    /// Configure the button root for custom layout, accessible labels or extra content.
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

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            label,
            icon,
            trailing_icon,
            variant,
            enabled,
            theme,
            on_click,
            focus: external_focus,
            customize,
        } = self;
        let metrics = metrics(variant);
        let colors = theme.colors(variant);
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
                brush: BrushTransition::new(paint(variant, colors, initial_visual).background, now)
                    .with_duration(std::time::Duration::from_millis(metrics.duration_ms)),
            })
        });
        let (focus, background, animating, visual, paint) = {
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
            let paint = paint(variant, colors, visual);
            let (background, animating) =
                state.brush.paint(paint.background, now, cx.reduce_motion());
            (
                external_focus.unwrap_or_else(|| state.focus.clone()),
                background,
                animating,
                visual,
                paint,
            )
        };
        let icon = icon.map(|icon| match icon {
            ButtonIcon::Fixed(element) => element,
            ButtonIcon::Stateful(render) => render(visual, paint.foreground),
        });
        let trailing_icon = trailing_icon.map(|icon| match icon {
            ButtonIcon::Fixed(element) => element,
            ButtonIcon::Stateful(render) => render(visual, paint.foreground),
        });
        if animating {
            window.request_animation_frame();
        }
        let focus_visual = (enabled
            && focus.is_focused(window)
            && window.last_input_was_keyboard())
        .then_some(FocusVisual {
            primary: colors.focus,
            secondary: Some(colors.focus_inner),
            radius: None,
            margin: metrics.focus_margin,
        });
        let hover = state.clone();
        let down = state.clone();
        let up = state.clone();
        let up_out = state.clone();
        let key_down = state.clone();
        let key_up = state;
        let action = if enabled { on_click } else { None };
        let [left, top, right, bottom] = metrics.padding;
        let view = div()
            .id(id)
            .role(Role::Button)
            .aria_label(label.clone())
            .flex_shrink_0()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .text_size(px(14.))
            .line_height(px(19.))
            .pl(px(left))
            .pt(px(top))
            .pr(px(right))
            .pb(px(bottom))
            .rounded(px(4.))
            .border_1()
            .border_color(rgba(0))
            .child(control_chrome_sized(
                background,
                paint.border,
                4.,
                focus_visual,
                metrics.inner,
            ))
            .text_color(paint.foreground)
            .when_some(icon, |el, icon| el.child(icon))
            .when(!label.is_empty(), |el| el.child(label))
            .when_some(trailing_icon, |el, icon| el.child(icon));
        let view = match customize {
            Some(f) => f(view),
            None => view,
        };
        view.when(enabled, |el| {
            el.track_focus(&focus)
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

    #[test]
    fn template_sizing_and_defaults() {
        for variant in [
            ButtonVariant::Standard,
            ButtonVariant::Accent,
            ButtonVariant::Subtle,
        ] {
            let m = metrics(variant);
            assert_eq!(m.inner, variant != ButtonVariant::Accent);
            assert_eq!(m.padding, [11., 5., 11., 6.]);
            assert_eq!(m.focus_margin, -3.);
            assert_eq!(m.duration_ms, 83);
        }
        assert_eq!(
            Button::new("default", "Action").variant,
            ButtonVariant::Standard
        );
    }

    #[test]
    fn variants_resolve_all_states_in_both_themes() {
        use InteractionVisualState::*;
        for theme in [ButtonTheme::dark(), ButtonTheme::light()] {
            let theme = theme.with_accent(rgb(0x123456));
            for variant in [
                ButtonVariant::Standard,
                ButtonVariant::Accent,
                ButtonVariant::Subtle,
            ] {
                let c = theme.colors(variant);
                for (state, bg, fg) in [
                    (Normal, c.background, c.foreground),
                    (PointerOver, c.hover, c.foreground),
                    (Pressed, c.pressed, c.pressed_foreground),
                    (Disabled, c.disabled_background, c.disabled_foreground),
                ] {
                    let p = paint(variant, c, state);
                    assert_eq!(p.background, bg);
                    assert_eq!(p.foreground, fg);
                    match (variant, state) {
                        (ButtonVariant::Subtle, _) => {
                            assert!(matches!(p.border,ControlBorder::Solid(b) if b==bg))
                        }
                        (_, Normal | PointerOver) => assert!(
                            matches!(p.border,ControlBorder::Elevation{from_bottom,..} if from_bottom==c.elevation_bottom)
                        ),
                        (ButtonVariant::Accent, _) => {
                            assert!(matches!(p.border,ControlBorder::Solid(b) if b==rgba(0)))
                        }
                        (ButtonVariant::Standard, _) => {
                            assert!(matches!(p.border,ControlBorder::Solid(b) if b==c.border))
                        }
                    }
                }
            }
        }
    }
}
