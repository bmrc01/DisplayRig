mod flyout;
mod frame;
mod item_header;
mod item_presenter;
mod item_separator;
mod motion;
mod scroll_host;
mod settings_icon;
mod split_view;
mod theme;
mod top;

pub use frame::NavigationFrame;
pub use item_header::NavigationViewItemHeader;
pub use item_separator::{NavigationViewItemSeparator, NavigationViewItemSeparatorOrientation};
pub use settings_icon::SettingsIcon;
pub use theme::NavigationTheme;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{AnyElement, App, FocusHandle, Role, SharedString, Window, div, prelude::*, px};

use self::flyout::{FlyoutAction, FlyoutRow, NavigationFlyout};
use self::item_presenter::{ItemBrushes, Navigate, NavigationViewItemPresenter};
use self::motion::{Motion, RowAnchor, grouped_indicator_frame, indicator_frame};
use self::scroll_host::{partition, scroll_host};
use self::split_view::{Dismiss, SplitView};
use self::top::{TopEntry, TopNavigation};
use crate::generated::navigation_tokens::{COMPACT_PANE_WIDTH, OPEN_PANE_WIDTH};
use crate::primitives::vertical_scroll_bar::VerticalScrollBar;

use gpui::{Bounds, ContentMask, ScrollHandle, canvas, fill, point, size};

/// Lateral adaptive modes and an explicit horizontal top navigation row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaneDisplayMode {
    /// Choose a lateral layout based on window width.
    #[default]
    Auto,
    Left,
    LeftCompact,
    LeftMinimal,
    Top,
}

fn normalized_open_pane_length(length: f32) -> f32 {
    if length.is_finite() {
        length.max(COMPACT_PANE_WIDTH)
    } else {
        OPEN_PANE_WIDTH
    }
}

impl PaneDisplayMode {
    fn resolve(self, width: f32) -> Self {
        match self {
            Self::Auto => crate::generated::navigation_tokens::auto_mode(width),
            mode => mode,
        }
    }
}

/// State for a host that supplies its own toggle button in Auto mode.
///
/// Resize-driven closes do not count as a manual close. Call update_size when
/// the NavigationView's available size changes, then pass is_open to pane_open.
#[derive(Default)]
pub struct NavigationPaneState {
    size: Option<(f32, f32)>,
    mode: PaneDisplayMode,
    open: bool,
    manually_closed: bool,
}

impl NavigationPaneState {
    pub fn update_size(&mut self, width: f32, height: f32) {
        self.update_layout(PaneDisplayMode::Auto, width, height);
    }

    fn update_layout(&mut self, requested: PaneDisplayMode, width: f32, height: f32) {
        let next = requested.resolve(width);
        if self.size == Some((width, height)) && self.mode == next {
            return;
        }
        match next {
            PaneDisplayMode::Left if !self.manually_closed => self.open = true,
            PaneDisplayMode::LeftMinimal => self.open = false,
            PaneDisplayMode::LeftCompact
                if self.size.is_none() || self.mode == PaneDisplayMode::Left =>
            {
                self.open = false;
            }
            _ => {}
        }
        self.mode = next;
        self.size = Some((width, height));
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.manually_closed = !self.open;
    }

    pub fn content_inset(&self) -> f32 {
        self.content_inset_with_open_pane_length(OPEN_PANE_WIDTH)
    }

    /// Horizontal content inset when the host overrides OpenPaneLength.
    pub fn content_inset_with_open_pane_length(&self, length: f32) -> f32 {
        match self.mode {
            PaneDisplayMode::Left if self.open => normalized_open_pane_length(length),
            PaneDisplayMode::LeftMinimal => 0.,
            _ => COMPACT_PANE_WIDTH,
        }
    }

    pub fn dismiss_overlay(&mut self) -> bool {
        if self.open && self.mode != PaneDisplayMode::Left {
            self.dismiss();
            true
        } else {
            false
        }
    }

    pub fn dismiss(&mut self) {
        self.open = false;
    }
}

#[cfg(test)]
mod adaptive_tests {
    use super::*;
    use crate::generated::navigation_tokens::{COMPACT_THRESHOLD, EXPANDED_THRESHOLD};

    #[test]
    fn local_pane_toggles_in_fixed_modes_and_remains_manual_on_resize() {
        let mut pane = NavigationPaneState::default();
        pane.update_layout(PaneDisplayMode::Left, 460., 400.);
        assert!(pane.is_open());
        pane.toggle();
        pane.update_layout(PaneDisplayMode::Left, 450., 400.);
        assert!(!pane.is_open());
        assert_eq!(pane.content_inset(), COMPACT_PANE_WIDTH);
        pane.toggle();
        assert!(pane.is_open());

        pane.update_size(630., 400.);
        assert!(!pane.is_open());
        assert_eq!(pane.content_inset(), 0.);
        pane.toggle();
        assert!(pane.is_open());
        assert!(pane.dismiss_overlay());
        assert!(!pane.is_open());

        pane.update_size(800., 400.);
        assert!(!pane.is_open());
        assert_eq!(pane.content_inset(), COMPACT_PANE_WIDTH);
        pane.update_size(1010., 400.);
        assert!(pane.is_open());
    }

