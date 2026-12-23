//! Monitor tiles, dragging and placement in the editor.
use super::Editor;
use crate::app::DisplayPanel;
use crate::app::navigation::PAGE_PADDING;
use crate::app::theme::{BODY_FONT, Theme};
use crate::profiles::DesktopMode;
use crate::profiles::arrangement::{Rect, snap};
use gpui::{
    App, Bounds, Context, Div, DragMoveEvent, ElementId, FontWeight, Pixels, Point, Window, canvas,
    div, point, prelude::*, px, size,
};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

impl Editor {
    fn move_display(&mut self, id: &str, key: &str) {
        let mut rects = self.draft.rectangles();
        let Some(mut wanted) = rects.remove(id) else {
            return;
        };
        let others: Vec<_> = rects.into_values().collect();
        // Align the free axis with the closest display on the requested edge.
        // Keeping the old coordinate can leave only one pixel of shared edge.
        let Some(anchor) = others.iter().min_by_key(|r| match key {
            "left" => (r.x, r.y.abs_diff(wanted.y)),
            "right" => (-r.right(), r.y.abs_diff(wanted.y)),
            "up" => (r.y, r.x.abs_diff(wanted.x)),
            _ => (-r.bottom(), r.x.abs_diff(wanted.x)),
        }) else {
            return;
        };
        (wanted.x, wanted.y) = match key {
            "left" => (anchor.x - wanted.width, anchor.y),
            "right" => (anchor.right(), anchor.y),
            "up" => (anchor.x, anchor.y - wanted.height),
            "down" => (anchor.x, anchor.bottom()),
            _ => return,
        };
        if let Some(rect) = snap(wanted, &others, 0) {
            self.draft.position(id, rect);
        }
    }

    fn drop_position(
        &self,
        drag: &DisplayDrag,
        cursor: Point<Pixels>,
        bounds: Bounds<Pixels>,
        frame: LayoutFrame,
    ) -> Option<Rect> {
        if !bounds.contains(&cursor) {
            return None;
        }
        let settings = *self
            .draft
            .layout
            .get(&drag.id)
            .or_else(|| self.draft.disabled.get(&drag.id))?;
        let mut wanted = Rect::from_settings(settings)?;
        let offset = if self.draft.layout.contains_key(&drag.id) {
            drag.offset.get()
        } else {
            point(
                px(wanted.width as f32 * frame.scale / 2.),
                px(wanted.height as f32 * frame.scale / 2.),
            )
        };
        let local = cursor - bounds.origin - offset;
        wanted.x = ((f32::from(local.x) - frame.origin_x) / frame.scale).round() as i32;
        wanted.y = ((f32::from(local.y) - frame.origin_y) / frame.scale).round() as i32;
        let others: Vec<_> = self
            .draft
            .rectangles()
            .into_iter()
            .filter(|(id, _)| *id != drag.id)
            .map(|(_, rect)| rect)
            .collect();
        snap(wanted, &others, (10. / frame.scale).round() as i32)
    }
}

