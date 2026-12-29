use std::rc::Rc;

use gpui::{
    AnchoredPositionMode, App, Bounds, FocusHandle, IntoElement, Pixels, Point, Role, SharedString,
    Window, anchored, deferred, div, prelude::*, px, rgba,
};

pub(crate) type FlyoutAction = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct FlyoutRow {
    pub label: SharedString,
    pub selected: bool,
    pub invoke: FlyoutAction,
}

/// Popup presentation shared by lateral children and potential overflow hosts.
#[derive(IntoElement)]
pub(crate) struct NavigationFlyout {
    pub position: Point<Pixels>,
    pub trigger: Bounds<Pixels>,
    pub rows: Vec<FlyoutRow>,
    pub focus: FocusHandle,
    pub dismiss: FlyoutAction,
    pub light: bool,
    pub align_right: bool,
}

fn keyboard_index(key: &str, current: usize, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    match key {
        "up" => Some(current.saturating_sub(1)),
        "down" => Some(current.saturating_add(1).min(last)),
        "home" => Some(0),
        "end" => Some(last),
        _ => None,
    }
}

fn flyout_height(count: usize, viewport: f32, anchor_y: f32) -> f32 {
    let usable = (viewport - 16.).max(6.);
    let below_anchor = (viewport - 8. - anchor_y.max(8.)).clamp(0., usable);
    let content = count as f32 * 40. + 6.;
    // Keep RightEdgeAlignedTop when at least two full rows fit. At a low
    // anchor let GPUI shift the minimum viable popup back into the client.
    content.min(below_anchor.max(86.).min(usable)).max(6.)
}

impl RenderOnce for NavigationFlyout {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = self.focus;
        let focus_key = gpui::ElementId::from(&focus);
        let index =
            window.use_keyed_state(focus_key, cx, |_, _| std::cell::Cell::new(None::<usize>));
        let count = self.rows.len();
        let dismiss_keys = self.dismiss.clone();
        let dismiss_mouse = self.dismiss;
        let trigger = self.trigger;
        let actions = self
            .rows
            .iter()
            .map(|r| r.invoke.clone())
            .collect::<Vec<_>>();
        let foreground = if self.light {
            rgba(0x000000e4)
        } else {
            rgba(0xffffffff)
        };
        let hover = if self.light {
            rgba(0x00000009)
        } else {
            rgba(0xffffff0f)
        };
        let border = if self.light {
            rgba(0x00000019)
        } else {
            rgba(0xffffff14)
        };
        let bg = crate::MaterialTokens::for_theme(self.light)
            .desktop_fallback
            .fallback;
        let scroll = window
            .use_keyed_state((gpui::ElementId::from(&focus), "scroll"), cx, |_, _| {
                gpui::ScrollHandle::new()
            })
            .read(cx)
            .clone();
        let keyboard_scroll = scroll.clone();
        let rows = div()
            .id("flyout-rows")
            .w_full()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .children(self.rows.into_iter().enumerate().map(|(i, row)| {
                let invoke = row.invoke;
                div()
                    .id(("entry", i))
                    .role(Role::Button)
                    .aria_label(row.label.clone())
                    .h(px(36.))
                    .flex_shrink_0()
                    .mx(px(4.))
                    .my(px(2.))
                    .rounded(px(4.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .hover(move |el| el.bg(hover))
                    .when(index.read(cx).get() == Some(i) || row.selected, |e| {
                        e.bg(hover)
                    })
                    .on_click(move |_, window, cx| invoke(window, cx))
                    .child(div().min_w_0().truncate().child(row.label))
            }));
        let width = f32::from(window.viewport_size().width).clamp(24., 240.) - 16.;
        let height = flyout_height(
            count,
            f32::from(window.viewport_size().height),
            f32::from(self.position.y),
        );
        let root = div()
            .id("navigation-flyout")
            .role(Role::Group)
            .aria_label(rust_i18n::t!("child_navigation_items").into_owned())
            .track_focus(&focus)
            .occlude()
            .w(px(width))
            .h(px(height))
            .py(px(2.))
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_color(foreground)
            .text_size(px(14.))
            .shadow_md()
            .flex()
            .flex_col()
            .on_mouse_down_out(move |event, window, cx| {
                if !trigger.contains(&event.position) {
                    dismiss_mouse(window, cx);
                }
            })
            .on_key_down(move |event, window, cx| {
                let cell = index.read(cx);
                let current = cell.get();
                let key = event.keystroke.key.as_str();
                match key {
                    "escape" => {
                        cell.set(None);
                        dismiss_keys(window, cx);
                    }
                    "tab" => {
                        cell.set(None);
                        dismiss_keys(window, cx);
                        return;
                    }
                    "enter" | "space" => {
                        if let Some(invoke) = actions.get(current.unwrap_or(0)) {
                            cell.set(None);
                            invoke(window, cx);
                        }
                    }
                    _ => {
                        let next = if current.is_none() && key == "down" && count > 0 {
                            Some(0)
                        } else {
                            keyboard_index(key, current.unwrap_or(0), count)
                        };
                        let Some(next) = next else {
                            return;
                        };
                        cell.set(Some(next));
                        keyboard_scroll.scroll_to_item(next);
                    }
                }
                window.refresh();
                cx.stop_propagation();
            })
            .child(rows);
        deferred(
            anchored()
                .position_mode(AnchoredPositionMode::Window)
                .anchor(if self.align_right {
                    gpui::Anchor::TopRight
                } else {
                    gpui::Anchor::TopLeft
                })
                .position(self.position)
                .snap_to_window_with_margin(px(8.))
                .child(root),
        )
        .with_priority(2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tall_menu_preserves_anchor_when_there_is_room() {
        assert_eq!(flyout_height(20, 620., 175.), 437.);
        assert_eq!(flyout_height(20, 620., 602.), 86.);
        assert_eq!(flyout_height(1, 620., 175.), 46.);
    }

    #[test]
    fn keyboard_navigation_stays_in_the_flyout() {
        assert_eq!(keyboard_index("up", 0, 3), Some(0));
        assert_eq!(keyboard_index("down", 2, 3), Some(2));
        assert_eq!(keyboard_index("end", 0, 3), Some(2));
        assert_eq!(keyboard_index("home", 2, 3), Some(0));
        assert_eq!(keyboard_index("down", 0, 0), None);
    }
}
