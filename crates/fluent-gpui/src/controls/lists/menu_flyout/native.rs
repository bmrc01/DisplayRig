use super::super::{Invoked, MenuFlyoutItem, next_row};
use super::{MenuIcons, menu_bounds, menu_row};
use crate::generated::control_resources::MENU_INSET;
use gpui::{
    App, FocusHandle, IntoElement, Pixels, Point, Role, ScrollHandle, SharedString, Window, div,
    prelude::*, px,
};
use std::rc::Rc;

#[derive(Clone)]
pub(super) struct NativeMenuRequest {
    pub(super) icons: MenuIcons,
    pub(super) label: SharedString,
    pub(super) items: Rc<Vec<MenuFlyoutItem>>,
    pub(super) invoked: Invoked,
    pub(super) light: bool,
}

impl NativeMenuRequest {
    pub(super) fn open(
        &self,
        anchor: Point<Pixels>,
        keyboard: bool,
        trigger: FocusHandle,
        parent: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !crate::material::native_materials_available() {
            return false;
        }
        let parent_handle = parent.window_handle();
        let Some(display) = parent.display(cx) else {
            return false;
        };
        let display_id = display.id();
        // bounds() tracks the live client origin, including maximized windows.
        // All three rectangles are in logical DIPs. GPUI applies monitor DPI once.
        let origin = parent.bounds().origin + anchor;
        if !display.bounds().contains(&origin) {
            return false; // A spanning window may cross a second monitor's DPI boundary.
        }
        let placement = menu_bounds(&self.items, origin, display.visible_bounds());
        let request = self.clone();
        cx.open_window(
            gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(placement)),
                titlebar: None,
                kind: gpui::WindowKind::PopUp,
                is_resizable: false,
                is_movable: false,
                is_minimizable: false,
                window_background: gpui::WindowBackgroundAppearance::Transparent,
                display_id: Some(display_id),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Fluent Desktop Acrylic Menu");
                let surface =
                    crate::SystemMaterial::DesktopAcrylic.apply_surface(window, request.light);
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    // Do not close until it has been activated at least once;
                    // initial activation can arrive after building the view.
                    let mut activated = window.is_window_active();
                    cx.observe_window_activation(
                        window,
                        move |view: &mut NativeMenuView, window, cx| {
                            if window.is_window_active() {
                                activated = true;
                            } else if activated && !view.finished {
                                view.dismiss(None, false, window, cx);
                            }
                        },
                    )
                    .detach();
                    NativeMenuView {
                        current: keyboard
                            .then(|| request.items.iter().position(MenuFlyoutItem::enabled))
                            .flatten(),
                        finished: false,
                        request,
                        parent: parent_handle,
                        trigger,
                        focus,
                        surface,
                        scroll: ScrollHandle::new(),
                    }
                })
            },
        )
        .detach();
        true
    }
}

struct NativeMenuView {
    request: NativeMenuRequest,
    parent: gpui::AnyWindowHandle,
    trigger: FocusHandle,
    focus: FocusHandle,
    current: Option<usize>,
    surface: crate::MaterialSurface,
    finished: bool,
    scroll: ScrollHandle,
}

impl NativeMenuView {
    fn dismiss(
        &mut self,
        command: Option<usize>,
        restore: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if std::mem::replace(&mut self.finished, true) {
            return;
        }
        let parent = self.parent;
        let trigger = self.trigger.clone();
        let invoked = self.request.invoked.clone();
        window.remove_window();
        // Let the popup finish dispatching before activating or updating its owner.
        cx.defer(move |cx| {
            let _ = parent.update(cx, |_, parent, cx| {
                if restore {
                    parent.activate_window();
                    trigger.focus(parent, cx);
                }
                if let Some(id) = command {
                    invoked(id, parent, cx);
                }
            });
        });
    }
}

impl Render for NativeMenuView {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let border = self.surface.flyout_stroke(self.request.light);
        div()
            .id("desktop-acrylic-menu")
            .role(Role::Menu)
            .aria_label(self.request.label.clone())
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .border_1()
            .border_color(border)
            .overflow_hidden()
            .rounded(px(8.))
            .bg(self.surface.background())
            .children(self.surface.grain())
            .font_family("Segoe UI Variable Text")
            .on_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, w, cx| {
                let key = event.keystroke.key.as_str();
                match key {
                    "escape" => view.dismiss(None, true, w, cx),
                    "tab" => {
                        let reverse = event.keystroke.modifiers.shift;
                        let owner = view.parent;
                        view.dismiss(None, true, w, cx);
                        cx.defer(move |cx| {
                            let _ = owner.update(cx, |_, w, cx| {
                                if reverse {
                                    w.focus_prev(cx)
                                } else {
                                    w.focus_next(cx)
                                }
                            });
                        });
                    }
                    "enter" | "space" => {
                        if let Some(id) = view.current.and_then(|i| view.request.items[i].command())
                        {
                            view.dismiss(Some(id), true, w, cx);
                        }
                    }
                    _ => {
                        let Some(next) = next_row(&view.request.items, view.current, key, true)
                        else {
                            return;
                        };
                        view.current = Some(next);
                        view.scroll.scroll_to_item(next);
                        cx.notify();
                    }
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .id("menu-rows")
                    .flex()
                    .flex_col()
                    .size_full()
                    .py(px(MENU_INSET))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(self.request.items.iter().enumerate().map(|(index, item)| {
                        let cursor = item.enabled().then_some(index);
                        menu_row(
                            item,
                            index,
                            &self.request.icons,
                            self.request.light,
                            self.current,
                        )
                        .on_mouse_move(cx.listener(move |view, _, _, cx| {
                            if view.current != cursor {
                                view.current = cursor;
                                cx.notify();
                            }
                        }))
                        .when_some(item.command(), |row, id| {
                            row.on_click(cx.listener(move |view, _, w, cx| {
                                view.dismiss(Some(id), true, w, cx)
                            }))
                        })
                    })),
            )
    }
}
