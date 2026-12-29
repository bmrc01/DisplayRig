use super::{InlineSubMenu, Invoked, MenuCheckKind, MenuFlyoutItem, RowsState, next_row};
use crate::generated::control_resources::{
    CONTROL_CORNER_RADIUS, FLYOUT_MARGIN, FLYOUT_MIN_W, MENU_ACCEL_GAP, MENU_BOTTOM,
    MENU_CHECK_GLYPH, MENU_CHECK_SIZE, MENU_DOUBLE_PLACEHOLDER, MENU_ICON_COLUMN, MENU_ICON_SIZE,
    MENU_INSET, MENU_MIN_H, MENU_MX, MENU_MY, MENU_RADIO_GLYPH, MENU_RADIO_SIZE, MENU_SEPARATOR_H,
    MENU_SEPARATOR_MY, MENU_SUBITEM_CHEVRON_GAP, MENU_SUBITEM_CHEVRON_GLYPH,
    MENU_SUBITEM_CHEVRON_SIZE, MENU_TOP, MENU_X, OVERLAY_CORNER_RADIUS, menu_paint,
};
use crate::primitives::colors::primary as text_color;
use crate::primitives::flyout_placement::{
    FlyoutPlacementMode, PlacementResult, place_around_target, place_at_point, place_sub_menu,
};
use gpui::{
    AnchoredPositionMode, AnyElement, App, Bounds, ElementId, Font, FontFallbacks, IntoElement,
    MouseButton, Pixels, Point, Role, ScrollHandle, SharedString, Size, TextRun, Window, anchored,
    canvas, deferred, div, font, point, prelude::*, px, rgba, size,
};
use std::{rc::Rc, time::Instant};

#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::StandaloneMenuHandle;
#[cfg(windows)]
use native::NativeMenuRequest;

const MENU_LINE: f32 = 20.;
const MENU_MAX_H: f32 = 758.;
const SUPPRESS_DEACTIVATE_MS: u128 = 120;

#[derive(Clone, Default)]
pub(super) struct MenuIcons(std::collections::BTreeMap<usize, char>);

