//! Flat command menus and single-selection lists.
mod list_view;
mod menu_flyout;
pub use list_view::ListView;
pub use menu_flyout::MenuFlyout;

use gpui::{
    App, Bounds, FocusHandle, Pixels, Point, ScrollHandle, SharedString, Window, point, px,
};
use std::{cell::RefCell, rc::Rc};

type Invoked = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(Clone)]
pub enum MenuFlyoutItem {
    Command {
        id: usize,
        label: SharedString,
        enabled: bool,
    },
    Separator,
}

impl MenuFlyoutItem {
    pub fn new(id: usize, label: impl Into<SharedString>) -> Self {
        Self::Command {
            id,
            label: label.into(),
            enabled: true,
        }
    }

    pub fn disabled(mut self) -> Self {
        if let Self::Command { enabled, .. } = &mut self {
            *enabled = false;
        }
        self
    }

    fn enabled(&self) -> bool {
        matches!(self, Self::Command { enabled: true, .. })
    }

    fn command(&self) -> Option<usize> {
        match self {
            Self::Command {
                id, enabled: true, ..
            } => Some(*id),
            _ => None,
        }
    }
}

fn next_row(
    items: &[MenuFlyoutItem],
    current: Option<usize>,
    key: &str,
    wrap: bool,
) -> Option<usize> {
    let mut enabled = (0..items.len()).filter(|i| items[*i].enabled());
    match key {
        "home" => enabled.next(),
        "end" => enabled.next_back(),
        "up" => enabled
            .rfind(|i| current.is_none_or(|c| *i < c))
            .or_else(|| {
                wrap.then(|| items.iter().rposition(MenuFlyoutItem::enabled))
                    .flatten()
            }),
        "down" => enabled
            .find(|i| current.is_none_or(|c| *i > c))
            .or_else(|| {
                wrap.then(|| items.iter().position(MenuFlyoutItem::enabled))
                    .flatten()
            }),
        _ => None,
    }
}

struct RowsState {
    cursor: Option<usize>,
    external_selection: Option<usize>,
    scroll: ScrollHandle,
    trigger: FocusHandle,
    popup: FocusHandle,
    bounds: Option<Bounds<Pixels>>,
    position: Option<Point<Pixels>>,
    open: bool,
}

impl RowsState {
    fn new(cx: &mut App) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            cursor: None,
            external_selection: None,
            scroll: ScrollHandle::new(),
            trigger: cx.focus_handle().tab_stop(true),
            popup: cx.focus_handle(),
            bounds: None,
            position: None,
            open: false,
        }))
    }

    fn show(
        &mut self,
        cursor: Option<usize>,
        position: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.open = true;
        self.cursor = cursor;
        self.position = position;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.popup.focus(window, cx);
        window.refresh();
    }

    fn close(&mut self, window: &mut Window, cx: &mut App, restore: bool) {
        self.open = false;
        self.cursor = None;
        if restore {
            self.trigger.focus(window, cx);
        }
        window.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::menu_flyout::menu_bounds;
    use super::*;

    #[test]
    fn context_menu_flips_at_work_area_edges_and_keeps_logical_units() {
        let items = [
            MenuFlyoutItem::new(7, "A"),
            MenuFlyoutItem::Separator,
            MenuFlyoutItem::new(9, "B").disabled(),
        ];
        for dpi in [1., 1.25, 1.5, 2.] {
            let work = Bounds::new(
                point(px(-1920. / dpi), px(0.)),
                gpui::size(px(1920. / dpi), px(1040. / dpi)),
            );
            let corner = work.bottom_right() - point(px(1.), px(1.));
            let popup = menu_bounds(&items, corner, work);
            assert_eq!(popup.bottom_right(), corner);
            assert_eq!(popup.size, gpui::size(px(208.), px(75.)));
            assert_eq!(menu_bounds(&items, work.origin, work).origin, work.origin);
            assert_eq!(items[0].command(), Some(7));
            assert_eq!(items[1].command(), None);
            assert_eq!(items[2].command(), None);
        }
    }

    #[test]
    fn rows_skip_disabled_and_separators_and_only_menu_wraps() {
        let items = [
            MenuFlyoutItem::new(0, "A"),
            MenuFlyoutItem::Separator,
            MenuFlyoutItem::new(1, "B").disabled(),
            MenuFlyoutItem::new(2, "C"),
        ];
        assert_eq!(next_row(&items, Some(0), "down", false), Some(3));
        assert_eq!(next_row(&items, Some(3), "down", false), None);
        assert_eq!(next_row(&items, Some(3), "down", true), Some(0));
        assert_eq!(next_row(&items, Some(0), "up", true), Some(3));
        assert_eq!(next_row(&items, None, "end", false), Some(3));
        assert_eq!(next_row(&items, None, "home", false), Some(0));
        assert_eq!(next_row(&items[1..3], None, "down", true), None);
    }
}
