use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui::{
    AnyElement, App, Bounds, ElementId, FocusHandle, IntoElement, Pixels, Role, SharedString,
    TextRun, Window, canvas, div, fill, font, point, prelude::*, px, rgba, size,
};

use super::flyout::{FlyoutAction, FlyoutRow, NavigationFlyout};
use super::motion::{Motion, RowAnchor, grouped_indicator_frame, indicator_frame};
use super::{NavigationViewItem, has_selection};
use crate::{
    NavigationTheme, NavigationViewItemHeader, NavigationViewItemSeparator,
    NavigationViewItemSeparatorOrientation,
    generated::navigation_tokens::{TOP_OVERFLOW_BUTTON_WIDTH, TOP_PANE_HEIGHT},
};

const TOP_GRID_INSET: f32 = 4.;
const TOP_CUSTOM_CONTENT_MIN_WIDTH: f32 = 48.;
const TOP_ITEM_HORIZONTAL_MARGIN: f32 = 4.;
const TOP_ITEM_HEIGHT: f32 = 36.;

fn menu_budget(width: f32, footer_width: f32) -> f32 {
    (width - footer_width - 2. * TOP_GRID_INSET - TOP_CUSTOM_CONTENT_MIN_WIDTH).max(0.)
}

pub(crate) enum TopEntry<Id> {
    Item {
        id: Id,
        label: SharedString,
        icon: Option<AnyElement>,
        children: Vec<NavigationViewItem<Id>>,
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
        TopEntry::Item {
            label,
            icon,
            children,
            ..
        } => {
            measure(window, label)
                + if children.is_empty() { 0. } else { 24. }
                + if icon.is_some() { 48. } else { 24. }
                + 2. * TOP_ITEM_HORIZONTAL_MARGIN
        }
        TopEntry::Header { label, .. } => measure(window, label) + 24.,
        TopEntry::Separator => 8.,
    }
}

fn contains_selection<Id: Eq>(entry: &TopEntry<Id>, selected: Option<&Id>) -> bool {
    match entry {
        TopEntry::Item { id, children, .. } => {
            Some(id) == selected || children.iter().any(|item| has_selection(item, selected))
        }
        _ => false,
    }
}

fn append_flyout_children<Id: Clone + Eq + 'static>(
    rows: &mut Vec<FlyoutRow>,
    children: &[NavigationViewItem<Id>],
    selected: Option<&Id>,
    depth: usize,
    activate: &Rc<dyn Fn(Id, &mut Window, &mut App)>,
) {
    for child in children {
        let callback = activate.clone();
        let id = child.id.clone();
        let label = if depth == 0 {
            child.label.clone()
        } else {
            format!("{}{}", " ".repeat(depth * 2), child.label).into()
        };
        rows.push(FlyoutRow {
            label,
            selected: Some(&id) == selected,
            invoke: Rc::new(move |window, cx| callback(id.clone(), window, cx)),
        });
        append_flyout_children(rows, &child.children, selected, depth + 1, activate);
    }
}