    #[test]
    fn runs_imported_winui_pane_scenarios() {
        use crate::generated::navigation_cases::{CASES, Step};
        for &(name, steps) in CASES {
            let mut pane = NavigationPaneState::default();
            for (index, step) in steps.iter().copied().enumerate() {
                match step {
                    Step::ResizeNarrow => pane.update_size(COMPACT_THRESHOLD - 1., 600.),
                    Step::ResizeMedium => pane.update_size(EXPANDED_THRESHOLD - 1., 600.),
                    Step::ResizeWide => pane.update_size(EXPANDED_THRESHOLD, 600.),
                    Step::Toggle => pane.toggle(),
                    Step::AssertOpen(expected) => {
                        assert_eq!(pane.is_open(), expected, "{name}, step {index}");
                    }
                    Step::AssertMinimal => {
                        assert_eq!(
                            pane.mode,
                            PaneDisplayMode::LeftMinimal,
                            "{name}, step {index}"
                        );
                    }
                    Step::AssertCompact => {
                        assert_eq!(
                            pane.mode,
                            PaneDisplayMode::LeftCompact,
                            "{name}, step {index}"
                        );
                    }
                    Step::AssertExpanded => {
                        assert_eq!(pane.mode, PaneDisplayMode::Left, "{name}, step {index}");
                    }
                }
            }
        }
    }

    #[test]
    fn adaptive_display_mode_uses_winui_thresholds_and_unmeasured_default() {
        let resolve = |width| PaneDisplayMode::Auto.resolve(width);
        assert_eq!(resolve(0.), PaneDisplayMode::LeftCompact);
        assert_eq!(
            resolve(COMPACT_THRESHOLD - 0.5),
            PaneDisplayMode::LeftMinimal
        );
        assert_eq!(resolve(COMPACT_THRESHOLD), PaneDisplayMode::LeftCompact);
        assert_eq!(
            resolve(EXPANDED_THRESHOLD - 0.5),
            PaneDisplayMode::LeftCompact
        );
        assert_eq!(resolve(EXPANDED_THRESHOLD), PaneDisplayMode::Left);
    }

    #[test]
    fn resize_crossing_thresholds_closes_and_reopens() {
        let mut pane = NavigationPaneState::default();
        pane.update_size(EXPANDED_THRESHOLD, 600.);
        assert!(pane.is_open());
        pane.update_size(EXPANDED_THRESHOLD - 1., 600.);
        assert!(!pane.is_open());
        pane.toggle();
        pane.update_size(COMPACT_THRESHOLD, 600.);
        assert!(pane.is_open());
        pane.update_size(COMPACT_THRESHOLD - 1., 600.);
        assert!(!pane.is_open());
        pane.toggle();
        pane.update_size(COMPACT_THRESHOLD - 1., 600.);
        assert!(pane.is_open());
        pane.update_size(COMPACT_THRESHOLD - 1., 590.);
        assert!(!pane.is_open());
        pane.update_size(EXPANDED_THRESHOLD, 590.);
        assert!(pane.is_open());
    }

    #[test]
    fn only_explicit_close_sticks_when_expanding_again() {
        let mut pane = NavigationPaneState::default();
        pane.update_size(1200., 600.);
        pane.toggle();
        assert!(!pane.is_open());
        pane.update_size(900., 600.);
        pane.update_size(1200., 600.);
        assert!(!pane.is_open());
        pane.toggle();
        pane.update_size(900., 600.);
        pane.toggle();
        pane.dismiss();
        pane.update_size(1200., 600.);
        assert!(pane.is_open());
    }
}

pub struct NavigationViewItem<Id> {
    id: Id,
    label: SharedString,
    icon: Option<AnyElement>,
    children: Vec<Self>,
    expanded: bool,
    branch: bool,
    depth: usize,
    hidden_selection: bool,
}

impl<Id> NavigationViewItem<Id> {
    pub fn new(id: Id, label: impl Into<SharedString>) -> Self {
        Self {
            id,
            label: label.into(),
            icon: None,
            children: Vec::new(),
            expanded: false,
            branch: false,
            depth: 0,
            hidden_selection: false,
        }
    }

    pub fn icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(icon.into_any_element());
        self
    }
}

