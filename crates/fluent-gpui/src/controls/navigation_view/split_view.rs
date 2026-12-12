use gpui::{AnyElement, App, MouseButton, Window, div, prelude::*, px};

pub(crate) type Dismiss = Box<dyn Fn(&mut Window, &mut App)>;

/// Layout-only part of a lateral SplitView. The caller owns pane state and motion.
#[derive(IntoElement)]
pub(crate) struct SplitView {
    pub pane: AnyElement,
    pub content: AnyElement,
    pub overlay: bool,
    pub compact_width: f32,
    pub pane_width: f32,
    pub dismiss: Option<Dismiss>,
}

impl RenderOnce for SplitView {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let body = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .when(self.overlay, |el| el.pl(px(self.compact_width)))
            .child(self.content);
        let pane = div()
            .w(px(self.pane_width))
            .h_full()
            .flex_shrink_0()
            .when(self.overlay, |el| el.absolute().left_0().top_0())
            .child(self.pane);
        let root = div().relative().size_full().flex();
        if self.overlay {
            root.child(body)
                .when_some(self.dismiss, |el, dismiss| {
                    el.child(
                        div()
                            .id("light-dismiss")
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(self.pane_width))
                            .right_0()
                            .occlude()
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                dismiss(window, cx);
                            }),
                    )
                })
                .child(pane)
        } else {
            root.child(pane).child(body)
        }
    }
}
