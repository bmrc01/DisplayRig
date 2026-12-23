use super::{Invoked, MenuFlyoutItem, RowsState, next_row};
use crate::generated::control_resources::{
    MENU_BOTTOM, MENU_INSET, MENU_MIN_H, MENU_MX, MENU_MY, MENU_TOP, MENU_X, menu_paint,
};
use crate::primitives::colors::primary as text_color;
use gpui::{
    AnchoredPositionMode, AnyElement, App, Bounds, ElementId, IntoElement, MouseButton, Pixels,
    Point, Role, SharedString, Window, anchored, canvas, deferred, div, point, prelude::*, px,
};
use std::rc::Rc;

#[cfg(windows)]
mod native;
#[cfg(windows)]
use native::NativeMenuRequest;

// MenuFlyout_themeresources.xaml (68e78f22), lines 46, 254–261,
// 349–352, 388–389 and 729–733. Share metrics across both presenters.
const ICON_COLUMN: f32 = 28.;
const ICON_SIZE: f32 = 16.;
const DIVIDER_HEIGHT: f32 = 1.;
const DIVIDER_PAD: f32 = 1.;
const MENU_LINE: f32 = 20.;

pub(super) fn menu_bounds(
    items: &[MenuFlyoutItem],
    anchor: Point<Pixels>,
    work: Bounds<Pixels>,
) -> Bounds<Pixels> {
    let height = items
        .iter()
        .map(|item| match item {
            MenuFlyoutItem::Separator => DIVIDER_HEIGHT + 2. * DIVIDER_PAD,
            _ => MENU_LINE + MENU_TOP + MENU_BOTTOM + 2. * MENU_MY,
        })
        .sum::<f32>()
        + 2. * (1. + MENU_INSET);
    let size = gpui::size(
        px(208.).min(work.size.width),
        px(height.clamp(MENU_MIN_H, 300.)).min(work.size.height),
    );
    let fit = |at: Pixels, extent: Pixels, start: Pixels, end: Pixels| {
        let candidate = if at + extent > end && at - extent >= start {
            at - extent
        } else {
            at
        };
        candidate.clamp(start, (end - extent).max(start))
    };
    Bounds::new(
        point(
            fit(anchor.x, size.width, work.left(), work.right()),
            fit(anchor.y, size.height, work.top(), work.bottom()),
        ),
        size,
    )
}

#[derive(Clone, Default)]
struct MenuIcons(std::collections::BTreeMap<usize, char>);

fn menu_row(
    item: &MenuFlyoutItem,
    index: usize,
    icons: &MenuIcons,
    light: bool,
    current: Option<usize>,
) -> gpui::Stateful<gpui::Div> {
    let [hover, pressed, _, divider, disabled] = menu_paint(light);
    let row = div().id(("menu-row", index)).flex_shrink_0();
    let MenuFlyoutItem::Command { id, label, enabled } = item else {
        return row.h(px(DIVIDER_HEIGHT)).my(px(DIVIDER_PAD)).bg(divider);
    };
    row.role(Role::MenuItem)
        .aria_label(label.clone())
        .mx(px(MENU_MX))
        .my(px(MENU_MY))
        .px(px(MENU_X))
        .pt(px(MENU_TOP))
        .pb(px(MENU_BOTTOM))
        .flex()
        .items_center()
        .rounded(px(4.))
        .text_size(px(14.))
        .line_height(px(MENU_LINE))
        .text_color(if *enabled {
            text_color(light)
        } else {
            disabled
        })
        .when(*enabled, |row| {
            row.when(current == Some(index), |row| {
                row.bg(hover).aria_active_descendant()
            })
            .hover(move |row| row.bg(hover))
            .active(move |row| row.bg(pressed))
        })
        .when(!icons.0.is_empty(), |row| {
            row.child(div().flex_shrink_0().w(px(ICON_COLUMN)).when_some(
                icons.0.get(id),
                |slot, glyph| {
                    slot.child(
                        div()
                            .w(px(ICON_SIZE))
                            .text_size(px(ICON_SIZE))
                            .font(gpui::Font {
                                fallbacks: Some(gpui::FontFallbacks::from_fonts(vec![
                                    "Segoe MDL2 Assets".into(),
                                ])),
                                ..gpui::font("Segoe Fluent Icons")
                            })
                            .child(glyph.to_string()),
                    )
                },
            ))
        })
        .child(div().min_w_0().truncate().child(label.clone()))
}

