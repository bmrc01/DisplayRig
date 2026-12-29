//! Flat command menus and single-selection lists.
mod list_view;
mod menu_flyout;
pub use list_view::ListView;
pub use menu_flyout::MenuFlyout;
#[cfg(windows)]
pub use menu_flyout::StandaloneMenuHandle;

use crate::primitives::flyout_placement::{MenuPopupTransition, PlacementResult};
use gpui::{
    App, Bounds, FocusHandle, Pixels, ScrollHandle, SharedString, Window, point, px,
};
use std::{cell::RefCell, rc::Rc, time::Instant};

type Invoked = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// WinUI check glyph style for checkable `MenuFlyout` entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCheckKind {
    /// WinUI `ToggleMenuFlyoutItem` (`\u{e73e}` checkmark).
    Toggle,
    /// WinUI `RadioMenuFlyoutItem` (`\u{e915}` radio dot).
    Radio,
}

#[derive(Clone)]
pub enum MenuFlyoutItem {
    Command {
        id: usize,
        label: SharedString,
        enabled: bool,
        icon: Option<char>,
        check: Option<(MenuCheckKind, bool)>,
        accelerator: Option<SharedString>,
    },
    /// WinUI `MenuFlyoutSubItem`: cascading submenu opened on hover, click, or Right/Enter/Space.
    SubMenu {
        label: SharedString,
        enabled: bool,
        icon: Option<char>,
        items: Rc<Vec<MenuFlyoutItem>>,
    },
    Separator,
}

impl MenuFlyoutItem {
    pub fn new(id: usize, label: impl Into<SharedString>) -> Self {
        Self::Command {
            id,
            label: label.into(),
            enabled: true,
            icon: None,
            check: None,
            accelerator: None,
        }
    }

    /// WinUI `ToggleMenuFlyoutItem`.
    pub fn toggle(id: usize, label: impl Into<SharedString>, checked: bool) -> Self {
        Self::Command {
            id,
            label: label.into(),
            enabled: true,
            icon: None,
            check: Some((MenuCheckKind::Toggle, checked)),
            accelerator: None,
        }
    }

    /// WinUI `RadioMenuFlyoutItem`.
    pub fn radio(id: usize, label: impl Into<SharedString>, checked: bool) -> Self {
        Self::Command {
            id,
            label: label.into(),
            enabled: true,
            icon: None,
            check: Some((MenuCheckKind::Radio, checked)),
            accelerator: None,
        }
    }

    /// WinUI `MenuFlyoutSubItem`.
    pub fn sub_menu(
        label: impl Into<SharedString>,
        items: impl IntoIterator<Item = MenuFlyoutItem>,
    ) -> Self {
        Self::SubMenu {
            label: label.into(),
            enabled: true,
            icon: None,
            items: Rc::new(items.into_iter().collect()),
        }
    }

    /// WinUI `MenuFlyoutSeparator`.
    pub fn separator() -> Self {
        Self::Separator
    }

    pub fn disabled(mut self) -> Self {
        match &mut self {
            Self::Command { enabled, .. } | Self::SubMenu { enabled, .. } => *enabled = false,
            Self::Separator => {}
        }
        self
    }

    /// Leading 16 DIP Fluent icon glyph (WinUI `MenuFlyoutItem.Icon` / `MenuFlyoutSubItem.Icon`).
    pub fn icon(mut self, glyph: char) -> Self {
        match &mut self {
            Self::Command { icon, .. } | Self::SubMenu { icon, .. } => *icon = Some(glyph),
            Self::Separator => {}
        }
        self
    }

    /// Right-aligned keyboard shortcut hint (WinUI `KeyboardAcceleratorTextOverride`).
    pub fn accelerator(mut self, text: impl Into<SharedString>) -> Self {
        if let Self::Command { accelerator, .. } = &mut self {
            *accelerator = Some(text.into());
        }
        self
    }

    pub(crate) fn enabled(&self) -> bool {
        matches!(
            self,
            Self::Command { enabled: true, .. } | Self::SubMenu { enabled: true, .. }
        )
    }

    pub(crate) fn command(&self) -> Option<usize> {
        match self {
            Self::Command {
                id, enabled: true, ..
            } => Some(*id),
            _ => None,
        }
    }

