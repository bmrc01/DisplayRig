use gpui::{
    AnyElement, App, ElementId, FocusHandle, IntoElement, KeyDownEvent, PathBuilder, Rgba, Role,
    SharedString, Window, canvas, div, point, prelude::*, px, rgba,
};
use std::{rc::Rc, time::Instant};

#[derive(Clone, Copy)]
pub(crate) struct ItemBrushes {
    foreground: Rgba,
    pressed_text: Rgba,
    secondary: Rgba,
    tertiary: Rgba,
}

impl ItemBrushes {
    pub(crate) fn fluent(light: bool) -> Self {
        if light {
            Self {
                foreground: rgba(0x000000e4),
                pressed_text: rgba(0x0000009e),
                secondary: rgba(0x00000009),
                tertiary: rgba(0x00000006),
            }
        } else {
            Self {
                foreground: rgba(0xffffffff),
                pressed_text: rgba(0xffffffc5),
                secondary: rgba(0xffffff0f),
                tertiary: rgba(0xffffff0a),
            }
        }
    }

    pub(crate) fn custom(text: Rgba, hover: Rgba, selected: Rgba) -> Self {
        Self {
            foreground: text,
            pressed_text: text,
            secondary: selected,
            tertiary: hover,
        }
    }

    fn states(self, selected: bool) -> (Rgba, Rgba, Rgba) {
        if selected {
            (self.secondary, self.tertiary, self.secondary)
        } else {
            (rgba(0), self.secondary, self.tertiary)
        }
    }
}

use crate::generated::navigation_tokens::{ICON_SLOT_WIDTH, LEFT_ITEM_HEIGHT};
use crate::primitives::control_chrome::{ControlBorder, FocusVisual, control_chrome};

pub(crate) type Navigate = Box<dyn Fn(&KeyDownEvent, &mut Window, &mut App)>;
type Invoked = Box<dyn Fn(&mut Window, &mut App)>;