#[derive(IntoElement)]
pub struct MenuFlyout {
    id: ElementId,
    label: SharedString,
    items: Vec<MenuFlyoutItem>,
    light: bool,
    invoked: Invoked,
    context_trigger: Option<AnyElement>,
    context_button: Option<(crate::Button, Box<dyn FnOnce(crate::Button) -> AnyElement>)>,
    context_requested: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    native_acrylic: bool,
    icons: MenuIcons,
}

impl MenuFlyout {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        items: impl IntoIterator<Item = MenuFlyoutItem>,
        invoked: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            items: items.into_iter().collect(),
            light: false,
            invoked: Rc::new(invoked),
            context_trigger: None,
            context_button: None,
            context_requested: None,
            native_acrylic: false,
            icons: MenuIcons::default(),
        }
    }

    /// Uses Desktop Acrylic in a separate Windows popup, falling back to the
    /// anchored inline surface when system materials are not available.
    pub fn native_acrylic(mut self, enabled: bool) -> Self {
        self.native_acrylic = enabled;
        self
    }

    /// Reserve a shared glyph column, including on commands with no icon.
    pub fn command_icon(mut self, id: usize, glyph: char) -> Self {
        self.icons.0.insert(id, glyph);
        self
    }

    /// Open at the pointer or the focused element via Shift+F10.
    pub fn context_trigger(mut self, trigger: impl IntoElement) -> Self {
        self.context_trigger = Some(trigger.into_any_element());
        self
    }
    /// Share one menu between a visible action button and the surrounding
    /// context area (right click or Shift+F10).
    pub fn context_with_button<E: IntoElement + 'static>(
        mut self,
        button: crate::Button,
        content: impl FnOnce(crate::Button) -> E + 'static,
    ) -> Self {
        self.context_button = Some((
            button,
            Box::new(move |button| content(button).into_any_element()),
        ));
        self
    }

    pub fn on_context_requested(
        mut self,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.context_requested = Some(Rc::new(handler));
        self
    }
    pub fn light_theme(mut self, light: bool) -> Self {
        self.light = light;
        self
    }
}