impl MenuIcons {
    pub(super) fn glyph_for(&self, item: &MenuFlyoutItem) -> Option<char> {
        item.icon_glyph().or_else(|| match item {
            MenuFlyoutItem::Command { id, .. } => self.0.get(id).copied(),
            MenuFlyoutItem::SubMenu { .. } | MenuFlyoutItem::Separator => None,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct MenuColumns {
    pub(super) has_checks: bool,
    pub(super) has_icons: bool,
    pub(super) has_submenus: bool,
    pub(super) accel_width: f32,
}

fn shape_width(window: &Window, text: &SharedString, size_px: f32) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let clean: SharedString = text.replace('\n', " ").into();
    let run = TextRun {
        len: clean.len(),
        font: font("Segoe UI Variable Text"),
        color: rgba(0xffffffff).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(clean, px(size_px), &[run], None);
    f32::from(line.width).ceil()
}

pub(super) fn row_height(item: &MenuFlyoutItem) -> f32 {
    match item {
        MenuFlyoutItem::Separator => MENU_SEPARATOR_H + 2. * MENU_SEPARATOR_MY,
        MenuFlyoutItem::Command { .. } | MenuFlyoutItem::SubMenu { .. } => {
            MENU_LINE + MENU_TOP + MENU_BOTTOM + 2. * MENU_MY
        }
    }
}

pub(super) fn row_y_offset(items: &[MenuFlyoutItem], index: usize) -> f32 {
    1. + MENU_INSET + items.iter().take(index).map(row_height).sum::<f32>()
}

pub(super) fn menu_columns(
    items: &[MenuFlyoutItem],
    icons: &MenuIcons,
    window: Option<&Window>,
) -> MenuColumns {
    let has_checks = items.iter().any(MenuFlyoutItem::has_check);
    let has_icons = !icons.0.is_empty() || items.iter().any(|item| item.icon_glyph().is_some());
    let has_submenus = items.iter().any(MenuFlyoutItem::is_sub_menu);
    let accel_width = items
        .iter()
        .filter_map(MenuFlyoutItem::accelerator_text)
        .map(|text| match window {
            Some(window) => shape_width(window, text, 12.),
            None => text.len() as f32 * 6.5,
        })
        .fold(0.0f32, f32::max);
    MenuColumns {
        has_checks,
        has_icons,
        has_submenus,
        accel_width,
    }
}

pub(super) fn measure_menu_size(
    items: &[MenuFlyoutItem],
    icons: &MenuIcons,
    window: Option<&Window>,
) -> Size<Pixels> {
    let cols = menu_columns(items, icons, window);
    let height = items.iter().map(row_height).sum::<f32>() + 2. * (1. + MENU_INSET);
    let max_label = items
        .iter()
        .filter_map(|item| match item {
            MenuFlyoutItem::Command { label, .. } | MenuFlyoutItem::SubMenu { label, .. } => {
                Some(match window {
                    Some(window) => shape_width(window, label, 14.),
                    None => label.chars().count() as f32 * 7.8,
                })
            }
            MenuFlyoutItem::Separator => None,
        })
        .fold(0.0f32, f32::max);
    let leading = match (cols.has_checks, cols.has_icons) {
        (true, true) => MENU_DOUBLE_PLACEHOLDER,
        (true, false) | (false, true) => MENU_ICON_COLUMN,
        (false, false) => 0.,
    };
    let accel_trailing = if cols.accel_width > 0. {
        MENU_ACCEL_GAP + cols.accel_width
    } else {
        0.
    };
    let sub_trailing = if cols.has_submenus {
        MENU_SUBITEM_CHEVRON_GAP + MENU_SUBITEM_CHEVRON_SIZE
    } else {
        0.
    };
    let trailing = accel_trailing.max(sub_trailing);
    let width =
        (leading + max_label + trailing + 2. * MENU_X + 2. * MENU_MX + 4.).max(FLYOUT_MIN_W);
    size(px(width.ceil()), px(height.clamp(MENU_MIN_H, MENU_MAX_H)))
}

pub(super) fn menu_bounds_at_point(
    items: &[MenuFlyoutItem],
    icons: &MenuIcons,
    anchor: Point<Pixels>,
    work: Bounds<Pixels>,
    window: Option<&Window>,
) -> PlacementResult {
    let desired = measure_menu_size(items, icons, window);
    place_at_point(anchor, desired, work)
}

pub(super) fn menu_bounds_for_target(
    items: &[MenuFlyoutItem],
    icons: &MenuIcons,
    placement: FlyoutPlacementMode,
    target: Bounds<Pixels>,
    work: Bounds<Pixels>,
    window: Option<&Window>,
) -> PlacementResult {
    let desired = measure_menu_size(items, icons, window);
    place_around_target(placement, target, desired, work)
}

fn fluent_icon_font() -> Font {
    Font {
        fallbacks: Some(FontFallbacks::from_fonts(vec!["Segoe MDL2 Assets".into()])),
        ..font("Segoe Fluent Icons")
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "row rendering takes explicit menu metrics, selection cursor, and submenu open state"
)]
pub(super) fn menu_row(
    item: &MenuFlyoutItem,
    index: usize,
    icons: &MenuIcons,
    cols: MenuColumns,
    light: bool,
    current: Option<usize>,
    sub_opened: bool,
) -> gpui::Stateful<gpui::Div> {
    let [hover, pressed, _, divider, disabled, secondary] = menu_paint(light);
    let row = div().id(("menu-row", index)).flex_shrink_0();
    match item {
        MenuFlyoutItem::Separator => row
            .h(px(MENU_SEPARATOR_H))
            .my(px(MENU_SEPARATOR_MY))
            .bg(divider),
        MenuFlyoutItem::SubMenu { label, enabled, .. } => {
            let glyph = icons.glyph_for(item);
            let active = *enabled && (current == Some(index) || sub_opened);
            let fg = if *enabled {
                text_color(light)
            } else {
                disabled
            };
            let chevron_fg = if *enabled { secondary } else { disabled };
            let mut row = row
                .role(Role::MenuItem)
                .aria_label(label.clone())
                .aria_expanded(sub_opened)
                .mx(px(MENU_MX))
                .my(px(MENU_MY))
                .px(px(MENU_X))
                .pt(px(MENU_TOP))
                .pb(px(MENU_BOTTOM))
                .flex()
                .items_center()
                .rounded(px(CONTROL_CORNER_RADIUS))
                .text_size(px(14.))
                .line_height(px(MENU_LINE))
                .text_color(fg)
                .when(*enabled, |row| {
                    row.when(active, |row| row.bg(hover).aria_active_descendant())
                        .hover(move |row| row.bg(hover))
                        .active(move |row| row.bg(pressed))
                });

            if cols.has_checks {
                row = row.child(div().flex_shrink_0().w(px(MENU_ICON_COLUMN)));
            }
            if cols.has_icons {
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .w(px(MENU_ICON_COLUMN))
                        .flex()
                        .items_center()
                        .when_some(glyph, |slot, glyph| {
                            slot.child(
                                div()
                                    .w(px(MENU_ICON_SIZE))
                                    .text_size(px(MENU_ICON_SIZE))
                                    .line_height(px(MENU_ICON_SIZE))
                                    .font(fluent_icon_font())
                                    .child(glyph.to_string()),
                            )
                        }),
                );
            }
            row = row.child(div().flex_1().min_w_0().truncate().child(label.clone()));
            row.child(
                div()
                    .flex_shrink_0()
                    .ml(px(MENU_SUBITEM_CHEVRON_GAP))
                    .mb(px(-1.))
                    .w(px(MENU_SUBITEM_CHEVRON_SIZE))
                    .text_size(px(MENU_SUBITEM_CHEVRON_SIZE))
                    .line_height(px(MENU_SUBITEM_CHEVRON_SIZE))
                    .text_color(chevron_fg)
                    .font(fluent_icon_font())
                    .child(MENU_SUBITEM_CHEVRON_GLYPH),
            )
        }
        MenuFlyoutItem::Command {
            label,
            enabled,
            check,
            accelerator,
            ..
        } => {
            let glyph = icons.glyph_for(item);
            let active = *enabled && current == Some(index);
            let role = match check {
                Some((MenuCheckKind::Toggle, _)) => Role::MenuItemCheckBox,
                Some((MenuCheckKind::Radio, _)) => Role::MenuItemRadio,
                None => Role::MenuItem,
            };
            let fg = if *enabled {
                text_color(light)
            } else {
                disabled
            };
            let check_fg = if !*enabled {
                disabled
            } else if active {
                text_color(light)
            } else {
                secondary
            };
            let accel_fg = if *enabled { secondary } else { disabled };
            let mut row = row
                .role(role)
                .aria_label(label.clone())
                .mx(px(MENU_MX))
                .my(px(MENU_MY))
                .px(px(MENU_X))
                .pt(px(MENU_TOP))
                .pb(px(MENU_BOTTOM))
                .flex()
                .items_center()
                .rounded(px(CONTROL_CORNER_RADIUS))
                .text_size(px(14.))
                .line_height(px(MENU_LINE))
                .text_color(fg)
                .when_some(*check, |row, (_, checked)| {
                    row.aria_toggled(if checked {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                })
                .when(*enabled, |row| {
                    row.when(active, |row| row.bg(hover).aria_active_descendant())
                        .hover(move |row| row.bg(hover))
                        .active(move |row| row.bg(pressed))
                });

            if cols.has_checks {
                let mut slot = div()
                    .flex_shrink_0()
                    .w(px(MENU_ICON_COLUMN))
                    .flex()
                    .items_center();
                if let Some((kind, true)) = check {
                    let (glyph_str, glyph_size) = match kind {
                        MenuCheckKind::Toggle => (MENU_CHECK_GLYPH, MENU_CHECK_SIZE),
                        MenuCheckKind::Radio => (MENU_RADIO_GLYPH, MENU_RADIO_SIZE),
                    };
                    slot = slot.child(
                        div()
                            .w(px(glyph_size))
                            .text_size(px(glyph_size))
                            .line_height(px(glyph_size))
                            .text_color(check_fg)
                            .font(fluent_icon_font())
                            .child(glyph_str),
                    );
                }
                row = row.child(slot);
            }

            if cols.has_icons {
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .w(px(MENU_ICON_COLUMN))
                        .flex()
                        .items_center()
                        .when_some(glyph, |slot, glyph| {
                            slot.child(
                                div()
                                    .w(px(MENU_ICON_SIZE))
                                    .text_size(px(MENU_ICON_SIZE))
                                    .line_height(px(MENU_ICON_SIZE))
                                    .font(fluent_icon_font())
                                    .child(glyph.to_string()),
                            )
                        }),
                );
            }

            row = row.child(div().flex_1().min_w_0().truncate().child(label.clone()));

            if cols.accel_width > 0. {
                let mut accel_slot = div()
                    .flex_shrink_0()
                    .ml(px(MENU_ACCEL_GAP))
                    .min_w(px(cols.accel_width))
                    .flex()
                    .justify_end()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(accel_fg);
                if let Some(accel) = accelerator {
                    accel_slot = accel_slot.child(accel.clone());
                }
                row = row.child(accel_slot);
            }

            row
        }
    }
}

fn window_work_area(window: &Window) -> Bounds<Pixels> {
    let viewport = window.viewport_size();
    let margin = px(FLYOUT_MARGIN)
        .min(viewport.width / 2.)
        .min(viewport.height / 2.);
    Bounds::new(
        point(margin, margin),
        size(viewport.width - margin * 2., viewport.height - margin * 2.),
    )
}

type ContextButtonBuilder = Box<dyn FnOnce(crate::Button) -> AnyElement>;
type ContextRequested = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct MenuFlyout {
    id: ElementId,
    label: SharedString,
    items: Vec<MenuFlyoutItem>,
    light: bool,
    invoked: Invoked,
    placement: FlyoutPlacementMode,
    button_trigger: Option<crate::Button>,
    context_trigger: Option<AnyElement>,
    context_button: Option<(crate::Button, ContextButtonBuilder)>,
    context_requested: Option<ContextRequested>,
    native_acrylic: bool,
    icons: MenuIcons,
}

impl MenuFlyout {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        items: impl IntoIterator<Item = MenuFlyoutItem>,
        invoked: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            items: items.into_iter().collect(),
            light: false,
            invoked: Rc::new(invoked),
            placement: FlyoutPlacementMode::default(),
            button_trigger: None,
            context_trigger: None,
            context_button: None,
            context_requested: None,
            native_acrylic: true,
            icons: MenuIcons::default(),
        }
    }

    /// Opens a standalone Windows Desktop Acrylic `MenuFlyout` anchored to a physical screen rect
    /// (such as a system tray icon). Pass `light: None` to follow the Windows system theme.
    /// Calls `SetForegroundWindow`, dismisses on focus loss, and supports cascading
    /// `MenuFlyoutSubItem` submenus.
    #[cfg(windows)]
    pub fn open_standalone(
        label: impl Into<SharedString>,
        items: impl IntoIterator<Item = MenuFlyoutItem>,
        anchor_physical_rect: (i32, i32, i32, i32),
        light: Option<bool>,
        on_invoke: impl Fn(usize, &mut App) + 'static,
        on_close: impl Fn(&mut App) + 'static,
        cx: &mut App,
    ) -> StandaloneMenuHandle {
        native::open_standalone(
            label.into(),
            Rc::new(items.into_iter().collect()),
            anchor_physical_rect,
            light,
            Rc::new(on_invoke),
            Rc::new(on_close),
            cx,
        )
    }

    /// Preferred placement relative to the trigger button (WinUI `FlyoutBase.Placement`).
    /// Defaults to `FlyoutPlacementMode::Top`.
    pub fn placement(mut self, placement: FlyoutPlacementMode) -> Self {
        self.placement = placement;
        self
    }

    /// Uses Desktop Acrylic in a separate Windows popup (default: `true`),
    /// falling back to the anchored inline surface when system materials are unavailable.
    pub fn native_acrylic(mut self, enabled: bool) -> Self {
        self.native_acrylic = enabled;
        self
    }

    /// Reserve a shared glyph column, including on commands with no icon.
    pub fn command_icon(mut self, id: usize, glyph: char) -> Self {
        self.icons.0.insert(id, glyph);
        self
    }

    /// Attach this menu to a custom `Button` (WinUI `<Button><Button.Flyout><MenuFlyout/>...`).
    pub fn button(mut self, button: crate::Button) -> Self {
        self.button_trigger = Some(button);
        self
    }

    /// Open at the pointer or the focused element via Shift+F10.
    pub fn context_trigger(mut self, trigger: impl IntoElement) -> Self {
        self.context_trigger = Some(trigger.into_any_element());
        self
    }

    /// Share one menu between a visible action button and the surrounding
    /// context area (right click or Shift+F10).
    pub fn context_with_button<E: IntoElement + 'static>(
        mut self,
        button: crate::Button,
        content: impl FnOnce(crate::Button) -> E + 'static,
    ) -> Self {
        self.context_button = Some((
            button,
            Box::new(move |button| content(button).into_any_element()),
        ));
        self
    }

    pub fn on_context_requested(
        mut self,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.context_requested = Some(Rc::new(handler));
        self
    }

    pub fn light_theme(mut self, light: bool) -> Self {
        self.light = light;
        self
    }
}

fn wire_trigger_button(
    button: crate::Button,
    state: Rc<std::cell::RefCell<RowsState>>,
    items: Rc<Vec<MenuFlyoutItem>>,
    icons: MenuIcons,
    placement_mode: FlyoutPlacementMode,
    #[cfg(windows)] native: Option<NativeMenuRequest>,
) -> crate::Button {
    let first = items.iter().position(MenuFlyoutItem::enabled);
    let (expanded, focus) = {
        let st = state.borrow();
        (st.is_expanded(), st.button_focus.clone())
    };
    let measure_state = state.clone();
    let down_state = state.clone();
    let click_state = state;
    button
        .focus(&focus)
        .customize(move |root| {
            root.aria_expanded(expanded)
                .on_mouse_down(MouseButton::Left, move |_, _, _| {
                    let mut st = down_state.borrow_mut();
                    let recently_dismissed = st
                        .native_dismissed_at
                        .is_some_and(|at| at.elapsed().as_millis() <= SUPPRESS_DEACTIVATE_MS);
                    st.suppress_next_click = recently_dismissed;
                    if recently_dismissed {
                        st.native_dismissed_at = None;
                    }
                })
                .child(
                    canvas(
                        move |bounds, _, _| {
                            measure_state.borrow_mut().button_bounds = Some(bounds);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset(px(-1.)),
                )
        })
        .on_click(move |event, window, cx| {
            let keyboard = matches!(event, gpui::ClickEvent::Keyboard(_));
            {
                let mut st = click_state.borrow_mut();
                if std::mem::take(&mut st.suppress_next_click) {
                    return;
                }
                if st.open && !st.transition.as_ref().is_some_and(|t| t.is_closing()) {
                    st.close(window, cx, true);
                    return;
                }
            }
            let (bounds, return_focus) = {
                let st = click_state.borrow();
                let Some(bounds) = st.button_bounds.or(st.bounds) else {
                    return;
                };
                (bounds, st.button_focus.clone())
            };
            #[cfg(windows)]
            if let Some(menu) = &native
                && menu.open_for_target(
                    placement_mode,
                    bounds,
                    keyboard,
                    return_focus.clone(),
                    click_state.clone(),
                    window,
                    cx,
                )
            {
                return;
            }
            let work = window_work_area(window);
            let placed = menu_bounds_for_target(
                &items,
                &icons,
                placement_mode,
                bounds,
                work,
                Some(window),
            );
            click_state.borrow_mut().show(
                keyboard.then_some(first).flatten(),
                placed,
                return_focus,
                window,
                cx,
            );
        })
}

fn open_inline_sub_menu(
    st: &mut RowsState,
    parent_depth: usize,
    parent_row_index: usize,
    parent_items: &[MenuFlyoutItem],
    parent_bounds: Bounds<Pixels>,
    parent_scroll_y: Pixels,
    icons: &MenuIcons,
    focus_first: bool,
    window: &Window,
) {
    let Some(sub_items) = parent_items
        .get(parent_row_index)
        .and_then(MenuFlyoutItem::sub_menu_items)
        .cloned()
    else {
        return;
    };
    st.sub_stack.truncate(parent_depth);
    let y = parent_bounds.origin.y + px(row_y_offset(parent_items, parent_row_index)) + parent_scroll_y;
    let h = px(row_height(&parent_items[parent_row_index]));
    let row_bounds = Bounds::new(
        point(parent_bounds.origin.x, y),
        size(parent_bounds.size.width, h),
    );
    let work = window_work_area(window);
    let desired = measure_menu_size(&sub_items, icons, Some(window));
    let placement = place_sub_menu(row_bounds, desired, work);
    let cursor = focus_first
        .then(|| sub_items.iter().position(MenuFlyoutItem::enabled))
        .flatten();
    st.sub_stack.push(InlineSubMenu {
        parent_row_index,
        items: sub_items,
        cursor,
        placement,
        scroll: ScrollHandle::new(),
    });
}

impl RenderOnce for MenuFlyout {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| RowsState::new(cx))
            .read(cx)
            .clone();
        let now = Instant::now();
        let reduced = cx.reduce_motion();
        let (trigger, popup, current, scroll, placement, frame, sub_stack) = {
            let mut st = state.borrow_mut();
            let frame = match (st.placement, st.transition.as_mut()) {
                (Some(placed), Some(transition)) => {
                    let frame = transition.sample(f32::from(placed.bounds.size.height), now, reduced);
                    if frame.finished_closing {
                        st.open = false;
                        st.placement = None;
                        st.transition = None;
                        st.sub_stack.clear();
                        None
                    } else {
                        if frame.animating {
                            window.request_animation_frame();
                        }
                        Some(frame)
                    }
                }
                _ => None,
            };
            (
                st.trigger.clone(),
                st.popup.clone(),
                st.cursor,
                st.scroll.clone(),
                st.placement,
                frame,
                st.sub_stack.clone(),
            )
        };
        let closing = state
            .borrow()
            .transition
            .as_ref()
            .is_some_and(|t| t.is_closing());
        let expanded = state.borrow().is_expanded();
        let materials = crate::MaterialTokens::for_theme(self.light);
        let flyout_border = materials.flyout_stroke;
        let bg = materials.desktop_fallback.fallback;
        let fg = text_color(self.light);
        let items = Rc::new(self.items);
        let cols = menu_columns(&items, &self.icons, Some(window));
        let first = items.iter().position(MenuFlyoutItem::enabled);
        let measure_state = state.clone();
        let dismiss_state = state.clone();
        let key_state = state.clone();
        let keys = items.clone();
        let key_icons = self.icons.clone();
        let invoke_key = self.invoked.clone();
        let invoke_mouse = self.invoked;
        let key_scroll = scroll.clone();
        let row_state = state.clone();
        #[cfg(windows)]
        let native_request = self.native_acrylic.then(|| NativeMenuRequest {
            label: self.label.clone(),
            items: items.clone(),
            invoked: invoke_mouse.clone(),
            icons: self.icons.clone(),
            light: self.light,
        });

        let pointer_requested = self.context_requested.clone();
        let keyboard_requested = self.context_requested;
        let placement_mode = self.placement;

        let context_trigger = self
            .context_button
            .map(|(button, content)| {
                let wired = wire_trigger_button(
                    button,
                    state.clone(),
                    items.clone(),
                    self.icons.clone(),
                    placement_mode,
                    #[cfg(windows)]
                    native_request.clone(),
                );
                content(wired)
            })
            .or(self.context_trigger);

        let context_mode = context_trigger.is_some();
        let standalone_button = (!context_mode).then(|| {
            let button = self.button_trigger.unwrap_or_else(|| {
                let theme = if self.light {
                    crate::ButtonTheme::light()
                } else {
                    crate::ButtonTheme::dark()
                };
                crate::Button::new((self.id.clone(), "trigger-btn"), self.label.clone())
                    .theme(theme)
            });
            wire_trigger_button(
                button,
                state.clone(),
                items.clone(),
                self.icons.clone(),
                placement_mode,
                #[cfg(windows)]
                native_request.clone(),
            )
        });

        let start_context = state.clone();
        let key_context = state.clone();
        let context_items = items.clone();
        let context_icons = self.icons.clone();
        let key_items = items.clone();
        let ctx_key_icons = self.icons.clone();
        #[cfg(windows)]
        let (native_pointer, native_keys) = (native_request.clone(), native_request);

        let root_open_sub_row = sub_stack.first().map(|sub| sub.parent_row_index);

        div()
            .id(self.id)
            .relative()
            .child(
                div()
                    .id("trigger")
                    .relative()
                    .when_some(context_trigger, |e, content| {
                        e.track_focus(&trigger)
                            .tab_stop(true)
                            .role(Role::Group)
                            .aria_label(self.label.clone())
                            .aria_expanded(expanded)
                            .aria_keyshortcuts("Shift+F10")
                            .focus_visible(move |el| {
                                el.rounded(px(CONTROL_CORNER_RADIUS))
                                    .border_color(fg)
                                    .border_1()
                            })
                            .on_mouse_up(MouseButton::Right, move |event, window, cx| {
                                if let Some(f) = &pointer_requested {
                                    f(window, cx);
                                }
                                let return_focus = start_context.borrow().trigger.clone();
                                #[cfg(windows)]
                                if let Some(menu) = &native_pointer
                                    && menu.open_at_point(
                                        event.position,
                                        false,
                                        return_focus.clone(),
                                        start_context.clone(),
                                        window,
                                        cx,
                                    )
                                {
                                    cx.stop_propagation();
                                    return;
                                }
                                let work = window_work_area(window);
                                let placed = menu_bounds_at_point(
                                    &context_items,
                                    &context_icons,
                                    event.position,
                                    work,
                                    Some(window),
                                );
                                start_context.borrow_mut().show(
                                    None,
                                    placed,
                                    return_focus,
                                    window,
                                    cx,
                                );
                                cx.stop_propagation();
                            })
                            .on_key_down(move |event, window, cx| {
                                if !(event.keystroke.key == "menu"
                                    || (event.keystroke.key == "f10"
                                        && event.keystroke.modifiers.shift))
                                {
                                    return;
                                }
                                if event.is_held {
                                    return;
                                }
                                if let Some(f) = &keyboard_requested {
                                    f(window, cx);
                                }
                                let (position, return_focus) = {
                                    let st = key_context.borrow();
                                    (
                                        st.bounds.map(|b| b.origin + point(px(0.), b.size.height)),
                                        st.trigger.clone(),
                                    )
                                };
                                let Some(origin) = position else { return };
                                #[cfg(windows)]
                                if let Some(menu) = &native_keys
                                    && menu.open_at_point(
                                        origin,
                                        true,
                                        return_focus.clone(),
                                        key_context.clone(),
                                        window,
                                        cx,
                                    )
                                {
                                    cx.stop_propagation();
                                    return;
                                }
                                let work = window_work_area(window);
                                let placed = menu_bounds_at_point(
                                    &key_items,
                                    &ctx_key_icons,
                                    origin,
                                    work,
                                    Some(window),
                                );
                                key_context.borrow_mut().show(
                                    first,
                                    placed,
                                    return_focus,
                                    window,
                                    cx,
                                );
                                cx.stop_propagation();
                            })
                            .child(content)
                            .child(
                                canvas(
                                    move |bounds, _, _| {
                                        measure_state.borrow_mut().bounds = Some(bounds);
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
                    })
                    .when_some(standalone_button, |e, button| e.child(button)),
            )
            .when_some(placement.zip(frame), |mut root, (placed, frame)| {
                let full_h = f32::from(placed.bounds.size.height);
                let root_scroll_y = scroll.offset().y;
                let rows = div()
                    .id("menu-rows")
                    .flex()
                    .flex_col()
                    .size_full()
                    .py(px(MENU_INSET))
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .children(items.iter().enumerate().map(|(index, item)| {
                        let state = row_state.clone();
                        let invoke = invoke_mouse.clone();
                        let hover = state.clone();
                        let sub_click_state = state.clone();
                        let sub_hover_items = items.clone();
                        let sub_click_items = items.clone();
                        let sub_hover_icons = self.icons.clone();
                        let sub_click_icons = self.icons.clone();
                        let item_cursor = item.enabled().then_some(index);
                        let is_sub = item.sub_menu_items().is_some();
                        menu_row(
                            item,
                            index,
                            &self.icons,
                            cols,
                            self.light,
                            current,
                            root_open_sub_row == Some(index),
                        )
                        .when(!closing, |row| {
                            row.on_mouse_move(move |_, window, _| {
                                let mut st = hover.borrow_mut();
                                let mut changed = false;
                                if st.cursor != item_cursor {
                                    st.cursor = item_cursor;
                                    changed = true;
                                }
                                if is_sub {
                                    if st.sub_stack.first().map(|s| s.parent_row_index) != Some(index) {
                                        open_inline_sub_menu(
                                            &mut st,
                                            0,
                                            index,
                                            &sub_hover_items,
                                            placed.bounds,
                                            root_scroll_y,
                                            &sub_hover_icons,
                                            false,
                                            window,
                                        );
                                        changed = true;
                                    }
                                } else if !st.sub_stack.is_empty() {
                                    st.sub_stack.clear();
                                    changed = true;
                                }
                                if changed {
                                    window.refresh();
                                }
                            })
                            .when_some(item.command(), |row, id| {
                                row.on_click(move |_, window, cx| {
                                    if !state.borrow().is_expanded() {
                                        return;
                                    }
                                    state.borrow_mut().close(window, cx, true);
                                    invoke(id, window, cx);
                                })
                            })
                            .when(is_sub, |row| {
                                row.on_click(move |_, window, _| {
                                    let mut st = sub_click_state.borrow_mut();
                                    if !st.is_expanded() {
                                        return;
                                    }
                                    open_inline_sub_menu(
                                        &mut st,
                                        0,
                                        index,
                                        &sub_click_items,
                                        placed.bounds,
                                        root_scroll_y,
                                        &sub_click_icons,
                                        false,
                                        window,
                                    );
                                    window.refresh();
                                })
                            })
                        })
                    }));
                let menu = div()
                    .id("menu")
                    .role(Role::Menu)
                    .aria_label(self.label)
                    .track_focus(&popup)
                    .absolute()
                    .top(px(frame.clip_top))
                    .left_0()
                    .w(placed.bounds.size.width)
                    .h(px(frame.visible_height))
                    .overflow_hidden()
                    .border_1()
                    .border_color(flyout_border)
                    .rounded(px(OVERLAY_CORNER_RADIUS))
                    .bg(bg)
                    .font_family("Segoe UI Variable Text")
                    .shadow_lg()
                    .opacity(frame.opacity)
                    .when(!closing, |el| {
                        el.occlude()
                            .on_mouse_down_out(move |event, window, cx| {
                                let mut st = dismiss_state.borrow_mut();
                                let on_trigger_btn = st
                                    .button_bounds
                                    .is_some_and(|b| b.contains(&event.position));
                                let on_sub = st
                                    .sub_stack
                                    .iter()
                                    .any(|s| s.placement.bounds.contains(&event.position));
                                if !on_trigger_btn && !on_sub {
                                    st.close(window, cx, false);
                                }
                            })
                            .on_key_down(move |event, window, cx| {
                                let key = event.keystroke.key.as_str();
                                let mut st = key_state.borrow_mut();
                                match key {
                                    "escape" => {
                                        if st.sub_stack.pop().is_some() {
                                            window.refresh();
                                        } else {
                                            st.close(window, cx, true);
                                        }
                                    }
                                    "left" => {
                                        if st.sub_stack.pop().is_some() {
                                            window.refresh();
                                        }
                                    }
                                    "right" => {
                                        if let Some(last) = st.sub_stack.last().cloned() {
                                            if let Some(row_idx) = last.cursor
                                                && last.items.get(row_idx).is_some_and(|i| i.sub_menu_items().is_some())
                                            {
                                                let depth = st.sub_stack.len();
                                                open_inline_sub_menu(
                                                    &mut st,
                                                    depth,
                                                    row_idx,
                                                    &last.items,
                                                    last.placement.bounds,
                                                    last.scroll.offset().y,
                                                    &key_icons,
                                                    true,
                                                    window,
                                                );
                                                window.refresh();
                                            }
                                        } else if let Some(row_idx) = st.cursor
                                            && keys.get(row_idx).is_some_and(|i| i.sub_menu_items().is_some())
                                        {
                                            let scroll_y = st.scroll.offset().y;
                                            open_inline_sub_menu(
                                                &mut st,
                                                0,
                                                row_idx,
                                                &keys,
                                                placed.bounds,
                                                scroll_y,
                                                &key_icons,
                                                true,
                                                window,
                                            );
                                            window.refresh();
                                        }
                                    }
                                    "tab" => {
                                        let forward = !event.keystroke.modifiers.shift;
                                        st.close(window, cx, true);
                                        drop(st);
                                        if forward {
                                            window.focus_next(cx);
                                        } else {
                                            window.focus_prev(cx);
                                        }
                                        cx.stop_propagation();
                                        return;
                                    }
                                    "enter" | "space" => {
                                        if let Some(last) = st.sub_stack.last().cloned() {
                                            if let Some(row_idx) = last.cursor {
                                                if let Some(action) = last.items.get(row_idx).and_then(MenuFlyoutItem::command) {
                                                    st.close(window, cx, true);
                                                    drop(st);
                                                    invoke_key(action, window, cx);
                                                } else if last.items.get(row_idx).is_some_and(|i| i.sub_menu_items().is_some()) {
                                                    let depth = st.sub_stack.len();
                                                    open_inline_sub_menu(
                                                        &mut st,
                                                        depth,
                                                        row_idx,
                                                        &last.items,
                                                        last.placement.bounds,
                                                        last.scroll.offset().y,
                                                        &key_icons,
                                                        true,
                                                        window,
                                                    );
                                                    window.refresh();
                                                }
                                            }
                                        } else if let Some(row_idx) = st.cursor {
                                            if let Some(action) = keys.get(row_idx).and_then(MenuFlyoutItem::command) {
                                                st.close(window, cx, true);
                                                drop(st);
                                                invoke_key(action, window, cx);
                                            } else if keys.get(row_idx).is_some_and(|i| i.sub_menu_items().is_some()) {
                                                let scroll_y = st.scroll.offset().y;
                                                open_inline_sub_menu(
                                                    &mut st,
                                                    0,
                                                    row_idx,
                                                    &keys,
                                                    placed.bounds,
                                                    scroll_y,
                                                    &key_icons,
                                                    true,
                                                    window,
                                                );
                                                window.refresh();
                                            }
                                        }
                                    }
                                    _ => {
                                        if let Some(last) = st.sub_stack.last_mut() {
                                            let Some(next) = next_row(&last.items, last.cursor, key, true) else {
                                                return;
                                            };
                                            last.cursor = Some(next);
                                            last.scroll.scroll_to_item(next);
                                            window.refresh();
                                        } else {
                                            let Some(next) = next_row(&keys, st.cursor, key, true) else {
                                                return;
                                            };
                                            st.cursor = Some(next);
                                            key_scroll.scroll_to_item(next);
                                            window.refresh();
                                        }
                                    }
                                }
                                cx.stop_propagation();
                            })
                    })
                    .child(
                        div()
                            .absolute()
                            .top(px(frame.content_offset_y))
                            .left_0()
                            .w_full()
                            .h(px(full_h))
                            .child(rows),
                    );
                let slot = div()
                    .relative()
                    .w(placed.bounds.size.width)
                    .h(placed.bounds.size.height)
                    .child(menu);
                root = root.child(
                    deferred(
                        anchored()
                            .position_mode(AnchoredPositionMode::Window)
                            .anchor(gpui::Anchor::TopLeft)
                            .position(placed.bounds.origin)
                            .child(slot),
                    )
                    .with_priority(2),
                );
                for (sub_idx, sub) in sub_stack.iter().enumerate() {
                    let depth = sub_idx + 1;
                    let child_open_row = sub_stack.get(depth).map(|next| next.parent_row_index);
                    let sub_cols = menu_columns(&sub.items, &self.icons, Some(window));
                    let sub_scroll_y = sub.scroll.offset().y;
                    let sub_bounds = sub.placement.bounds;
                    let sub_rows = div()
                        .id(("sub-menu-rows", depth))
                        .flex()
                        .flex_col()
                        .size_full()
                        .py(px(MENU_INSET))
                        .overflow_y_scroll()
                        .track_scroll(&sub.scroll)
                        .children(sub.items.iter().enumerate().map(|(index, item)| {
                            let state = row_state.clone();
                            let invoke = invoke_mouse.clone();
                            let hover = state.clone();
                            let click_state = state.clone();
                            let sub_items_hover = sub.items.clone();
                            let sub_items_click = sub.items.clone();
                            let sub_icons_hover = self.icons.clone();
                            let sub_icons_click = self.icons.clone();
                            let item_cursor = item.enabled().then_some(index);
                            let is_sub = item.sub_menu_items().is_some();
                            menu_row(
                                item,
                                index,
                                &self.icons,
                                sub_cols,
                                self.light,
                                sub.cursor,
                                child_open_row == Some(index),
                            )
                            .on_mouse_move(move |_, window, _| {
                                let mut st = hover.borrow_mut();
                                let mut changed = false;
                                if let Some(level) = st.sub_stack.get_mut(sub_idx)
                                    && level.cursor != item_cursor
                                {
                                    level.cursor = item_cursor;
                                    changed = true;
                                }
                                if is_sub {
                                    if st.sub_stack.get(depth).map(|s| s.parent_row_index) != Some(index) {
                                        open_inline_sub_menu(
                                            &mut st,
                                            depth,
                                            index,
                                            &sub_items_hover,
                                            sub_bounds,
                                            sub_scroll_y,
                                            &sub_icons_hover,
                                            false,
                                            window,
                                        );
                                        changed = true;
                                    }
                                } else if st.sub_stack.len() > depth {
                                    st.sub_stack.truncate(depth);
                                    changed = true;
                                }
                                if changed {
                                    window.refresh();
                                }
                            })
                            .when_some(item.command(), |row, id| {
                                row.on_click(move |_, window, cx| {
                                    if !state.borrow().is_expanded() {
                                        return;
                                    }
                                    state.borrow_mut().close(window, cx, true);
                                    invoke(id, window, cx);
                                })
                            })
                            .when(is_sub, |row| {
                                row.on_click(move |_, window, _| {
                                    let mut st = click_state.borrow_mut();
                                    if !st.is_expanded() {
                                        return;
                                    }
                                    open_inline_sub_menu(
                                        &mut st,
                                        depth,
                                        index,
                                        &sub_items_click,
                                        sub_bounds,
                                        sub_scroll_y,
                                        &sub_icons_click,
                                        false,
                                        window,
                                    );
                                    window.refresh();
                                })
                            })
                        }));
                    let sub_panel = div()
                        .id(("sub-menu", depth))
                        .role(Role::Menu)
                        .w(sub_bounds.size.width)
                        .h(sub_bounds.size.height)
                        .overflow_hidden()
                        .border_1()
                        .border_color(flyout_border)
                        .rounded(px(OVERLAY_CORNER_RADIUS))
                        .bg(bg)
                        .font_family("Segoe UI Variable Text")
                        .shadow_lg()
                        .occlude()
                        .child(sub_rows);
                    root = root.child(
                        deferred(
                            anchored()
                                .position_mode(AnchoredPositionMode::Window)
                                .anchor(gpui::Anchor::TopLeft)
                                .position(sub_bounds.origin)
                                .child(sub_panel),
                        )
                        .with_priority(2 + depth),
                    );
                }
                root
            })
    }
}