impl<Id> NavigationViewItem<Id> {
    pub fn children(mut self, children: impl IntoIterator<Item = Self>) -> Self {
        self.children.extend(children);
        self
    }

    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

fn has_selection<Id: Eq>(item: &NavigationViewItem<Id>, selected: Option<&Id>) -> bool {
    selected == Some(&item.id)
        || item
            .children
            .iter()
            .any(|child| has_selection(child, selected))
}

fn flatten<Id: Eq>(
    entries: Vec<NavigationViewEntry<Id>>,
    inline: bool,
    selected: Option<&Id>,
) -> Vec<NavigationViewEntry<Id>> {
    fn add<Id: Eq>(
        mut item: NavigationViewItem<Id>,
        depth: usize,
        inline: bool,
        selected: Option<&Id>,
        result: &mut Vec<NavigationViewEntry<Id>>,
    ) {
        item.depth = depth;
        item.branch = !item.children.is_empty();
        let show_children = inline && item.expanded;
        item.hidden_selection = !show_children
            && item
                .children
                .iter()
                .any(|child| has_selection(child, selected));
        let children = if inline {
            std::mem::take(&mut item.children)
        } else {
            Vec::new()
        };
        result.push(NavigationViewEntry::Item(item));
        if show_children {
            for child in children {
                add(child, depth + 1, inline, selected, result);
            }
        }
    }
    let mut output = Vec::new();
    for entry in entries {
        match entry {
            NavigationViewEntry::Item(item) => add(item, 0, inline, selected, &mut output),
            other => output.push(other),
        }
    }
    output
}

/// One entry in a navigation group. Only items can receive keyboard focus.
pub enum NavigationViewEntry<Id> {
    Item(NavigationViewItem<Id>),
    Header {
        id: SharedString,
        label: SharedString,
    },
    Separator,
}

impl<Id> NavigationViewEntry<Id> {
    pub fn header(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::Header {
            id: id.into(),
            label: label.into(),
        }
    }

    fn item(&self) -> Option<&NavigationViewItem<Id>> {
        if let Self::Item(item) = self {
            Some(item)
        } else {
            None
        }
    }

    fn height(&self, expanded: bool) -> f32 {
        match self {
            Self::Item(_) => 40.,
            Self::Header { .. } if expanded => 40.,
            Self::Header { .. } => 0.,
            Self::Separator => 8.,
        }
    }
}

impl<Id> From<NavigationViewItem<Id>> for NavigationViewEntry<Id> {
    fn from(item: NavigationViewItem<Id>) -> Self {
        Self::Item(item)
    }
}

type OnItemInvoked<Id> = Rc<dyn Fn(Id, &mut Window, &mut App)>;
type OnExpansionChanged<Id> = Rc<dyn Fn(Id, bool, &mut Window, &mut App)>;
type OnPaneToggle = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Controlled selection: the caller owns the route and updates the selected item.
#[derive(IntoElement)]
pub struct NavigationView<Id: Clone + Eq + 'static> {
    id: SharedString,
    items: Vec<NavigationViewEntry<Id>>,
    footer: Vec<NavigationViewEntry<Id>>,
    selected: Option<Id>,
    content: AnyElement,
    theme: NavigationTheme,
    item_brushes: Option<ItemBrushes>,
    mode: PaneDisplayMode,
    open: Option<bool>,
    open_pane_length: f32,
    on_item_invoked: Option<OnItemInvoked<Id>>,
    on_expansion_changed: Option<OnExpansionChanged<Id>>,
    on_pane_toggle: Option<OnPaneToggle>,
    pane_toggle_icon: Option<AnyElement>,
    pane_toggle_visible: bool,
}