/// Presentation of a lateral navigation item. Selection motion is painted by the host.
#[derive(IntoElement)]
pub(crate) struct NavigationViewItemPresenter {
    pub id: ElementId,
    pub label: SharedString,
    pub icon: Option<AnyElement>,
    pub selected: bool,
    pub labels_visible: bool,
    pub brushes: ItemBrushes,
    pub invoked: Option<Invoked>,
    pub focus: FocusHandle,
    pub navigate: Option<Navigate>,
    pub depth: usize,
    pub disclosure: Option<bool>,
    pub toggle: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

impl RenderOnce for NavigationViewItemPresenter {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (normal, hover, pressed) = self.brushes.states(self.selected);
        let foreground = self.brushes.foreground;
        let pressed_text = self.brushes.pressed_text;
        let focus = self.focus;
        let disclosure = self.disclosure.map(|expanded| {
            let id = (self.id.clone(), "chevron");
            let state = window.use_keyed_state(id, cx, |_, _| {
                std::cell::RefCell::new((
                    expanded,
                    None::<Instant>,
                    f32::from(expanded),
                    f32::from(expanded),
                ))
            });
            let mut state = state.read(cx).borrow_mut();
            if state.0 != expanded {
                *state = (expanded, Some(Instant::now()), state.3, state.3);
            }
            if cx.reduce_motion() {
                state.1 = None;
                state.3 = f32::from(expanded);
            } else if let Some(start) = state.1 {
                // NormalOffToNormalOn and NormalOnToNormalOff marker intervals.
                let length = if expanded { 0.48333 } else { 0.48417 };
                let t = (start.elapsed().as_secs_f32() / length).min(1.);
                let progress = ((start.elapsed().as_secs_f32() - 0.25) / (1. / 6.)).clamp(0., 1.);
                let eased = crate::primitives::motion::bezier(progress, (0.167, 0.167), (0., 1.));
                state.3 = state.2 + (f32::from(expanded) - state.2) * eased;
                if t < 1. {
                    window.request_animation_frame();
                } else {
                    state.1 = None;
                }
            }
            (expanded, state.3)
        });
        let focus_visual = (self.invoked.is_some()
            && focus.is_focused(window)
            && window.last_input_was_keyboard())
        .then(|| {
            let light = foreground.r < 0.5;
            FocusVisual {
                primary: if light {
                    rgba(0x000000e4)
                } else {
                    rgba(0xffffffff)
                },
                secondary: Some(if light {
                    rgba(0xffffffb3)
                } else {
                    rgba(0x000000b3)
                }),
                margin: 0.,
                radius: Some(4.),
            }
        });
        div()
            .id(self.id)
            .relative()
            .role(Role::Button)
            .aria_label(self.label.clone())
            .h(px(LEFT_ITEM_HEIGHT))
            .flex_shrink_0()
            .mx(px(4.))
            .my(px(2.))
            .rounded(px(4.))
            .flex()
            .items_center()
            .overflow_hidden()
            .bg(normal)
            .text_color(foreground)
            .when_some(self.navigate, |el, navigate| el.on_key_down(navigate))
            .when_some(focus_visual, |el, focus| {
                el.child(control_chrome(
                    rgba(0),
                    ControlBorder::Solid(rgba(0)),
                    4.,
                    Some(focus),
                ))
            })
            .when_some(self.invoked, |el, invoke| {
                el.track_focus(&focus)
                    .tab_stop(true)
                    .hover(move |el| el.bg(hover))
                    .active(move |el| el.bg(pressed).text_color(pressed_text))
                    .on_click(move |_, window, cx| invoke(window, cx))
            })
            .child(
                div()
                    .ml(px(self.depth as f32 * 31.))
                    .w(px(ICON_SLOT_WIDTH))
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(self.icon, |el, icon| el.child(icon)),
            )
            .when(self.labels_visible, |el| {
                el.child(
                    div()
                        .ml(px(4.))
                        .mr(px(if disclosure.is_some() { 4. } else { 22. }))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.))
                        .child(self.label),
                )
            })
            .when_some(disclosure, |el, (expanded, progress)| {
                let button = div()
                    .id("disclosure")
                    .role(Role::Button)
                    .aria_label(if expanded {
                        rust_i18n::t!("collapse_group").into_owned()
                    } else {
                        rust_i18n::t!("expand_group").into_owned()
                    })
                    .relative()
                    .w(px(40.))
                    .flex_shrink_0()
                    .h_full()
                    .when_some(self.toggle, |el, toggle| {
                        el.on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            toggle(window, cx);
                        })
                    })
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, _| {
                                let x = bounds.origin.x + bounds.size.width / 2.;
                                let y = bounds.origin.y + bounds.size.height / 2.;
                                let (sin, cos) = (std::f32::consts::PI * progress).sin_cos();
                                let vertex = |a: f32, b: f32| {
                                    point(x + px(a * cos - b * sin), y + px(a * sin + b * cos))
                                };
                                let mut glyph = PathBuilder::stroke(px(1.25));
                                glyph.move_to(vertex(-4.5, -2.25));
                                glyph.line_to(vertex(0., 2.25));
                                glyph.line_to(vertex(4.5, -2.25));
                                if let Ok(path) = glyph.build() {
                                    window.paint_path(path, foreground);
                                }
                            },
                        )
                        .size_full(),
                    );
                el.child(button)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_and_unselected_use_different_hover_and_press_brushes() {
        let dark = ItemBrushes::fluent(false);
        assert_eq!(
            dark.states(false),
            (rgba(0), rgba(0xffffff0f), rgba(0xffffff0a))
        );
        assert_eq!(
            dark.states(true),
            (rgba(0xffffff0f), rgba(0xffffff0a), rgba(0xffffff0f))
        );
        let light = ItemBrushes::fluent(true);
        assert_eq!(
            light.states(true),
            (rgba(0x00000009), rgba(0x00000006), rgba(0x00000009))
        );
    }
}