impl DisplayPanel {
    pub(super) fn arrangement(
        &self,
        editor: &Editor,
        content_width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let rectangles = editor.draft.rectangles();
        let width = content_width - 2. * PAGE_PADDING;
        let height = 254.;
        let frame = LayoutFrame::fit(rectangles.values().copied(), width, height);
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let canvas_bounds = Rc::clone(&bounds);
        let surface = div()
            .id("arrangement")
            .relative()
            .w_full()
            .h(px(height))
            .overflow_hidden()
            .rounded(px(8.))
            .border_1()
            .border_color(theme.stroke)
            .bg(theme.inset)
            .child(
                canvas(move |area, _, _| canvas_bounds.set(area), |_, (), _, _| {})
                    .absolute()
                    .size_full(),
            )
            .on_drag_move(
                cx.listener(move |panel, event: &DragMoveEvent<DisplayDrag>, _, cx| {
                    if let Some(editor) = panel.editor.as_mut() {
                        let candidate = editor.drop_position(
                            event.drag(cx),
                            event.event.position,
                            event.bounds,
                            frame,
                        );
                        if editor.drop_target != candidate {
                            editor.drop_target = candidate;
                            cx.notify();
                        }
                    }
                }),
            )
            .on_drop(cx.listener(move |panel, drag: &DisplayDrag, window, cx| {
                if let Some(editor) = panel.editor.as_mut()
                    && !panel.busy
                {
                    editor.drop_target = None;
                    if let Some(rect) =
                        editor.drop_position(drag, window.mouse_position(), bounds.get(), frame)
                    {
                        if editor.draft.layout.contains_key(&drag.id) {
                            editor.draft.position(&drag.id, rect);
                            editor.select(&drag.id);
                        } else {
                            editor.enable(&drag.id, Some(rect));
                        }
                    }
                    cx.notify();
                }
            }))
            .children(rectangles.iter().map(|(&id, &rect)| {
                let name = self.display_name(id);
                let selected = editor.draft.selected.as_deref() == Some(id);
                let main = editor.draft.layout[id]
                    .mode
                    .is_some_and(DesktopMode::is_primary);
                let target = id.to_owned();
                let keyboard_target = target.clone();
                let connected = self.displays.iter().any(|display| display.id == id);
                let area = frame.project(rect);
                let w = area.size.width;
                let h = area.size.height;
                let tile = div()
                    .id((ElementId::from(id.to_owned()), "tile"))
                    .w(w)
                    .h(h)
                    .border_1()
                    .border_color(if selected {
                        theme.accent
                    } else {
                        theme.track.alpha(0.5)
                    })
                    .rounded(px(4.))
                    .bg(if selected {
                        theme.selection
                    } else {
                        theme.surface
                    })
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .child(
                        div()
                            .max_w_full()
                            .truncate()
                            .px_1()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.clone()),
                    )
                    .when(main && h > px(44.), |el| {
                        el.child(theme.muted().child("Main display"))
                    })
                    .when(connected && h > px(76.) && w > px(112.), |el| {
                        el.child(
                            theme
                                .muted()
                                .child(format!("{} × {}", rect.width, rect.height)),
                        )
                    })
                    .when(!connected && h > px(38.), |el| {
                        el.child(theme.muted().child("Disconnected"))
                    })
                    .when(!self.busy, |el| {
                        el.cursor_move()
                            .on_click(cx.listener(move |panel, _, _, cx| {
                                panel.select_display(&target, cx);
                            }))
                            .on_drag(DisplayDrag::new(id), drag_ghost(name, theme))
                    });
                div()
                    .absolute()
                    .left(area.origin.x)
                    .top(area.origin.y)
                    .w(w)
                    .h(h)
                    .id((ElementId::from(id.to_owned()), "tile-keys"))
                    .on_key_down(
                        cx.listener(move |panel, event: &gpui::KeyDownEvent, _, cx| {
                            if panel.busy || panel.switching {
                                return;
                            }
                            let key = event.keystroke.key.as_str();
                            if key == "enter" || key == "space" {
                                panel.select_display(&keyboard_target, cx);
                                cx.stop_propagation();
                            } else if event.keystroke.modifiers.shift
                                && matches!(key, "left" | "right" | "up" | "down")
                            {
                                if let Some(editor) = panel.editor.as_mut() {
                                    editor.select(&keyboard_target);
                                    editor.move_display(&keyboard_target, key);
                                    cx.notify();
                                }
                                cx.stop_propagation();
                            }
                        }),
                    )
                    .child(self.display_menu(editor, id, tile, theme, cx))
            }))
            .when_some(
                editor.drop_target.filter(|_| cx.has_active_drag()),
                |el, rect| {
                    let area = frame.project(rect);
                    el.child(
                        div()
                            .absolute()
                            .left(area.origin.x)
                            .top(area.origin.y)
                            .w(area.size.width)
                            .h(area.size.height)
                            .rounded(px(4.))
                            .border_2()
                            .border_color(theme.accent),
                    )
                },
            );
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(heading("Arrangement"))
            .child(theme.muted().child(
                "Drag displays or use Shift + arrow keys to move them. Right-click or press Shift + F10 for options.",
            ))
            .child(surface)
            .children(
                editor
                    .draft
                    .layout
                    .keys()
                    .filter(|id| {
                        rectangles.get(id.as_str()).is_none_or(|rect| {
                            rectangles.values().filter(|other| *other == rect).count() > 1
                        })
                    })
                    .map(|id| {
                        let target = id.clone();
                        let tile = theme.button(
                            (ElementId::from(id.clone()), "unplaced"),
                            &self.display_name(id),
                            !self.busy,
                            cx.listener(move |panel, _, _, cx| panel.select_display(&target, cx)),
                        );
                        self.display_menu(editor, id, tile, theme, cx)
                    }),
            )
    }

    fn select_display(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            editor.select(id);
            cx.notify();
        }
    }

    fn display_menu(
        &self,
        editor: &Editor,
        id: &str,
        tile: impl IntoElement,
        theme: Theme,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        use fluent_gpui::{MenuFlyout, MenuFlyoutItem};
        let Some(settings) = editor.draft.layout.get(id) else {
            return tile.into_any_element();
        };
        if self.busy || self.switching {
            return tile.into_any_element();
        }
        let primary = settings.mode.is_some_and(DesktopMode::is_primary);
        let set_main = MenuFlyoutItem::new(0, "Set as main display");
        let disable = MenuFlyoutItem::new(1, "Disable");
        let items = [
            if primary || settings.mode.is_none() {
                set_main.disabled()
            } else {
                set_main
            },
            if editor.draft.layout.len() <= 1 {
                disable.disabled()
            } else {
                disable
            },
        ];
        let id = id.to_owned();
        let on_open = id.clone();
        let owner = cx.entity().downgrade();
        let opener = owner.clone();
        let menu = MenuFlyout::new(
            (ElementId::from(id.clone()), "actions"),
            format!("{} display actions", self.display_name(&id)),
            items,
            move |action, _, cx| {
                let _ = owner.update(cx, |panel, cx| {
                    if panel.busy || panel.switching {
                        return;
                    }
                    if let Some(editor) = &mut panel.editor {
                        if !editor.draft.layout.contains_key(&id) {
                            return;
                        }
                        if action == 0 {
                            editor.draft.make_primary(&id);
                            editor.replace_main = false;
                            panel.status.clear();
                        } else if editor.draft.layout.len() > 1 {
                            if editor.draft.primary() == Some(id.as_str())
                                && !editor.draft.layout.iter().any(|(other, mode)| {
                                    other != &id && mode.mode.is_some_and(DesktopMode::is_primary)
                                })
                            {
                                editor.replace_main = true;
                            } else {
                                match editor.disable(&id) {
                                    Ok(()) => panel.status.clear(),
                                    Err(error) => panel.report_error(error),
                                }
                            }
                        }
                        cx.notify();
                    }
                });
            },
        )
        .command_icon(1, '\u{e738}')
        .context_trigger(tile)
        .light_theme(theme.light)
        .on_context_requested(move |_, cx| {
            let _ = opener.update(cx, |panel, cx| panel.select_display(&on_open, cx));
        });
        let menu = if primary {
            menu.command_icon(0, '\u{e73e}')
        } else {
            menu
        };
        menu.into_any_element()
    }

    pub(super) fn disabled_displays(
        &self,
        editor: &Editor,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let mut ids: BTreeSet<_> = editor.draft.disabled.keys().map(String::as_str).collect();
        ids.extend(
            self.displays
                .iter()
                .filter(|display| !editor.draft.layout.contains_key(&display.id))
                .map(|display| display.id.as_str()),
        );
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when(!ids.is_empty(), |el| el.child(heading("Disabled displays")))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(ids.into_iter().map(|id| {
                        let target = id.to_owned();
                        let name = self.display_name(id);
                        let can_enable = editor
                            .draft
                            .disabled
                            .get(id)
                            .is_some_and(|settings| settings.mode.is_some())
                            && self.displays.iter().any(|display| display.id == id);
                        theme
                            .card()
                            .p_2()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id((ElementId::from(id.to_owned()), "disabled-tile"))
                                    .min_w_0()
                                    .truncate()
                                    .child(name.clone())
                                    .when(can_enable && !self.busy, |el| {
                                        el.cursor_move()
                                            .on_drag(DisplayDrag::new(id), drag_ghost(name, theme))
                                    }),
                            )
                            .child(theme.button(
                                (ElementId::from(id.to_owned()), "enable"),
                                "Enable",
                                can_enable && !self.busy,
                                cx.listener(move |panel, _, _, cx| {
                                    if let Some(editor) = panel.editor.as_mut() {
                                        editor.enable(&target, None);
                                        cx.notify();
                                    }
                                }),
                            ))
                    })),
            )
    }
}