impl<Id: Clone + Eq + 'static> NavigationView<Id> {
    pub fn new(id: impl Into<SharedString>, content: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            items: Vec::new(),
            footer: Vec::new(),
            selected: None,
            content: content.into_any_element(),
            theme: NavigationTheme::dark(),
            item_brushes: None,
            mode: PaneDisplayMode::Auto,
            open: None,
            open_pane_length: OPEN_PANE_WIDTH,
            on_item_invoked: None,
            on_expansion_changed: None,
            on_pane_toggle: None,
            pane_toggle_icon: None,
            pane_toggle_visible: true,
        }
    }

    pub fn menu_items(mut self, items: impl IntoIterator<Item = NavigationViewItem<Id>>) -> Self {
        self.items
            .extend(items.into_iter().map(NavigationViewEntry::Item));
        self
    }

    pub fn footer_menu_items(
        mut self,
        items: impl IntoIterator<Item = NavigationViewItem<Id>>,
    ) -> Self {
        self.footer
            .extend(items.into_iter().map(NavigationViewEntry::Item));
        self
    }

    pub fn menu_entries(
        mut self,
        entries: impl IntoIterator<Item = NavigationViewEntry<Id>>,
    ) -> Self {
        self.items.extend(entries);
        self
    }

    pub fn footer_entries(
        mut self,
        entries: impl IntoIterator<Item = NavigationViewEntry<Id>>,
    ) -> Self {
        self.footer.extend(entries);
        self
    }

    pub fn selected(mut self, selected: Option<Id>) -> Self {
        self.selected = selected;
        self
    }

    pub fn theme(mut self, theme: NavigationTheme) -> Self {
        self.theme = theme;
        self
    }

    /// Use the matching WinUI brushes for navigation item interaction states.
    pub fn fluent_item_colors(mut self, light: bool) -> Self {
        self.item_brushes = Some(ItemBrushes::fluent(light));
        self
    }

    pub fn display_mode(mut self, mode: PaneDisplayMode) -> Self {
        self.mode = mode;
        self
    }

    /// Width in logical pixels of an opened left pane; the default follows WinUI.
    pub fn open_pane_length(mut self, length: f32) -> Self {
        self.open_pane_length = normalized_open_pane_length(length);
        self
    }

    pub fn pane_open(mut self, open: Option<bool>) -> Self {
        self.open = open;
        self
    }

    pub fn on_item_invoked(
        mut self,
        callback: impl Fn(Id, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_item_invoked = Some(Rc::new(callback));
        self
    }

    pub fn on_item_expansion_changed(
        mut self,
        callback: impl Fn(Id, bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_expansion_changed = Some(Rc::new(callback));
        self
    }

    /// Replace the default menu glyph without depending on an icon set.
    pub fn is_pane_toggle_button_visible(mut self, visible: bool) -> Self {
        self.pane_toggle_visible = visible;
        self
    }

    pub fn pane_toggle_icon(mut self, icon: impl IntoElement) -> Self {
        self.pane_toggle_icon = Some(icon.into_any_element());
        self
    }

    pub fn on_pane_toggle(
        mut self,
        callback: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_pane_toggle = Some(Rc::new(callback));
        self
    }
}

fn row<Id: Clone + Eq + 'static>(
    index: usize,
    group: &'static str,
    item: NavigationViewItem<Id>,
    selected: bool,
    open: bool,
    brushes: ItemBrushes,
    handler: Option<OnItemInvoked<Id>>,
    focus: FocusHandle,
    navigate: Option<Navigate>,
    expand: Option<OnExpansionChanged<Id>>,
) -> impl IntoElement {
    let NavigationViewItem {
        id,
        label,
        icon,
        branch,
        expanded,
        depth,
        ..
    } = item;
    let toggle: Option<Box<dyn Fn(&mut Window, &mut App)>> = if open && branch {
        expand.map(|callback| {
            let id = id.clone();
            let toggle: Box<dyn Fn(&mut Window, &mut App)> =
                Box::new(move |window, cx| callback(id.clone(), !expanded, window, cx));
            toggle
        })
    } else {
        None
    };
    let toggle: Option<Rc<dyn Fn(&mut Window, &mut App)>> = toggle.map(Rc::from);
    let row_toggle = toggle.clone();
    NavigationViewItemPresenter {
        id: (group, index).into(),
        label,
        icon,
        selected,
        labels_visible: open,
        brushes,
        focus,
        navigate,
        depth,
        disclosure: (open && branch).then_some(expanded),
        toggle,
        invoked: (handler.is_some() || row_toggle.is_some()).then(|| {
            let call: Box<dyn Fn(&mut Window, &mut App)> = Box::new(move |window, cx| {
                if let Some(handler) = &handler {
                    handler(id.clone(), window, cx);
                }
                if let Some(toggle) = &row_toggle {
                    toggle(window, cx);
                }
            });
            call
        }),
    }
}

