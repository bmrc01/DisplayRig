use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui::{
    AnyElement, App, Bounds, ElementId, FocusHandle, IntoElement, Pixels, Role, SharedString,
    TextRun, Window, canvas, div, font, point, prelude::*, px, rgba,
};

use super::flyout::{FlyoutAction, FlyoutRow, NavigationFlyout};
use crate::{
    NavigationTheme, NavigationViewItemHeader, NavigationViewItemSeparator,
    NavigationViewItemSeparatorOrientation,
    generated::navigation_tokens::{TOP_OVERFLOW_BUTTON_WIDTH, TOP_PANE_HEIGHT},
};

pub(crate) enum TopEntry<Id> {
    Item {
        id: Id,
        label: SharedString,
        icon: Option<AnyElement>,
    },
    Header {
        id: SharedString,
        label: SharedString,
    },
    Separator,
}

/// Measured widths, not character counts. Reserve the overflow button only when
/// needed, preserve original order and protect the selected item when shrinking.
fn primary_items(widths: &[f32], available: f32, selected: Option<usize>) -> Vec<bool> {
    if widths.iter().sum::<f32>() <= available {
        return vec![true; widths.len()];
    }
    let mut remaining = (available - TOP_OVERFLOW_BUTTON_WIDTH).max(0.);
    let mut primary = vec![false; widths.len()];
    let protected = selected.filter(|&i| i < widths.len()).unwrap_or(0);
    if let Some(&w) = widths.get(protected) {
        primary[protected] = true;
        remaining -= w;
    }
    for (i, width) in widths.iter().enumerate() {
        if primary[i] {
            continue;
        }
        if *width > remaining {
            break;
        }
        primary[i] = true;
        remaining -= width;
    }
    primary
}