fn heading(title: &str) -> Div {
    crate::app::theme::section_title(title)
}

#[derive(Clone, Copy)]
struct LayoutFrame {
    scale: f32,
    origin_x: f32,
    origin_y: f32,
}

impl LayoutFrame {
    fn fit(rects: impl Iterator<Item = Rect>, width: f32, height: f32) -> Self {
        let (left, top, right, bottom) = rects.fold((0, 0, 0, 0), |(l, t, r, b), rect| {
            (
                l.min(rect.x),
                t.min(rect.y),
                r.max(rect.right()),
                b.max(rect.bottom()),
            )
        });
        let w = (right - left).max(1) as f32;
        let h = (bottom - top).max(1) as f32;
        let scale = ((width - 90.) / w).min((height - 76.) / h).min(0.105);
        Self {
            scale,
            origin_x: (width - w * scale) / 2. - left as f32 * scale,
            origin_y: (height - h * scale) / 2. - top as f32 * scale,
        }
    }

    fn project(self, rect: Rect) -> Bounds<Pixels> {
        Bounds {
            origin: point(
                px(self.origin_x + rect.x as f32 * self.scale),
                px(self.origin_y + rect.y as f32 * self.scale),
            ),
            size: size(
                px(rect.width as f32 * self.scale),
                px(rect.height as f32 * self.scale),
            ),
        }
    }
}