impl RenderOnce for MenuFlyout {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| RowsState::new(cx))
            .read(cx)
            .clone();
        let (trigger, popup, open, current, scroll, position) = {
            let st = state.borrow();
            (
                st.trigger.clone(),
                st.popup.clone(),
                st.open,
                st.cursor,
                st.scroll.clone(),
                st.position,
            )
        };
        let colors = menu_paint(self.light);
        let [hover, _, border, _, _] = colors;
        let flyout_border = if self.light {
            gpui::rgba(0x00000018)
        } else {
            gpui::rgba(0xffffff1a)
        };
        let bg = crate::MaterialTokens::for_theme(self.light)
            .desktop_fallback
            .fallback;
        let fg = text_color(self.light);
        let items = Rc::new(self.items);
        let first = items.iter().position(MenuFlyoutItem::enabled);
        let click_state = state.clone();
        let measure_state = state.clone();
        let dismiss_state = state.clone();
        let key_state = state.clone();
        let keys = items.clone();
        let invoke_key = self.invoked.clone();
        let invoke_mouse = self.invoked;
        let key_scroll = scroll.clone();
        let row_state = state.clone();
        #[cfg(windows)]
        let (native_pointer, native_keys, native_button) = {
            let request = self.native_acrylic.then(|| NativeMenuRequest {
                label: self.label.clone(),
                items: items.clone(),
                invoked: invoke_mouse.clone(),
                icons: self.icons.clone(),
                light: self.light,
            });
            (request.clone(), request.clone(), request)
        };

        let pointer_requested = self.context_requested.clone();
        let keyboard_requested = self.context_requested;
        let context_trigger = self
            .context_button
            .map(|(button, content)| {
                let action_state = state.clone();
                #[cfg(windows)]
                let native = native_button.clone();
                content(
                    button
                        .customize(move |root| root.aria_expanded(open))
                        .on_click(move |_, window, cx| {
                            let bounds = action_state.borrow().bounds;
                            let Some(bounds) = bounds else { return };
                            let origin = point(bounds.right() - px(208.), bounds.bottom() + px(8.));
                            #[cfg(windows)]
                            if let Some(menu) = &native {
                                let focus = action_state.borrow().trigger.clone();
                                if menu.open(origin, true, focus, window, cx) {
                                    return;
                                }
                            }
                            action_state
                                .borrow_mut()
                                .show(first, Some(origin), window, cx);
                        }),
                )
            })
            .or(self.context_trigger);
        let context_mode = context_trigger.is_some();
        let start_context = state.clone();
        let key_context = state.clone();
        div()
            .id(self.id)
            .relative()
            .when(!context_mode, |e| e.w(px(148.)))
            .child(
                div()
                    .id("trigger")
                    .track_focus(&trigger)
                    .tab_stop(true)
                    .relative()
                    .aria_label(self.label.clone())
                    .aria_expanded(open)
                    .when_some(context_trigger, |e, content| {
                        e.role(Role::Group)
                            .aria_keyshortcuts("Shift+F10")
                            .focus_visible(move |el| el.rounded(px(4.)).border_color(fg).border_1())
                            .on_mouse_up(MouseButton::Right, move |event, window, cx| {
                                if let Some(f) = &pointer_requested {
                                    f(window, cx);
                                }
                                #[cfg(windows)]
                                if let Some(menu) = &native_pointer {
                                    let focus = start_context.borrow().trigger.clone();
                                    if menu.open(event.position, false, focus, window, cx) {
                                        cx.stop_propagation();
                                        return;
                                    }
                                }
                                start_context.borrow_mut().show(
                                    None,
                                    Some(event.position),
                                    window,
                                    cx,
                                );
                                cx.stop_propagation();
                            })
                            .on_key_down(move |event, window, cx| {
                                if !(event.keystroke.key == "menu"
                                    || (event.keystroke.key == "f10"
                                        && event.keystroke.modifiers.shift))
                                {
                                    return;
                                }
                                if event.is_held {
                                    return;
                                }
                                if let Some(f) = &keyboard_requested {
                                    f(window, cx);
                                }
                                let st = key_context.borrow();
                                let position =
                                    st.bounds.map(|b| b.origin + point(px(0.), b.size.height));
                                #[cfg(windows)]
                                if let (Some(menu), Some(origin)) = (&native_keys, position) {
                                    let focus = st.trigger.clone();
                                    if menu.open(origin, true, focus, window, cx) {
                                        cx.stop_propagation();
                                        return;
                                    }
                                }
                                drop(st);
                                key_context.borrow_mut().show(first, position, window, cx);
                                cx.stop_propagation();
                            })
                            .child(content)
                    })
                    .when(!context_mode, |e| {
                        e.role(Role::Button)
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .h(px(32.))
                            .px(px(MENU_X))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(border)
                            .bg(bg)
                            .text_color(fg)
                            .hover(move |e| e.bg(hover))
                            .cursor_pointer()
                            .focus_visible(move |e| e.border_color(fg))
                            .on_click(move |_, window, cx| {
                                #[cfg(windows)]
                                if let Some(menu) = &native_button {
                                    let geometry = {
                                        let st = click_state.borrow();
                                        st.bounds.map(|b| {
                                            (
                                                b.origin + point(px(0.), b.size.height + px(4.)),
                                                st.trigger.clone(),
                                            )
                                        })
                                    };
                                    if let Some((origin, focus)) = geometry
                                        && menu.open(origin, true, focus, window, cx)
                                    {
                                        return;
                                    }
                                }
                                let mut st = click_state.borrow_mut();
                                if st.open {
                                    st.close(window, cx, true);
                                } else {
                                    st.show(first, None, window, cx);
                                }
                            })
                            .child(self.label.clone())
                            .child("\u{2304}")
                    })
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                measure_state.borrow_mut().bounds = Some(bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    ),
            )
            .when(open, |root| {
                let viewport = window.viewport_size();
                let margin = px(8.).min(viewport.width / 2.).min(viewport.height / 2.);
                let work = Bounds::new(
                    point(margin, margin),
                    gpui::size(viewport.width - margin * 2., viewport.height - margin * 2.),
                );
                let placement = menu_bounds(&items, position.unwrap_or(work.origin), work);
                let menu = div()
                    .id("menu")
                    .role(Role::Menu)
                    .aria_label(self.label)
                    .track_focus(&popup)
                    .w(placement.size.width)
                    .h(placement.size.height)
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .flex()
                    .flex_col()
                    .py(px(MENU_INSET))
                    .border_1()
                    .border_color(flyout_border)
                    .rounded(px(8.))
                    .bg(bg)
                    .shadow_lg()
                    .occlude()
                    .on_mouse_down_out(move |event, window, cx| {
                        let mut st = dismiss_state.borrow_mut();
                        if context_mode
                            || !st
                                .bounds
                                .is_some_and(|bounds| bounds.contains(&event.position))
                        {
                            st.close(window, cx, false);
                        }
                    })
                    .on_key_down(move |event, window, cx| {
                        let key = event.keystroke.key.as_str();
                        let mut st = key_state.borrow_mut();
                        match key {
                            "escape" => st.close(window, cx, true),
                            "tab" => {
                                let direction = if event.keystroke.modifiers.shift {
                                    false
                                } else {
                                    true
                                };
                                st.close(window, cx, true);
                                drop(st);
                                if direction {
                                    window.focus_next(cx);
                                } else {
                                    window.focus_prev(cx);
                                }
                                cx.stop_propagation();
                                return;
                            }
                            "enter" | "space" => {
                                let action = st.cursor.and_then(|i| keys.get(i)?.command());
                                if let Some(action) = action {
                                    st.close(window, cx, true);
                                    drop(st);
                                    invoke_key(action, window, cx);
                                }
                            }
                            _ => {
                                let Some(next) = next_row(&keys, st.cursor, key, true) else {
                                    return;
                                };
                                st.cursor = Some(next);
                                key_scroll.scroll_to_item(next);
                                window.refresh();
                            }
                        }
                        cx.stop_propagation();
                    })
                    .children(items.iter().enumerate().map(|(index, item)| {
                        let state = row_state.clone();
                        let invoke = invoke_mouse.clone();
                        let hover = state.clone();
                        let item_cursor = item.enabled().then_some(index);
                        menu_row(item, index, &self.icons, self.light, current)
                            .on_mouse_move(move |_, window, _| {
                                let mut st = hover.borrow_mut();
                                let next = item_cursor;
                                if st.cursor != next {
                                    st.cursor = next;
                                    window.refresh();
                                }
                            })
                            .when_some(item.command(), |row, id| {
                                row.on_click(move |_, window, cx| {
                                    if !state.borrow().open {
                                        return;
                                    }
                                    state.borrow_mut().close(window, cx, true);
                                    invoke(id, window, cx);
                                })
                            })
                    }));
                root.child(
                    deferred(
                        (if position.is_some() {
                            anchored()
                                .position_mode(AnchoredPositionMode::Window)
                                .anchor(gpui::Anchor::TopLeft)
                                .position(placement.origin)
                        } else {
                            anchored().offset(point(px(0.), px(4.)))
                        })
                        .snap_to_window_with_margin(px(8.))
                        .child(menu),
                    )
                    .with_priority(2),
                )
            })
    }
}
