use gpui::{
    AnyElement, App, Div, IntoElement, KeyDownEvent, Pixels, ScrollHandle, SharedString, Stateful,
    Window, div, point, prelude::*, px, rgb,
};

use crate::primitives::vertical_scroll_bar::VerticalScrollBar;

const LINE_STEP: f32 = 40.;

/// A vertically scrolling viewport with an overlay scrollbar.
///
/// Set a height or place it in a bounded parent. Horizontal scrolling and zoom
/// are not supported. A caller can provide its own GPUI handle for scroll-to
/// behavior, or omit it to let the viewer keep a handle keyed by its id.
#[derive(IntoElement)]
pub struct ScrollViewer {
    id: SharedString,
    content: AnyElement,
    scroll: Option<ScrollHandle>,
    height: Option<Pixels>,
    light: bool,
    label: SharedString,
}

impl ScrollViewer {
    pub fn new(id: impl Into<SharedString>, content: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            content: content.into_any_element(),
            scroll: None,
            height: None,
            light: false,
            label: rust_i18n::t!("scrollable_content").into_owned().into(),
        }
    }

    pub fn scroll_handle(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    pub fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    pub fn light_theme(mut self, light: bool) -> Self {
        self.light = light;
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }
}

pub(crate) fn scroll_host(id: impl Into<SharedString>, scroll: &ScrollHandle) -> Stateful<Div> {
    div()
        .id(id.into())
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .overflow_y_scroll()
        .track_scroll(scroll)
}

fn keyboard_offset(key: &str, offset: f32, viewport: f32, limit: f32) -> Option<f32> {
    if limit <= 0. || viewport <= 0. {
        return None;
    }
    let next = match key {
        "up" => offset - LINE_STEP,
        "down" => offset + LINE_STEP,
        "pageup" => offset - viewport,
        "pagedown" => offset + viewport,
        "home" => 0.,
        "end" => limit,
        _ => return None,
    }
    .clamp(0., limit);
    (next != offset).then_some(next)
}

impl RenderOnce for ScrollViewer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scroll = self.scroll.unwrap_or_else(|| {
            window
                .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::new())
                .read(cx)
                .clone()
        });
        let keyboard = scroll.clone();
        let focus_color = if self.light {
            rgb(0x202020)
        } else {
            rgb(0xffffff)
        };
        div()
            .id(self.id)
            .relative()
            .w_full()
            .h_full()
            .min_h_0()
            .overflow_hidden()
            .when_some(self.height, |element, height| element.h(height))
            .child(
                scroll_host("viewport", &scroll)
                    .h_full()
                    .aria_label(self.label)
                    .focusable()
                    .tab_stop(true)
                    .border_1()
                    .border_color(gpui::rgba(0))
                    .focus_visible(move |el| el.border_color(focus_color))
                    .on_key_down(move |event: &KeyDownEvent, window, cx| {
                        if event.keystroke.modifiers.control
                            || event.keystroke.modifiers.alt
                            || event.keystroke.modifiers.platform
                        {
                            return;
                        }
                        let current = keyboard.offset();
                        if let Some(next) = keyboard_offset(
                            &event.keystroke.key,
                            -f32::from(current.y),
                            f32::from(keyboard.bounds().size.height),
                            f32::from(keyboard.max_offset().y),
                        ) {
                            keyboard.set_offset(point(current.x, px(-next)));
                            cx.stop_propagation();
                            window.refresh();
                        }
                    })
                    .child(div().flex_none().w_full().child(self.content)),
            )
            .child(VerticalScrollBar::new(
                "vertical-indicator",
                &scroll,
                self.light,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_navigation_clamps_and_does_not_consume_at_boundaries() {
        assert_eq!(keyboard_offset("down", 0., 200., 600.), Some(40.));
        assert_eq!(keyboard_offset("up", 0., 200., 600.), None);
        assert_eq!(keyboard_offset("pageup", 300., 200., 600.), Some(100.));
        assert_eq!(keyboard_offset("pagedown", 550., 200., 600.), Some(600.));
        assert_eq!(keyboard_offset("home", 600., 200., 600.), Some(0.));
        assert_eq!(keyboard_offset("end", 50., 200., 600.), Some(600.));
        assert_eq!(keyboard_offset("end", 0., 200., 0.), None);
        assert_eq!(keyboard_offset("left", 50., 200., 600.), None);
    }
}