struct DisplayDrag {
    id: String,
    offset: Cell<Point<Pixels>>,
}

impl DisplayDrag {
    fn new(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            offset: Cell::default(),
        }
    }
}

fn drag_ghost(
    name: String,
    theme: Theme,
) -> impl Fn(&DisplayDrag, Point<Pixels>, &mut Window, &mut App) -> gpui::Entity<DragLabel> {
    move |drag, offset, _, cx| {
        drag.offset.set(offset);
        cx.new(|_| DragLabel {
            name: name.clone(),
            theme,
        })
    }
}

struct DragLabel {
    name: String,
    theme: Theme,
}

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded(px(4.))
            .px_2()
            .py_1()
            .bg(self.theme.accent)
            .font_family(BODY_FONT)
            .text_size(px(14.))
            .text_color(self.theme.on_accent)
            .child(self.name.clone())
    }
}

#[test]
fn keyboard_placement_aligns_edges_and_keeps_the_main_origin() {
    use crate::profiles::{DisplaySettings, Profiles, arrangement::Draft};
    let screen = |x| DisplaySettings {
        mode: Some(DesktopMode {
            x,
            y: 0,
            width: 1920,
            height: 1080,
        }),
        ..Default::default()
    };
    let mut editor = Editor::new(
        Draft {
            layout: [("main".into(), screen(0)), ("side".into(), screen(1920))].into(),
            ..Default::default()
        },
        Default::default(),
        &[],
        &Profiles::default(),
    );
    for (key, position) in [
        ("up", (0, -1080)),
        ("left", (-1920, 0)),
        ("down", (0, 1080)),
        ("right", (1920, 0)),
    ] {
        editor.move_display("side", key);
        let mode = editor.draft.layout["side"].mode.unwrap();
        assert_eq!((mode.x, mode.y), position);
        assert_eq!(editor.draft.primary(), Some("main"));
    }
}
