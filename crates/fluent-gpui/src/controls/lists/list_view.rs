use super::{Invoked, MenuFlyoutItem, RowsState, next_row};
use crate::generated::control_resources::{LIST_H, LIST_INDICATOR_RADIUS, list_paint, menu_paint};
use crate::primitives::colors::primary as text_color;
use gpui::{
    App, ElementId, IntoElement, Rgba, Role, SharedString, Window, div, prelude::*, px, rgba,
};
use std::{collections::BTreeMap, rc::Rc};

/// A scrollable single-selection list. Arrows move focus; click, Enter or Space selects.
#[derive(IntoElement)]
pub struct ListView {
    id: ElementId,
    label: SharedString,
    items: Vec<MenuFlyoutItem>,
    selected: Option<usize>,
    leading: BTreeMap<usize, gpui::AnyElement>,
    trailing: BTreeMap<usize, gpui::AnyElement>,
    trailing_labels: BTreeMap<usize, SharedString>,
    light: bool,
    accent: Rgba,
    invoked: Invoked,
    handles_keys: bool,
    max_height: gpui::Pixels,
}

impl ListView {
    pub const ROW_HEIGHT: f32 = LIST_H;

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
            selected: None,
            leading: BTreeMap::new(),
            trailing: BTreeMap::new(),
            trailing_labels: BTreeMap::new(),
            light: false,
            accent: rgba(0x60cdffff),
            invoked: Rc::new(invoked),
            handles_keys: true,
            max_height: px(168.),
        }
    }

    pub fn selected(mut self, selected: Option<usize>) -> Self {
        self.selected = selected;
        self
    }

    /// Add a leading visual to a command row.
    pub fn leading(mut self, id: usize, element: impl IntoElement) -> Self {
        self.leading.insert(id, element.into_any_element());
        self
    }

    /// Add a custom trailing visual to a command row (falls back to `trailing_label` if unset).
    pub fn trailing(mut self, id: usize, element: impl IntoElement) -> Self {
        self.trailing.insert(id, element.into_any_element());
        self
    }

    /// Adds secondary, trailing text to the row with this command ID.
    pub fn trailing_label(mut self, id: usize, label: impl Into<SharedString>) -> Self {
        self.trailing_labels.insert(id, label.into());
        self
    }

    /// Let the host handle selection keys while this control supplies row paint and clicks.
    pub fn handle_keys(mut self, enabled: bool) -> Self {
        self.handles_keys = enabled;
        self
    }

    pub fn max_height(mut self, height: gpui::Pixels) -> Self {
        self.max_height = height;
        self
    }

    pub fn theme(mut self, light: bool, accent: Rgba) -> Self {
        self.light = light;
        self.accent = accent;
        self
    }
}