struct TopState {
    more: Cell<bool>,
    size: Cell<Option<f32>>,
    anchor: Cell<Option<Bounds<Pixels>>>,
    button: FocusHandle,
    popup: FocusHandle,
    slots: RefCell<Vec<FocusHandle>>,
    motion: RefCell<Motion>,
    branch: Cell<Option<usize>>,
    branch_anchor: Cell<Option<Bounds<Pixels>>>,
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
                    motion: RefCell::default(),
                    branch: Cell::new(None),
                    branch_anchor: Cell::new(None),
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
        let pressed_text = if light {
            rgba(0x0000009e)
        } else {
            rgba(0xffffffc5)
        };
        let text = if light {
            rgba(0x000000e4)
        } else {
            rgba(0xffffffff)
        };
        let widths: Vec<_> = self.menu.iter().map(|item| width(item, window)).collect();
        let footer_widths: Vec<_> = self.footer.iter().map(|item| width(item, window)).collect();
        let bar_width = state
            .size
            .get()
            .unwrap_or_else(|| f32::from(window.viewport_size().width));
        let footer_width: f32 = footer_widths.iter().sum();
        let available = menu_budget(bar_width, footer_width);
        let selected_index = self
            .menu
            .iter()
            .position(|entry| contains_selection(entry, self.selected.as_ref()));
        let primary = primary_items(&widths, available, selected_index);
        let more = primary.iter().any(|x| !x);
        if !more {
            state.more.set(false);
        }
        let size_handle = state.clone();
        let max_primary_item = (available - if more { TOP_OVERFLOW_BUTTON_WIDTH } else { 0. })
            .max(2. * TOP_ITEM_HORIZONTAL_MARGIN);
        let mut next_menu_x = TOP_GRID_INSET;
        let menu_positions = widths
            .iter()
            .zip(&primary)
            .map(|(&w, primary)| {
                primary.then(|| {
                    let width = w.min(max_primary_item);
                    let start = next_menu_x;
                    next_menu_x += width;
                    start + (width - 16.) / 2.
                })
            })
            .collect::<Vec<_>>();
        let mut next_footer_x = bar_width - TOP_GRID_INSET - footer_width;
        let footer_positions = footer_widths
            .iter()
            .map(|&w| {
                let start = next_footer_x;
                next_footer_x += w;
                start + (w - 16.) / 2.
            })
            .collect::<Vec<_>>();
        let selected_anchor = selected_index.map(RowAnchor::Menu).or_else(|| {
            self.footer
                .iter()
                .position(|entry| contains_selection(entry, self.selected.as_ref()))
                .map(RowAnchor::Footer)
        });
        let indicator = state.motion.borrow_mut().indicator(
            selected_anchor,
            std::time::Instant::now(),
            cx.reduce_motion(),
        );
        if indicator.is_some_and(|(_, _, t)| t < 1.) {
            window.request_animation_frame();
        }
        let accent = self.theme.accent;
        let selected = self.selected;
        let mut slots = state.slots.borrow_mut();
        let count = widths.len() + footer_widths.len();
        slots.resize_with(count, || cx.focus_handle().tab_stop(true));
        let handles = slots.clone();
        drop(slots);
        let mut visual_focus = Vec::new();
        for (i, entry) in self.menu.iter().chain(&self.footer).enumerate() {
            if i == widths.len() && more {
                visual_focus.push((usize::MAX, state.button.clone()));
            }
            if matches!(entry, TopEntry::Item { .. }) && (i >= widths.len() || primary[i]) {
                visual_focus.push((i, handles[i].clone()));
            }
        }
        if self.footer.is_empty() && more {
            visual_focus.push((usize::MAX, state.button.clone()));
        }
        let visual_focus = Rc::new(visual_focus);
        let overflow_focus = visual_focus.clone();
        if state
            .branch
            .get()
            .is_some_and(|i| i < primary.len() && !primary[i])
        {
            state.branch.set(None);
        }
        let branch_overlay = state.branch.get().and_then(|i| {
            let entry = self.menu.iter().chain(&self.footer).nth(i)?;
            let TopEntry::Item { children, .. } = entry else {
                return None;
            };
            let anchor = state.branch_anchor.get()?;
            let return_focus = handles.get(i)?.clone();
            let state_for_dismiss = state.clone();
            let dismiss: FlyoutAction = Rc::new(move |window, cx| {
                state_for_dismiss.branch.set(None);
                return_focus.focus(window, cx);
                window.refresh();
            });
            let close = dismiss.clone();
            let invoke = self.invoke.clone();
            let activate: Rc<dyn Fn(Id, &mut Window, &mut App)> = Rc::new(move |id, window, cx| {
                close(window, cx);
                if let Some(invoke) = &invoke {
                    invoke(id, window, cx);
                }
            });
            let mut rows = Vec::new();
            append_flyout_children(&mut rows, children, selected.as_ref(), 0, &activate);
            (!rows.is_empty()).then(|| NavigationFlyout {
                position: point(anchor.origin.x, anchor.bottom()),
                trigger: anchor,
                rows,
                focus: state.popup.clone(),
                dismiss,
                light,
                align_right: false,
            })
        });
        let draw_entry = |i: usize, entry: TopEntry<Id>, measured: f32| match entry {
            TopEntry::Separator => NavigationViewItemSeparator::new()
                .light_theme(light)
                .orientation(NavigationViewItemSeparatorOrientation::Vertical)
                .into_any_element(),
            TopEntry::Header { id, label } => NavigationViewItemHeader::new(id, label)
                .top(true)
                .light_theme(light)
                .into_any_element(),
            TopEntry::Item {
                id,
                label,
                icon,
                children,
            } => {
                let has_children = !children.is_empty();
                let is_selected = Some(&id) == selected.as_ref()
                    || children
                        .iter()
                        .any(|item| has_selection(item, selected.as_ref()));
                let popup = state.clone();
                let record_branch = state.clone();

                let has_icon = icon.is_some();
                let invoke = self.invoke.clone();
                let focus = handles[i].clone();
                let keyboard_focus = focus.is_focused(window) && window.last_input_was_keyboard();
                let keys = visual_focus.clone();
                let click_focus = focus.clone();
                div()
                    .id(("top-item", i))
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .relative()
                    .w(px((measured - 2. * TOP_ITEM_HORIZONTAL_MARGIN).max(0.)))
                    .mx(px(TOP_ITEM_HORIZONTAL_MARGIN))
                    .h(px(TOP_ITEM_HEIGHT))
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
                    .active(move |el| el.text_color(pressed_text))
                    .when(keyboard_focus, |el| el.border_1().border_color(text))
                    .on_click(move |_, window, cx| {
                        if has_children {
                            let showing = popup.branch.get() == Some(i);
                            popup.more.set(false);
                            popup.branch_anchor.set(None);
                            popup.branch.set((!showing).then_some(i));
                            if showing {
                                click_focus.focus(window, cx);
                            } else {
                                popup.popup.focus(window, cx);
                            }
                            window.refresh();
                        } else if let Some(invoke) = &invoke {
                            invoke(id.clone(), window, cx);
                        }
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
                    .when(has_children, |el| {
                        el.child(
                            canvas(
                                move |bounds, window, _| {
                                    if record_branch.branch.get() == Some(i) {
                                        if record_branch.branch_anchor.replace(Some(bounds))
                                            != Some(bounds)
                                        {
                                            window.request_animation_frame();
                                        }
                                    }
                                },
                                |_, (), _, _| {},
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        )
                    })
                    .when_some(icon, |el, icon| {
                        el.child(div().ml(px(12.)).w(px(16.)).flex_shrink_0().child(icon))
                    })
                    .child(
                        div()
                            .ml(px(if has_icon { 8. } else { 12. }))
                            .mr(px(12.))
                            .min_w_0()
                            .truncate()
                            .child(label),
                    )
                    .when(has_children, |el| {
                        el.child(if cfg!(windows) {
                            div()
                                .w(px(24.))
                                .flex_shrink_0()
                                .font_family("Segoe Fluent Icons")
                                .text_size(px(12.))
                                .child("\u{e70d}")
                        } else {
                            div().w(px(24.)).flex_shrink_0().child("\u{2304}")
                        })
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
                menu_visuals.push(draw_entry(i, item, w.min(max_primary_item)));
            } else if let TopEntry::Item {
                id,
                label,
                children,
                ..
            } = item
            {
                let checked = Some(&id) == selected.as_ref();
                let state = state.clone();
                let caller = self.invoke.clone();
                let activate: Rc<dyn Fn(Id, &mut Window, &mut App)> =
                    Rc::new(move |id, window, cx| {
                        state.more.set(false);
                        state.button.focus(window, cx);
                        if let Some(caller) = &caller {
                            caller(id, window, cx);
                        }
                        window.refresh();
                    });
                let invoke = activate.clone();
                overflow_rows.push(FlyoutRow {
                    label,
                    selected: checked,
                    invoke: Rc::new(move |window, cx| invoke(id.clone(), window, cx)),
                });
                append_flyout_children(
                    &mut overflow_rows,
                    &children,
                    selected.as_ref(),
                    1,
                    &activate,
                );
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
                    .px(px(TOP_GRID_INSET))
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
                                .aria_label(rust_i18n::t!("more_navigation_items").into_owned())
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
                                .on_key_down(move |event, window, cx| {
                                    let Some(current) =
                                        overflow_focus.iter().position(|(i, _)| *i == usize::MAX)
                                    else {
                                        return;
                                    };
                                    let next = match event.keystroke.key.as_str() {
                                        "left" => current.checked_sub(1),
                                        "right" => Some(current + 1),
                                        "home" => Some(0),
                                        "end" => overflow_focus.len().checked_sub(1),
                                        _ => return,
                                    };
                                    if let Some((_, focus)) =
                                        next.and_then(|i| overflow_focus.get(i))
                                    {
                                        focus.focus(window, cx);
                                        cx.stop_propagation();
                                    }
                                })
                                .on_click(move |_, window, cx| {
                                    click.branch.set(None);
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
                    .children(footer_visuals)
                    .when_some(indicator, |el, (from, to, progress)| {
                        el.child(
                            canvas(
                                |_, _, _| (),
                                move |bounds, (), window, _| {
                                    let coordinate = |anchor| match anchor {
                                        RowAnchor::Menu(i) => {
                                            menu_positions.get(i).copied().flatten()
                                        }
                                        RowAnchor::Footer(i) => footer_positions.get(i).copied(),
                                    };
                                    let Some(to_x) = coordinate(to) else {
                                        return;
                                    };
                                    let draw = |(left, width): (f32, f32), window: &mut Window| {
                                        let rect = Bounds::new(
                                            point(
                                                bounds.origin.x + px(left),
                                                bounds.origin.y
                                                    + px((TOP_PANE_HEIGHT + TOP_ITEM_HEIGHT) / 2.
                                                        - 7.),
                                            ),
                                            size(px(width), px(3.)),
                                        );
                                        window.paint_quad(fill(rect, accent).corner_radii(px(2.)));
                                    };
                                    if let Some(from_x) = coordinate(from).filter(|_| progress < 1.)
                                    {
                                        if from.same_group(to) {
                                            draw(indicator_frame(from_x, to_x, progress), window);
                                        } else {
                                            let [outgoing, incoming] =
                                                grouped_indicator_frame(from_x, to_x, progress);
                                            draw(outgoing, window);
                                            draw(incoming, window);
                                        }
                                    } else {
                                        draw((to_x, 16.), window);
                                    }
                                },
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .border_t_1()
                    .border_color(self.theme.content_border)
                    .bg(self.theme.content)
                    .child(self.content),
            )
            .when_some(overlay.or(branch_overlay), |el, overlay| el.child(overlay))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_top_selection_marks_and_keeps_its_primary_parent() {
        let parent = TopEntry::Item {
            id: 3,
            label: "Controls".into(),
            icon: None,
            children: vec![
                NavigationViewItem::new(4, "Inputs")
                    .children([NavigationViewItem::new(5, "Button")]),
            ],
        };
        assert!(!contains_selection(&parent, Some(&6)));
        assert!(contains_selection(&parent, Some(&5)));
        let mut rows = Vec::new();
        let activate: Rc<dyn Fn(u32, &mut Window, &mut App)> = Rc::new(|_, _, _| {});
        let TopEntry::Item { children, .. } = parent else {
            unreachable!()
        };
        append_flyout_children(&mut rows, &children, Some(&5), 0, &activate);
        assert_eq!(rows.len(), 2);
        assert!(!rows[0].selected);
        assert!(rows[1].selected);
        assert!(rows[1].label.ends_with("Button"));
    }

    #[test]
    fn top_layout_reserves_the_grid_insets_footer_and_winui_spacer() {
        assert_eq!(menu_budget(400., 80.), 264.);
        assert_eq!(menu_budget(140., 90.), 0.);
        let widths = [68., 68., 68., 68.];
        // Invoking an overflow entry makes it visible and keeps source order.
        let available = menu_budget(270., 70.);
        assert_eq!(
            primary_items(&widths, available, None),
            [true, false, false, false]
        );
        assert_eq!(
            primary_items(&widths, available, Some(3)),
            [false, false, false, true]
        );
        assert_eq!(
            primary_items(&widths, menu_budget(400., 70.), Some(3)),
            [true; 4]
        );
    }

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