    pub(crate) fn sub_menu_items(&self) -> Option<&Rc<Vec<MenuFlyoutItem>>> {
        match self {
            Self::SubMenu {
                items,
                enabled: true,
                ..
            } => Some(items),
            _ => None,
        }
    }

    pub(crate) fn is_sub_menu(&self) -> bool {
        matches!(self, Self::SubMenu { .. })
    }

    pub(crate) fn has_check(&self) -> bool {
        matches!(self, Self::Command { check: Some(_), .. })
    }

    pub(crate) fn icon_glyph(&self) -> Option<char> {
        match self {
            Self::Command { icon, .. } | Self::SubMenu { icon, .. } => *icon,
            Self::Separator => None,
        }
    }

    pub(crate) fn accelerator_text(&self) -> Option<&SharedString> {
        match self {
            Self::Command { accelerator, .. } => accelerator.as_ref(),
            Self::SubMenu { .. } | Self::Separator => None,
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

#[derive(Clone)]
struct InlineSubMenu {
    parent_row_index: usize,
    items: Rc<Vec<MenuFlyoutItem>>,
    cursor: Option<usize>,
    placement: PlacementResult,
    scroll: ScrollHandle,
}

struct RowsState {
    cursor: Option<usize>,
    external_selection: Option<usize>,
    scroll: ScrollHandle,
    trigger: FocusHandle,
    button_focus: FocusHandle,
    return_focus: Option<FocusHandle>,
    popup: FocusHandle,
    bounds: Option<Bounds<Pixels>>,
    button_bounds: Option<Bounds<Pixels>>,
    placement: Option<PlacementResult>,
    transition: Option<MenuPopupTransition>,
    sub_stack: Vec<InlineSubMenu>,
    open: bool,
    native_open: bool,
    native_dismissed_at: Option<Instant>,
    suppress_next_click: bool,
}

impl RowsState {
    fn new(cx: &mut App) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            cursor: None,
            external_selection: None,
            scroll: ScrollHandle::new(),
            trigger: cx.focus_handle().tab_stop(true),
            button_focus: cx.focus_handle().tab_stop(true),
            return_focus: None,
            popup: cx.focus_handle(),
            bounds: None,
            button_bounds: None,
            placement: None,
            transition: None,
            sub_stack: Vec::new(),
            open: false,
            native_open: false,
            native_dismissed_at: None,
            suppress_next_click: false,
        }))
    }

    fn is_expanded(&self) -> bool {
        self.native_open
            || (self.open
                && self
                    .transition
                    .as_ref()
                    .is_none_or(|transition| !transition.is_closing()))
    }

    fn show(
        &mut self,
        cursor: Option<usize>,
        placement: PlacementResult,
        return_focus: FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.open = true;
        self.cursor = cursor;
        self.sub_stack.clear();
        self.return_focus = Some(return_focus);
        self.placement = Some(placement);
        self.transition = Some(MenuPopupTransition::opening(
            placement.open_direction(),
            Instant::now(),
            cx.reduce_motion(),
        ));
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.popup.focus(window, cx);
        window.refresh();
    }

    fn close(&mut self, window: &mut Window, cx: &mut App, restore: bool) {
        self.cursor = None;
        self.sub_stack.clear();
        if restore {
            let target = self
                .return_focus
                .take()
                .unwrap_or_else(|| self.trigger.clone());
            target.focus(window, cx);
        } else {
            self.return_focus = None;
        }
        let reduced = cx.reduce_motion();
        if reduced {
            self.open = false;
            self.placement = None;
            self.transition = None;
        } else if let Some(transition) = &mut self.transition {
            if !transition.is_closing() {
                transition.begin_close(Instant::now(), false);
            }
        } else {
            self.open = false;
            self.placement = None;
        }
        window.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::menu_flyout::menu_bounds_at_point;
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
            let popup = menu_bounds_at_point(&items, &Default::default(), corner, work, None);
            assert_eq!(popup.bounds.bottom_right(), corner);
            assert_eq!(popup.bounds.size, gpui::size(px(96.), px(75.)));
            assert_eq!(
                menu_bounds_at_point(&items, &Default::default(), work.origin, work, None)
                    .bounds
                    .origin,
                work.origin
            );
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