impl RenderOnce for ListView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| RowsState::new(cx))
            .read(cx)
            .clone();
        let (focus, scroll, current) = {
            let st = state.borrow();
            (
                st.trigger.clone(),
                st.scroll.clone(),
                st.cursor
                    .filter(|i| self.items.get(*i).is_some_and(MenuFlyoutItem::enabled)),
            )
        };
        let selected = self.selected;
        let accent = self.accent;
        let [hover, pressed, _, divider, disabled, _] = menu_paint(self.light);
        let [selected_bg, selected_hover, selected_disabled] = list_paint(self.light);
        let fg = text_color(self.light);
        let secondary = rgba(if self.light { 0x0000009e } else { 0xffffffc5 });
        let trailing_labels = self.trailing_labels;
        let mut leading = self.leading;
        let mut trailing_elements = self.trailing;
        let key_scroll = scroll.clone();
        let invoke_key = self.invoked.clone();
        let items = Rc::new(self.items);
        let keys = items.clone();
        let key_state = state.clone();
        let initial = current
            .filter(|_| self.handles_keys)
            .or_else(|| {
                items
                    .iter()
                    .position(|item| item.command().is_some_and(|id| Some(id) == selected))
            })
            .or_else(|| items.iter().position(MenuFlyoutItem::enabled));
        if !self.handles_keys {
            let mut state = state.borrow_mut();
            if state.external_selection != initial {
                state.external_selection = initial;
                if let Some(index) = initial {
                    scroll.scroll_to_item(index);
                }
            }
        }
        let handles_keys = self.handles_keys;
        let keyboard_focus = focus.is_focused(window) && window.last_input_was_keyboard();
        div()
            .id(self.id)
            .relative()
            .w_full()
            .max_h(self.max_height)
            .overflow_hidden()
            .child(
                div()
                    .id("list-viewport")
                    .role(Role::ListBox)
                    .aria_label(self.label)
                    .track_focus(&focus)
                    .tab_stop(handles_keys)
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_h(self.max_height)
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .on_key_down(move |event, window, cx| {
                        if !handles_keys {
                            return;
                        }
                        let key = event.keystroke.key.as_str();
                        if key == "space" || key == "enter" {
                            if let Some(id) = initial.and_then(|i| keys.get(i)?.command()) {
                                invoke_key(id, window, cx);
                            }
                        } else if let Some(next) = next_row(&keys, initial, key, false) {
                            key_state.borrow_mut().cursor = Some(next);
                            key_scroll.scroll_to_item(next);
                            window.refresh();
                        } else if key != "up" && key != "down" {
                            return;
                        }
                        cx.stop_propagation();
                    })
                    .children(items.iter().cloned().enumerate().map(|(index, item)| {
                        let mut row = div().id(("list-row", index)).flex_shrink_0();
                        if let MenuFlyoutItem::Command {
                            id, label, enabled, ..
                        } = item
                        {
                            let state = state.clone();
                            let focus = focus.clone();
                            let invoke = self.invoked.clone();
                            let checked = selected == Some(id);
                            let trailing = trailing_labels.get(&id).cloned();
                            let accessible_label = match &trailing {
                                Some(status) => format!("{label}, {status}").into(),
                                None => label.clone(),
                            };
                            row = row
                                .role(Role::ListBoxOption)
                                .aria_label(accessible_label)
                                .aria_selected(checked)
                                .relative()
                                .h(px(LIST_H))
                                .flex()
                                .items_center()
                                .pl(px(16.))
                                .pr(px(12.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(rgba(0))
                                .text_color(if enabled { fg } else { disabled })
                                .when(checked, |row| {
                                    row.bg(if enabled {
                                        selected_bg
                                    } else {
                                        selected_disabled
                                    })
                                    .child(
                                        div()
                                            .absolute()
                                            .left(px(0.))
                                            .top(px((LIST_H - 16.) / 2. - 1.))
                                            .w(px(3.))
                                            .h(px(16.))
                                            .rounded(px(LIST_INDICATOR_RADIUS))
                                            .bg(if enabled { accent } else { disabled }),
                                    )
                                })
                                .when(keyboard_focus && initial == Some(index), |row| {
                                    row.border_color(fg)
                                })
                                .when(enabled, |row| {
                                    row.cursor_pointer()
                                        .hover(move |row| {
                                            row.bg(if checked { selected_hover } else { hover })
                                        })
                                        .active(move |row| {
                                            row.bg(if checked { selected_bg } else { pressed })
                                        })
                                        .on_click(move |_, window, cx| {
                                            state.borrow_mut().cursor = Some(index);
                                            focus.focus(window, cx);
                                            invoke(id, window, cx);
                                        })
                                })
                                .when_some(leading.remove(&id), |el, visual| {
                                    el.child(div().mr_2().child(visual))
                                })
                                .child(div().flex_1().min_w_0().truncate().child(label))
                                .map(|el| {
                                    if let Some(custom) = trailing_elements.remove(&id) {
                                        el.child(div().ml(px(12.)).flex_shrink_0().child(custom))
                                    } else if let Some(status) = trailing {
                                        el.child(
                                            div()
                                                .ml(px(12.))
                                                .flex_shrink_0()
                                                .text_size(px(12.))
                                                .line_height(px(16.))
                                                .text_color(if enabled {
                                                    secondary
                                                } else {
                                                    disabled
                                                })
                                                .child(status),
                                        )
                                    } else {
                                        el
                                    }
                                });
                        } else {
                            row = row.mx(px(4.)).my(px(2.)).h(px(1.)).bg(divider);
                        }
                        row
                    })),
            )
            .child(
                crate::primitives::vertical_scroll_bar::VerticalScrollBar::new(
                    "list-indicator",
                    &scroll,
                    self.light,
                ),
            )
    }
}