fn measure(window: &Window, label: &SharedString) -> f32 {
    let clean: SharedString = label.replace('\n', " ").into();
    let font = font("Segoe UI Variable Text");
    let run = TextRun {
        len: clean.len(),
        font,
        color: rgba(0xffffffff).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(clean, px(14.), &[run], None);
    f32::from(line.width).ceil()
}

fn width<Id>(value: &TopEntry<Id>, window: &Window) -> f32 {
    match value {
        TopEntry::Item { label, icon, .. } => {
            measure(window, label) + if icon.is_some() { 44. } else { 24. }
        }
        TopEntry::Header { label, .. } => measure(window, label) + 24.,
        TopEntry::Separator => 8.,
    }
}

struct TopState {
    more: Cell<bool>,
    size: Cell<Option<f32>>,
    anchor: Cell<Option<Bounds<Pixels>>>,
    button: FocusHandle,
    popup: FocusHandle,
    slots: RefCell<Vec<FocusHandle>>,
}

pub(crate) struct TopNavigation<Id> {
    pub id: SharedString,
    pub menu: Vec<TopEntry<Id>>,
    pub footer: Vec<TopEntry<Id>>,
    pub selected: Option<Id>,
    pub content: AnyElement,
    pub theme: NavigationTheme,
    pub invoke: Option<Rc<dyn Fn(Id, &mut Window, &mut App)>>,
}

impl<Id: Clone + Eq + 'static> TopNavigation<Id> {
    pub fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state_entity = window.use_keyed_state(
            (ElementId::from(self.id.clone()), "top-mode"),
            cx,
            |_, cx| {
                Rc::new(TopState {
                    more: false.into(),
                    size: None.into(),
                    anchor: None.into(),
                    button: cx.focus_handle().tab_stop(true),
                    popup: cx.focus_handle(),
                    slots: RefCell::default(),
                })
            },
        );
        let state = state_entity.read(cx).clone();
        let light = self.theme.pane.r > 0.5;
        let hover = if light {
            rgba(0x00000009)
        } else {
            rgba(0xffffff0f)
        };
        let press = if light {
            rgba(0x00000006)
        } else {
            rgba(0xffffff0a)
        };
        let text = if light {
            rgba(0x000000e4)
        } else {
            rgba(0xffffffff)
        };
        let widths: Vec<_> = self.menu.iter().map(|item| width(item, window)).collect();
        let footer_widths: Vec<_> = self.footer.iter().map(|item| width(item, window)).collect();
        let reserved: f32 = footer_widths.iter().sum::<f32>() + 8.;
        let available = state
            .size
            .get()
            .unwrap_or_else(|| f32::from(window.viewport_size().width))
            - reserved;
        let selected_index = self.menu.iter().position(|entry| {
            matches!(entry, TopEntry::Item { id, .. } if Some(id) == self.selected.as_ref())
        });
        let primary = primary_items(&widths, available, selected_index);
        let more = primary.iter().any(|x| !x);
        if !more {
            state.more.set(false);
        }
        let size_handle = state.clone();
        let accent = self.theme.accent;
        let selected = self.selected;
        let mut slots = state.slots.borrow_mut();
        let count = widths.len() + footer_widths.len();
        slots.resize_with(count, || cx.focus_handle().tab_stop(true));
        let handles = slots.clone();
        drop(slots);
        let mut visual_focus = Vec::new();
        for (i, entry) in self.menu.iter().chain(&self.footer).enumerate() {
            if matches!(entry, TopEntry::Item { .. }) && (i >= widths.len() || primary[i]) {
                visual_focus.push((i, handles[i].clone()));
            }
        }
        let visual_focus = Rc::new(visual_focus);
        let draw_entry = |i: usize, entry: TopEntry<Id>, measured: f32| match entry {
            TopEntry::Separator => NavigationViewItemSeparator::new()
                .light_theme(light)
                .orientation(NavigationViewItemSeparatorOrientation::Vertical)
                .into_any_element(),
            TopEntry::Header { id, label } => NavigationViewItemHeader::new(id, label)
                .top(true)
                .light_theme(light)
                .into_any_element(),
            TopEntry::Item { id, label, icon } => {
                let is_selected = Some(&id) == selected.as_ref();
                let invoke = self.invoke.clone();
                let focus = handles[i].clone();
                let keyboard_focus = focus.is_focused(window) && window.last_input_was_keyboard();
                let keys = visual_focus.clone();
                div()
                    .id(("top-item", i))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .relative()
                    .w(px(measured))
                    .h(px(40.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .text_size(px(14.))
                    .track_focus(&focus)
                    .tab_stop(true)
                    .when(!is_selected, |el| {
                        el.hover(move |el| el.bg(hover))
                            .active(move |el| el.bg(press))
                    })
                    .when(keyboard_focus, |el| el.border_1().border_color(text))
                    .when_some(invoke, |el, invoke| {
                        el.on_click(move |_, window, cx| invoke(id.clone(), window, cx))
                    })
                    .on_key_down(move |event, window, cx| {
                        let Some(index) = keys.iter().position(|(key, _)| *key == i) else {
                            return;
                        };
                        let next = match event.keystroke.key.as_str() {
                            "left" => index.checked_sub(1),
                            "right" => Some(index + 1),
                            "home" => Some(0),
                            "end" => keys.len().checked_sub(1),
                            _ => return,
                        };
                        if let Some((_, focus)) = next.and_then(|n| keys.get(n)) {
                            focus.focus(window, cx);
                            cx.stop_propagation();
                        }
                    })
                    .when_some(icon, |el, icon| {
                        el.child(div().ml(px(8.)).w(px(16.)).child(icon))
                    })
                    .child(div().mx(px(12.)).min_w_0().truncate().child(label))
                    .when(is_selected, |el| {
                        el.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .w_full()
                                .flex()
                                .justify_center()
                                .child(div().w(px(16.)).h(px(3.)).rounded(px(2.)).bg(accent)),
                        )
                    })
                    .into_any_element()
            }
        };

        let mut overflow_rows = Vec::new();
        let mut menu_visuals = Vec::new();
        for (i, (item, w)) in self
            .menu
            .into_iter()
            .zip(widths.iter().copied())
            .enumerate()
        {
            if primary[i] {
                menu_visuals.push(draw_entry(i, item, w.min(available.max(36.))));
            } else if let TopEntry::Item { id, label, .. } = item {
                let checked = Some(&id) == selected.as_ref();
                let state = state.clone();
                let caller = self.invoke.clone();
                overflow_rows.push(FlyoutRow {
                    label,
                    selected: checked,
                    invoke: Rc::new(move |window, cx| {
                        state.more.set(false);
                        state.button.focus(window, cx);
                        if let Some(caller) = &caller {
                            caller(id.clone(), window, cx);
                        }
                        window.refresh();
                    }),
                });
            }
        }
        let footer_visuals = self
            .footer
            .into_iter()
            .zip(footer_widths)
            .enumerate()
            .map(|(i, (item, w))| draw_entry(widths.len() + i, item, w))
            .collect::<Vec<_>>();
        let overlay = if more && state.more.get() && !overflow_rows.is_empty() {
            state.anchor.get().map(|trigger| {
                let dismiss_state = state.clone();
                let dismiss: FlyoutAction = Rc::new(move |window, cx| {
                    dismiss_state.more.set(false);
                    dismiss_state.button.focus(window, cx);
                    window.refresh();
                });
                NavigationFlyout {
                    position: point(trigger.right(), trigger.bottom()),
                    trigger,
                    rows: overflow_rows,
                    focus: state.popup.clone(),
                    dismiss,
                    light,
                    align_right: true,
                }
            })
        } else {
            None
        };
        let click = state.clone();
        let record = state.clone();
        div()
            .id(self.id)
            .size_full()
            .flex()
            .flex_col()
            .bg(self.theme.pane)
            .text_color(text)
            .font_family("Segoe UI Variable Text")
            .child(
                div()
                    .id("top-navigation")
                    .role(Role::Navigation)
                    .relative()
                    .h(px(TOP_PANE_HEIGHT))
                    .w_full()
                    .px(px(4.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                let width = f32::from(bounds.size.width);
                                if size_handle.size.replace(Some(width)) != Some(width) {
                                    window.request_animation_frame();
                                }
                            },
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .size_full()
                        .top_0()
                        .left_0(),
                    )
                    .children(menu_visuals)
                    .when(more, |el| {
                        el.child(
                            div()
                                .id("top-overflow")
                                .role(Role::Button)
                                .aria_label("More navigation items")
                                .relative()
                                .w(px(TOP_OVERFLOW_BUTTON_WIDTH))
                                .h(px(40.))
                                .flex_shrink_0()
                                .flex()
                                .justify_center()
                                .items_center()
                                .rounded(px(4.))
                                .hover(move |el| el.bg(hover))
                                .active(move |el| el.bg(press))
                                .track_focus(&state.button)
                                .tab_stop(true)
                                .on_click(move |_, window, cx| {
                                    let open = !click.more.get();
                                    click.more.set(open);
                                    if open {
                                        click.popup.focus(window, cx);
                                    }
                                    window.refresh();
                                })
                                .child(
                                    canvas(
                                        move |bounds, _, _| record.anchor.set(Some(bounds)),
                                        |_, (), _, _| {},
                                    )
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .size_full(),
                                )
                                .child("⋯"),
                        )
                    })
                    .child(div().flex_1().min_w_0())
                    .children(footer_visuals),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .rounded_tl(px(8.))
                    .border_t_1()
                    .border_color(self.theme.content_border)
                    .bg(self.theme.content)
                    .child(self.content),
            )
            .when_some(overlay, |el, overlay| el.child(overlay))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overflow_reserves_button_and_retains_selected() {
        let sizes = [70., 70., 70., 70.];
        assert_eq!(primary_items(&sizes, 280., Some(3)), [true; 4]);
        assert_eq!(
            primary_items(&sizes, 180., Some(3)),
            [true, false, false, true]
        );
        assert_eq!(
            primary_items(&sizes, 60., Some(3)),
            [false, false, false, true]
        );
        assert_eq!(
            primary_items(&sizes, 130., None),
            [true, false, false, false]
        );
    }
}