impl<Id: Clone + Eq + 'static> RenderOnce for NavigationView<Id> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            items,
            footer,
            selected,
            content,
            theme,
            item_brushes,
            mode,
            open,
            open_pane_length,
            on_item_invoked,
            on_expansion_changed,
            on_pane_toggle,
            pane_toggle_icon,
            pane_toggle_visible,
        } = self;
        if mode == PaneDisplayMode::Top {
            let convert = |entries: Vec<NavigationViewEntry<Id>>| {
                entries
                    .into_iter()
                    .map(|entry| match entry {
                        NavigationViewEntry::Item(item) => TopEntry::Item {
                            id: item.id,
                            label: item.label,
                            icon: item.icon,
                            children: item.children,
                        },
                        NavigationViewEntry::Header { id, label } => TopEntry::Header { id, label },
                        NavigationViewEntry::Separator => TopEntry::Separator,
                    })
                    .collect()
            };
            return TopNavigation {
                id,
                menu: convert(items),
                footer: convert(footer),
                selected,
                content,
                theme,
                invoke: on_item_invoked,
            }
            .render(window, cx)
            .into_any_element();
        }
        let local = window.use_keyed_state(
            (gpui::ElementId::from(id.clone()), "local-pane"),
            cx,
            |_, _| {
                (
                    Rc::new(Cell::new(None)),
                    Rc::new(RefCell::new(NavigationPaneState::default())),
                )
            },
        );
        let (measured_width, local_pane) = local.read(cx).clone();
        let viewport = measured_width
            .get()
            .unwrap_or_else(|| f32::from(window.viewport_size().width));
        if open.is_none() {
            local_pane.borrow_mut().update_layout(mode, viewport, 0.);
        }
        let mode = mode.resolve(viewport);
        let controlled = open.is_some();
        let open = open.unwrap_or_else(|| local_pane.borrow().is_open());
        let overlay_dismiss = if controlled {
            on_pane_toggle.clone()
        } else {
            let pane = local_pane.clone();
            let callback = on_pane_toggle.clone();
            let dismiss: OnPaneToggle = Rc::new(move |_, window, cx| {
                pane.borrow_mut().dismiss();
                if let Some(callback) = &callback {
                    callback(false, window, cx);
                }
                window.refresh();
            });
            Some(dismiss)
        };
        let on_pane_toggle = if controlled {
            on_pane_toggle
        } else {
            let callback = on_pane_toggle;
            let handler: OnPaneToggle = Rc::new(move |open, window, cx| {
                let mut pane = local_pane.borrow_mut();
                if pane.is_open() != open {
                    pane.toggle();
                }
                drop(pane);
                if let Some(callback) = &callback {
                    callback(open, window, cx);
                }
                window.refresh();
            });
            Some(handler)
        };
        let collapsed = if mode == PaneDisplayMode::LeftMinimal {
            0.
        } else {
            COMPACT_PANE_WIDTH
        };
        let target_width = if open {
            viewport.min(open_pane_length)
        } else {
            collapsed
        };
        let items = flatten(items, open, selected.as_ref());
        let footer = flatten(footer, open, selected.as_ref());
        let anchor = items
            .iter()
            .position(|entry| {
                entry.item().is_some_and(|item| {
                    selected.as_ref() == Some(&item.id) || item.hidden_selection
                })
            })
            .map(RowAnchor::Menu)
            .or_else(|| {
                footer
                    .iter()
                    .position(|entry| {
                        entry.item().is_some_and(|item| {
                            selected.as_ref() == Some(&item.id) || item.hidden_selection
                        })
                    })
                    .map(RowAnchor::Footer)
            });
        let focusable_positions = |entries: &[NavigationViewEntry<Id>]| {
            entries
                .iter()
                .enumerate()
                .filter_map(|(i, entry)| entry.item().map(|_| i))
                .collect::<Vec<_>>()
        };
        let menu_positions = Rc::new(focusable_positions(&items));
        let footer_positions = Rc::new(focusable_positions(&footer));
        let menu_count = menu_positions.len();
        let footer_count = footer_positions.len();
        let menu_height: f32 = items.iter().map(|entry| entry.height(open)).sum();
        let footer_demand: f32 = footer.iter().map(|entry| entry.height(open)).sum();
        let container = window.use_keyed_state(
            (gpui::ElementId::from(id.clone()), "navigation-scroll"),
            cx,
            |_, _| {
                (
                    ScrollHandle::new(),
                    ScrollHandle::new(),
                    Rc::new(Cell::new(None::<f32>)),
                )
            },
        );
        let (menu_scroll, footer_scroll, pane_height) = container.read(cx).clone();
        let toggle_height = if pane_toggle_visible { 40. } else { 0. };
        let available = pane_height
            .get()
            .unwrap_or_else(|| f32::from(window.viewport_size().height))
            - 6.
            - toggle_height;
        let (_, _, overflow) = partition(available, menu_height, footer_demand);
        let (_, footer_height, _) = partition(
            available - if overflow { 10. } else { 0. },
            menu_height,
            footer_demand,
        );
        let structure_state = window.use_keyed_state(
            (
                gpui::ElementId::from(id.clone()),
                "navigation-visible-items",
            ),
            cx,
            |_, _| RefCell::new(Vec::<(bool, Id)>::new()),
        );
        let structure: Vec<_> = items
            .iter()
            .filter_map(NavigationViewEntry::item)
            .map(|item| (true, item.id.clone()))
            .chain(
                footer
                    .iter()
                    .filter_map(NavigationViewEntry::item)
                    .map(|item| (false, item.id.clone())),
            )
            .collect();
        let structure_changed = {
            let mut old = structure_state.read(cx).borrow_mut();
            let changed = *old != structure;
            *old = structure;
            changed
        };
        let state = window.use_keyed_state(id.clone(), cx, |_, _| RefCell::new(Motion::default()));
        let (width, moving, indicator) = {
            let mut state = state.read(cx).borrow_mut();
            let now = std::time::Instant::now();
            let reduced = cx.reduce_motion();
            let (width, moving) = state.pane(target_width, now, reduced);
            (
                width,
                moving,
                state.indicator(anchor, now, reduced || structure_changed),
            )
        };
        if moving || indicator.is_some_and(|(_, _, progress)| progress < 1.) {
            window.request_animation_frame();
        }
        let show_rows = width > 0.;
        let show_labels = width > 52.;
        let brushes = item_brushes
            .unwrap_or_else(|| ItemBrushes::custom(theme.text, theme.hover, theme.selected));
        let focus_state = window.use_keyed_state(
            (gpui::ElementId::from(id.clone()), "navigation-focus"),
            cx,
            |_, _| RefCell::new(Vec::<(Id, FocusHandle)>::new()),
        );
        let handles = {
            let mut state = focus_state.read(cx).borrow_mut();
            state.retain(|(key, _)| {
                items
                    .iter()
                    .chain(&footer)
                    .filter_map(NavigationViewEntry::item)
                    .any(|item| &item.id == key)
            });
            Rc::new(
                items
                    .iter()
                    .chain(&footer)
                    .filter_map(NavigationViewEntry::item)
                    .map(|item| {
                        if let Some((_, handle)) = state.iter().find(|(key, _)| *key == item.id) {
                            handle.clone()
                        } else {
                            let handle = cx.focus_handle().tab_stop(true);
                            state.push((item.id.clone(), handle.clone()));
                            handle
                        }
                    })
                    .collect::<Vec<_>>(),
            )
        };
        let flyout_state = window.use_keyed_state(
            (gpui::ElementId::from(id.clone()), "compact-children"),
            cx,
            |_, cx| (Rc::new(RefCell::new(None::<Id>)), cx.focus_handle()),
        );
        let (flyout_active, flyout_focus) = flyout_state.read(cx).clone();
        let compact = !open && mode == PaneDisplayMode::LeftCompact;
        if !compact {
            flyout_active.borrow_mut().take();
        }
        let flyout = RefCell::new(None);
        let render_items = |items: Vec<NavigationViewEntry<Id>>, group| {
            items
                .into_iter()
                .enumerate()
                .map(|(i, entry)| {
                    let light = theme.pane.r > 0.5;
                    let mut item = match entry {
                        NavigationViewEntry::Item(item) => item,
                        NavigationViewEntry::Header { id, label } => {
                            let scoped = SharedString::from(format!("{group}:{id}"));
                            return NavigationViewItemHeader::new(scoped, label)
                                .light_theme(light)
                                .expanded(open)
                                .into_any_element();
                        }
                        NavigationViewEntry::Separator => {
                            return NavigationViewItemSeparator::new()
                                .light_theme(light)
                                .into_any_element();
                        }
                    };
                    let is_selected = selected.as_ref() == Some(&item.id) || item.hidden_selection;
                    let is_menu = group == "main";
                    let positions = if is_menu {
                        &menu_positions
                    } else {
                        &footer_positions
                    };
                    let index = positions.binary_search(&i).expect("focusable entry index");
                    let absolute = if is_menu { index } else { menu_count + index };
                    let start = if is_menu { 0 } else { menu_count };
                    let end = if is_menu {
                        menu_count
                    } else {
                        menu_count + footer_count
                    };
                    let keys: Option<Navigate> = on_item_invoked.as_ref().map(|_| {
                        let handles = handles.clone();
                        let menu_positions = menu_positions.clone();
                        let footer_positions = footer_positions.clone();
                        let menu_scroll = menu_scroll.clone();
                        let footer_scroll = footer_scroll.clone();
                        let handler: Navigate = Box::new(move |event, window, cx| {
                            let mods = event.keystroke.modifiers;
                            if mods.control || mods.alt || mods.platform {
                                return;
                            }
                            let target = match event.keystroke.key.as_str() {
                                "up" => absolute.checked_sub(1),
                                "down" => Some(absolute + 1),
                                "home" => Some(start),
                                "end" => end.checked_sub(1),
                                _ => return,
                            };
                            let Some((target, focus)) =
                                target.and_then(|i| handles.get(i).map(|h| (i, h)))
                            else {
                                return;
                            };
                            if target < menu_count {
                                menu_scroll.scroll_to_item(menu_positions[target]);
                            } else {
                                footer_scroll.scroll_to_item(footer_positions[target - menu_count]);
                            }
                            focus.focus(window, cx);
                            window.refresh();
                            cx.stop_propagation();
                        });
                        handler
                    });
                    let focus = handles[absolute].clone();
                    let mut invoked = on_item_invoked.clone();
                    if compact && item.branch {
                        let active = flyout_active.clone();
                        let popup_focus = flyout_focus.clone();
                        let return_focus = focus.clone();
                        let select_parent = invoked.clone();
                        invoked =
                            Some(Rc::new(move |id: Id, window: &mut Window, cx: &mut App| {
                                let is_open = active.borrow().as_ref() == Some(&id);
                                if is_open {
                                    active.borrow_mut().take();
                                    return_focus.focus(window, cx);
                                } else {
                                    if let Some(invoke) = &select_parent {
                                        invoke(id.clone(), window, cx);
                                    }
                                    *active.borrow_mut() = Some(id);
                                    popup_focus.focus(window, cx);
                                }
                                window.refresh();
                            }));
                        if flyout_active.borrow().as_ref() == Some(&item.id) {
                            let host = if is_menu {
                                &menu_scroll
                            } else {
                                &footer_scroll
                            };
                            if let Some(anchor) = host.bounds_for_item(i) {
                                let viewport = host.bounds();
                                let position =
                                    point(viewport.right(), anchor.origin.y + host.offset().y);
                                let active = flyout_active.clone();
                                let return_focus = focus.clone();
                                let dismiss: FlyoutAction = Rc::new(move |window, cx| {
                                    active.borrow_mut().take();
                                    return_focus.focus(window, cx);
                                    window.refresh();
                                });
                                let rows = std::mem::take(&mut item.children)
                                    .into_iter()
                                    .map(|child| {
                                        let id = child.id;
                                        let selected = selected.as_ref() == Some(&id);
                                        let choose = on_item_invoked.clone();
                                        let close = dismiss.clone();
                                        FlyoutRow {
                                            label: child.label,
                                            selected,
                                            invoke: Rc::new(move |window, cx| {
                                                if let Some(choose) = &choose {
                                                    choose(id.clone(), window, cx);
                                                }
                                                close(window, cx);
                                            }),
                                        }
                                    })
                                    .collect();
                                let trigger =
                                    Bounds::new(point(anchor.origin.x, position.y), anchor.size);
                                *flyout.borrow_mut() = Some(NavigationFlyout {
                                    position,
                                    trigger,
                                    rows,
                                    dismiss,
                                    light,
                                    focus: flyout_focus.clone(),
                                    align_right: false,
                                });
                            }
                        }
                    }
                    row(
                        i,
                        group,
                        item,
                        is_selected,
                        show_labels,
                        brushes,
                        invoked,
                        focus,
                        keys,
                        on_expansion_changed.clone(),
                    )
                    .into_any_element()
                })
                .collect::<Vec<_>>()
        };
        let dismiss = if open && mode != PaneDisplayMode::Left {
            overlay_dismiss.map(|handler| {
                let dismiss: Dismiss = Box::new(move |window, cx| handler(false, window, cx));
                dismiss
            })
        } else {
            None
        };
        let toggle = div()
            .id("toggle-pane")
            .role(Role::Button)
            .aria_label(if open {
                rust_i18n::t!("collapse_navigation").into_owned()
            } else {
                rust_i18n::t!("expand_navigation").into_owned()
            })
            .h(px(36.))
            .w(px(40.))
            .my(px(2.))
            .mx(px(4.))
            .flex_shrink_0()
            .flex()
            .justify_center()
            .items_center()
            .rounded(px(4.))
            .hover(move |el| el.bg(theme.hover))
            .child(pane_toggle_icon.unwrap_or_else(|| {
                if cfg!(windows) {
                    div()
                        .font_family("Segoe Fluent Icons")
                        .text_size(px(16.))
                        .child("\u{e700}")
                        .into_any_element()
                } else {
                    div().child("\u{2630}").into_any_element()
                }
            }))
            .when_some(on_pane_toggle, |el, handler| {
                el.tab_stop(true)
                    .on_click(move |_, window, cx| handler(!open, window, cx))
            });
        let overlay = mode != PaneDisplayMode::Left;
        let has_minimal_toggle = pane_toggle_visible && mode == PaneDisplayMode::LeftMinimal;
        let (pane_toggle, minimal_toggle) = if pane_toggle_visible && show_rows {
            (Some(toggle), None)
        } else if has_minimal_toggle {
            (None, Some(toggle))
        } else {
            (None, None)
        };
        let pane = div()
            .id("navigation-pane")
            .role(Role::Navigation)
            .relative()
            .w_full()
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            // Cover the underlying page while the pane slides over it.
            .bg(if overlay && width > collapsed {
                theme.pane.alpha(1.)
            } else {
                theme.pane
            })
            .py(px(3.))
            .flex()
            .flex_col()
            .children(pane_toggle)
            .when(show_rows, |el| {
                el.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(
                            scroll_host("menu-scroll", &menu_scroll)
                                .h_full()
                                .children(render_items(items, "main")),
                        )
                        .child(VerticalScrollBar::new(
                            "nav-menu-bar",
                            &menu_scroll,
                            theme.pane.r > 0.5,
                        )),
                )
                .when(overflow, |el| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .pb(px(2.))
                            .child(if theme.pane.r > 0.5 {
                                NavigationViewItemSeparator::new().light_theme(true)
                            } else {
                                NavigationViewItemSeparator::new()
                            }),
                    )
                })
                .child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .h(px(footer_height.min(footer_demand)))
                        .child(
                            scroll_host("footer-scroll", &footer_scroll)
                                .h_full()
                                .children(render_items(footer, "footer")),
                        )
                        .child(VerticalScrollBar::new(
                            "nav-footer-bar",
                            &footer_scroll,
                            theme.pane.r > 0.5,
                        )),
                )
                .child(
                    canvas(
                        move |bounds, window, _| {
                            let measured = f32::from(bounds.size.height);
                            if pane_height.replace(Some(measured)) != Some(measured) {
                                window.request_animation_frame();
                            }
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
                .when_some(indicator, |el, (from, to, progress)| {
                    let menu_scroll = menu_scroll.clone();
                    let footer_scroll = footer_scroll.clone();
                    el.child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, _| {
                                let group = |row| match row {
                                    RowAnchor::Menu(index) => (&menu_scroll, index),
                                    RowAnchor::Footer(index) => (&footer_scroll, index),
                                };
                                let offset = |row| {
                                    let (host, index) = group(row);
                                    let item = host.bounds_for_item(index)?;
                                    Some(
                                        f32::from(
                                            item.origin.y + host.offset().y - bounds.origin.y,
                                        ) + 10.,
                                    )
                                };
                                let (Some(from_y), Some(to_y)) = (offset(from), offset(to)) else {
                                    return;
                                };
                                let draw =
                                    |(top, height): (f32, f32), owner, window: &mut Window| {
                                        if height <= 0. {
                                            return;
                                        }
                                        let clip = group(owner).0.bounds();
                                        let rect = Bounds::new(
                                            point(
                                                bounds.origin.x + px(4.),
                                                bounds.origin.y + px(top),
                                            ),
                                            size(px(3.), px(height)),
                                        );
                                        window.with_content_mask(
                                            Some(ContentMask { bounds: clip }),
                                            |window| {
                                                window.paint_quad(
                                                    fill(rect, theme.accent)
                                                        .corner_radii(px(2_f32.min(height / 2.))),
                                                );
                                            },
                                        );
                                    };
                                if from.same_group(to) {
                                    draw(indicator_frame(from_y, to_y, progress), to, window);
                                } else {
                                    let [outgoing, incoming] =
                                        grouped_indicator_frame(from_y, to_y, progress);
                                    draw(outgoing, from, window);
                                    draw(incoming, to, window);
                                }
                            },
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                })
            });
        let surface = div()
            .size_full()
            .overflow_hidden()
            .bg(theme.content)
            .border_t_1()
            .border_color(theme.content_border)
            .when(mode != PaneDisplayMode::LeftMinimal, |el| {
                el.rounded_tl(px(8.)).border_l_1()
            })
            .when(has_minimal_toggle, |el| el.pt(px(40.)))
            .child(content);
        div()
            .id(id)
            .relative()
            .size_full()
            .bg(theme.pane)
            .text_color(theme.text)
            .when(cfg!(target_os = "windows"), |el| {
                el.font_family("Segoe UI Variable Text")
            })
            .child(
                canvas(
                    move |bounds, window, _| {
                        let width = f32::from(bounds.size.width);
                        if measured_width.replace(Some(width)) != Some(width) {
                            window.request_animation_frame();
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .left_0()
                .top_0()
                .size_full(),
            )
            .child(SplitView {
                pane: pane.into_any_element(),
                content: surface.into_any_element(),
                overlay,
                compact_width: collapsed,
                pane_width: width,
                dismiss,
            })
            .when_some(minimal_toggle, |el, toggle| {
                el.child(div().absolute().top_0().left_0().child(toggle))
            })
            .when_some(flyout.into_inner(), |el, flyout| el.child(flyout))
            .into_any_element()
    }
}

#[cfg(test)]
mod hierarchy_tests {
    use super::*;

    fn tree(expanded: bool) -> Vec<NavigationViewEntry<u8>> {
        vec![
            NavigationViewItem::new(1, "Parent")
                .children([NavigationViewItem::new(2, "Child")])
                .expanded(expanded)
                .into(),
        ]
    }

    #[test]
    fn collapsed_branch_receives_the_hidden_child_indicator() {
        let entries = flatten(tree(false), true, Some(&2));
        assert_eq!(entries.len(), 1);
        assert!(entries[0].item().unwrap().hidden_selection);
    }

    #[test]
    fn inline_children_have_their_own_depth_and_selection() {
        let entries = flatten(tree(true), true, Some(&2));
        assert_eq!(entries.len(), 2);
        assert!(!entries[0].item().unwrap().hidden_selection);
        assert_eq!(entries[1].item().unwrap().depth, 1);
        assert_eq!(flatten(tree(true), false, None).len(), 1);
    }
}

#[cfg(test)]
mod pane_length_tests {
    use super::*;

    #[test]
    fn override_changes_only_the_expanded_content_inset() {
        let mut pane = NavigationPaneState::default();
        pane.update_size(1200., 600.);
        assert_eq!(pane.content_inset(), 320.);
        assert_eq!(pane.content_inset_with_open_pane_length(200.), 200.);
        assert_eq!(pane.content_inset_with_open_pane_length(f32::NAN), 320.);
        pane.update_size(780., 600.);
        assert_eq!(
            pane.content_inset_with_open_pane_length(200.),
            COMPACT_PANE_WIDTH
        );
        pane.update_size(530., 600.);
        assert_eq!(pane.content_inset_with_open_pane_length(200.), 0.);
    }
}
