use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Div, ElementId, FocusHandle, Font, FontFallbacks,
    MouseButton, Pixels, Role, SharedString, Stateful, Window, canvas, div, font, prelude::*, px,
    rgba,
};

use super::expander::{EXPANDER_ASSET, expander_chevron, expander_segment};
use crate::generated::toolkit_settings::*;
use crate::primitives::brush_transition::BrushTransition;
use crate::primitives::control_chrome::{control_chrome_edges, focus_outline};
use crate::primitives::interaction::InteractionVisualState as V;
use crate::primitives::motion::Motion;
use crate::{FluentTooltip, ToggleSwitch};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsContentAlignment {
    #[default]
    Right,
    Left,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arrangement {
    Inline,
    Wrapped { icon: bool },
    Left,
}
fn arrangement(alignment: SettingsContentAlignment, width: f32) -> Arrangement {
    match alignment {
        SettingsContentAlignment::Left => Arrangement::Left,
        SettingsContentAlignment::Vertical => Arrangement::Wrapped { icon: true },
        SettingsContentAlignment::Right if width <= WRAP_WITHOUT_ICON => {
            Arrangement::Wrapped { icon: false }
        }
        SettingsContentAlignment::Right if width <= WRAP_WITH_ICON => {
            Arrangement::Wrapped { icon: true }
        }
        SettingsContentAlignment::Right => Arrangement::Inline,
    }
}

type Clicked = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type Changed = Box<dyn Fn(bool, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChevronMode {
    Normal,
    PointerOver,
    Pressed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ChevronState {
    open: bool,
    mode: ChevronMode,
}

impl ChevronState {
    fn new(open: bool, visual: V) -> Self {
        Self {
            open,
            mode: match visual {
                V::PointerOver => ChevronMode::PointerOver,
                V::Pressed => ChevronMode::Pressed,
                _ => ChevronMode::Normal,
            },
        }
    }

    fn name(self) -> &'static str {
        match (self.mode, self.open) {
            (ChevronMode::Normal, true) => "NormalOn",
            (ChevronMode::Normal, false) => "NormalOff",
            (ChevronMode::PointerOver, true) => "PointerOverOn",
            (ChevronMode::PointerOver, false) => "PointerOverOff",
            (ChevronMode::Pressed, true) => "PressedOn",
            (ChevronMode::Pressed, false) => "PressedOff",
        }
    }

    fn segment(self, to: Self) -> Option<[f32; 2]> {
        let transition = format!("{}To{}", self.name(), to.name());
        EXPANDER_ASSET.segment(&format!("{transition}_Start"), &format!("{transition}_End"))
    }

    fn rest(self) -> f32 {
        if self.mode == ChevronMode::Normal {
            return expander_segment(self.open)[1];
        }
        Self::new(self.open, V::Normal)
            .segment(self)
            .map_or(expander_segment(self.open)[1], |v| v[1])
    }
}

struct ChevronTrack {
    target: ChevronState,
    frames: [f32; 2],
    started: Instant,
}

impl ChevronTrack {
    fn update(
        state: &mut Option<Self>,
        target: ChevronState,
        now: Instant,
        reduced: bool,
    ) -> (f32, bool) {
        let track = state.get_or_insert_with(|| Self {
            target,
            frames: [target.rest(); 2],
            started: now,
        });
        if reduced {
            track.frames = [target.rest(); 2];
            track.target = target;
        } else if track.target != target {
            let from = track.target;
            track.frames = from
                .segment(target)
                .or_else(|| target.segment(from).map(|[a, b]| [b, a]))
                .unwrap_or_else(|| {
                    if from.open != target.open {
                        expander_segment(target.open)
                    } else {
                        [target.rest(); 2]
                    }
                });
            track.target = target;
            track.started = now;
        }
        let [a, b] = track.frames;
        let seconds = (b - a).abs() * EXPANDER_ASSET.duration();
        let amount = if seconds > 0. {
            (now.saturating_duration_since(track.started).as_secs_f32() / seconds).min(1.)
        } else {
            1.
        };
        (a + (b - a) * amount, amount < 1.)
    }
}

struct CardState {
    measured_width: Option<f32>,
    content_bounds: Option<Bounds<Pixels>>,
    focus: FocusHandle,
    hovered: bool,
    pressed: bool,
    key_pressed: bool,
    brush: BrushTransition,
    chevron: Option<ChevronTrack>,
}

/// A Windows Community Toolkit settings row. The right-hand slot accepts any GPUI control.
#[derive(IntoElement)]
pub struct SettingsCard {
    id: ElementId,
    header: SharedString,
    description: Option<SharedString>,
    description_element: Option<AnyElement>,
    icon: Option<AnyElement>,
    bitmap_icon: bool,
    action_icon: Option<AnyElement>,
    action_tooltip: Option<SharedString>,
    show_action_icon: bool,
    content: Option<AnyElement>,
    footer: Option<AnyElement>,
    light: bool,
    enabled: bool,
    alignment: SettingsContentAlignment,
    clicked: Option<Clicked>,
    item: bool,
    disclosure: Option<(bool, bool)>,
}

impl SettingsCard {
    /// Toolkit default minimum width for the Slider, ComboBox and TextBox slots.
    pub const INPUT_MIN_WIDTH: f32 = CONTENT_MIN_W;

    pub fn new(id: impl Into<ElementId>, header: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            header: header.into(),
            description: None,
            description_element: None,
            icon: None,
            bitmap_icon: false,
            action_icon: None,
            action_tooltip: None,
            show_action_icon: true,
            content: None,
            footer: None,
            light: false,
            enabled: true,
            alignment: SettingsContentAlignment::Right,
            clicked: None,
            item: false,
            disclosure: None,
        }
    }
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description_element = None;
        self.description = Some(description.into());
        self
    }
    /// The Toolkit Description slot also accepts interactive content such as a help link.
    pub fn description_element(mut self, element: impl IntoElement) -> Self {
        self.description = None;
        self.description_element = Some(element.into_any_element());
        self
    }

    pub fn header_icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(icon.into_any_element());
        self
    }
    pub fn bitmap_header_icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(icon.into_any_element());
        self.bitmap_icon = true;
        self
    }
    pub fn action_icon(mut self, icon: impl IntoElement) -> Self {
        self.action_icon = Some(icon.into_any_element());
        self
    }
    pub fn is_action_icon_visible(mut self, visible: bool) -> Self {
        self.show_action_icon = visible;
        self
    }
    pub fn action_tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.action_tooltip = Some(text.into());
        self
    }
    /// Keep the switch aligned with the trailing edge as the state label changes.
    pub fn toggle_switch(self, switch: ToggleSwitch) -> Self {
        self.content(switch.label_first())
    }

    /// Alias for the card's single content slot.
    pub fn child(self, element: impl IntoElement) -> Self {
        self.content(element)
    }
    pub fn content(mut self, element: impl IntoElement) -> Self {
        self.content = Some(element.into_any_element());
        self
    }
    pub fn footer(mut self, element: impl IntoElement) -> Self {
        self.footer = Some(element.into_any_element());
        self
    }
    pub fn light_theme(mut self, light: bool) -> Self {
        self.light = light;
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    pub fn content_alignment(mut self, alignment: SettingsContentAlignment) -> Self {
        self.alignment = alignment;
        self
    }
    /// Makes the row itself actionable. Without a callback it is a passive group.
    pub fn on_click(
        mut self,
        clicked: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.clicked = Some(Box::new(clicked));
        self
    }

    fn header(self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        let Self {
            id,
            header,
            description,
            description_element,
            icon,
            bitmap_icon,
            action_icon,
            action_tooltip,
            show_action_icon,
            content,
            footer,
            light,
            enabled,
            alignment,
            clicked,
            item,
            disclosure,
        } = self;
        let clickable = clicked.is_some();
        let interactive = clickable && enabled;
        let now = Instant::now();
        let state = window
            .use_keyed_state((id.clone(), "settings-card"), cx, |_, cx| {
                Rc::new(RefCell::new(CardState {
                    measured_width: None,
                    content_bounds: None,
                    focus: cx.focus_handle().tab_stop(true),
                    hovered: false,
                    pressed: false,
                    key_pressed: false,
                    chevron: None,
                    brush: BrushTransition::new(
                        settings_paint(light, if enabled { V::Normal } else { V::Disabled }).fill,
                        now,
                    )
                    .with_duration(Duration::from_millis(CARD_BRUSH_MS)),
                }))
            })
            .read(cx)
            .clone();
        let (width, focus, fill, border, text, desc, moving, chevron_frame) = {
            let mut s = state.borrow_mut();
            if !s.focus.is_focused(window) {
                s.key_pressed = false;
            }
            if !interactive || !window.is_window_active() {
                s.hovered = false;
                s.pressed = false;
                s.key_pressed = false;
            }
            let visual = if !enabled {
                V::Disabled
            } else if s.key_pressed || (s.pressed && s.hovered) {
                V::Pressed
            } else if s.hovered {
                V::PointerOver
            } else {
                V::Normal
            };
            let mut chevron_moving = false;
            let chevron_frame = disclosure.map(|(expanded, _)| {
                let (frame, moving) = ChevronTrack::update(
                    &mut s.chevron,
                    ChevronState::new(expanded, visual),
                    now,
                    cx.reduce_motion(),
                );
                chevron_moving = moving;
                frame
            });
            let paint = settings_paint(light, visual);
            let (fill, moving) =
                s.brush
                    .paint(paint.fill, now, cx.reduce_motion() || disclosure.is_some());
            (
                s.measured_width
                    .unwrap_or(f32::from(window.viewport_size().width)),
                s.focus.clone(),
                fill,
                paint.border,
                paint.text,
                paint.description,
                moving || chevron_moving,
                chevron_frame,
            )
        };
        if moving {
            window.request_animation_frame();
        }
        let show_focus =
            interactive && focus.is_focused(window) && window.last_input_was_keyboard();
        let position = arrangement(
            alignment,
            if disclosure.is_some() {
                width - CHEVRON_W - CHEVRON_MARGIN[2]
            } else {
                width
            },
        );
        let left = position == Arrangement::Left;
        let inline = position == Arrangement::Inline;
        let mut show_icon = !left && !matches!(position, Arrangement::Wrapped { icon: false });
        let has_icon = show_icon && icon.is_some();
        let has_header = !header.is_empty()
            || description_element.is_some()
            || description.as_ref().is_some_and(|d| !d.is_empty());
        show_icon &= has_icon;
        let [pad_l, pad_t, pad_r, pad_b] = if disclosure.is_some() {
            EXPANDER_HEADER_PADDING
        } else if item && clickable {
            CLICKABLE_ITEM_PADDING
        } else if item {
            ITEM_PADDING
        } else {
            CARD_PADDING
        };
        let [line_l, line_t, line_r, line_b] = if item { ITEM_BORDER } else { CARD_BORDER };
        let radius = if item { 0. } else { CORNER };
        let tweak_rounded = disclosure.is_some_and(|(_, show)| show);
        let card_id = id.clone();
        let measure = state.clone();
        let content_measure = state.clone();
        let hover = state.clone();
        let pressing = state.clone();
        let up = state.clone();
        let out = state.clone();
        let invoke = state.clone();
        let key_down = state.clone();
        let key_up = state.clone();
        let wrapping_indent = if has_icon {
            HEADER_ICON_MARGIN[0] + HEADER_ICON + HEADER_ICON_MARGIN[2]
        } else {
            0.
        };
        let text_block = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .whitespace_normal()
            .when(inline && content.is_some(), |e| e.mr(px(HEADER_MARGIN[2])))
            .when(!header.is_empty(), |e| e.child(header.clone()))
            .children(description_element)
            .when_some(description.filter(|v| !v.is_empty()), |e, v| {
                e.child(
                    div()
                        .text_color(desc)
                        .text_size(px(DESCRIPTION_FONT))
                        .line_height(px(16.))
                        .child(v),
                )
            });
        let title = div()
            .flex()
            .items_center()
            .min_w_0()
            .flex_1()
            .when(show_icon, |e| {
                e.children(icon.map(|icon| {
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .size(px(HEADER_ICON))
                        .ml(px(HEADER_ICON_MARGIN[0]))
                        .mr(px(HEADER_ICON_MARGIN[2]))
                        .when(bitmap_icon && !enabled, |e| {
                            e.opacity(BITMAP_DISABLED_ALPHA)
                        })
                        .child(icon)
                }))
            })
            .child(text_block);
        let content = content.map(|v| {
            div()
                .relative()
                .flex()
                .items_center()
                .when(!inline, |e| {
                    e.w_full()
                        .min_w_0()
                        .pl(px(wrapping_indent))
                        .when(!left && has_header, |e| e.mt(px(CONTENT_GAP)))
                })
                .when(inline, |e| e.flex_shrink_0())
                .child(v)
                .child(
                    canvas(
                        move |bounds, _, _| {
                            content_measure.borrow_mut().content_bounds = Some(bounds);
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
        });
        if content.is_none() {
            state.borrow_mut().content_bounds = None;
        }

        let mut block = div().flex().flex_col().flex_1().min_w_0();
        if inline {
            block = block.child(
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .when(!left, |e| e.child(title))
                    .children(content),
            );
        } else {
            block = block.when(!left, |e| e.child(title)).children(content);
        }
        let chevron = disclosure.is_some();
        let action = if let Some(frame) = chevron_frame {
            Some(expander_chevron(frame, text).into_any_element())
        } else if clickable && show_action_icon {
            action_icon.or_else(|| Some(symbol("\u{e974}", ACTION_ICON).into_any_element()))
        } else {
            None
        };
        let exposed = disclosure.map(|(expanded, _)| expanded);
        let mut root = div()
            .id(card_id)
            .relative()
            .w_full()
            .min_w(px(CARD_MIN_W))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .justify_center()
            .min_h(px(if item { ITEM_MIN_H } else { CARD_H }))
            .text_color(text)
            .text_size(px(14.))
            .line_height(px(20.))
            .rounded(px(radius))
            .when(tweak_rounded, |e| e.rounded_b(px(0.)))
            .border_l(px(line_l))
            .border_t(px(line_t))
            .border_r(px(line_r))
            .border_b(px(line_b))
            .when_some(exposed, |e, expanded| e.aria_expanded(expanded))
            .child(
                canvas(
                    move |bounds, window, _| {
                        let width = f32::from(bounds.size.width);
                        let mut measured = measure.borrow_mut();
                        if measured.measured_width != Some(width) {
                            measured.measured_width = Some(width);
                            window.request_animation_frame();
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        root = root.border_color(rgba(0)).child(control_chrome_edges(
            fill,
            border,
            radius,
            if tweak_rounded { 0. } else { radius },
            [line_l, line_t, line_r, line_b],
        ));
        root = root
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .pt(px(pad_t - line_t))
                    .pr(px(pad_r - line_r))
                    .pb(px(pad_b - line_b))
                    .pl(px(pad_l - line_l))
                    .child(block)
                    .when_some(action, |e, action| {
                        e.child(
                            div()
                                .id("action-icon")
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .when(chevron, |e| {
                                    e.w(px(CHEVRON_W))
                                        .h(px(CHEVRON_H))
                                        .mr(px(CHEVRON_MARGIN[2]))
                                })
                                .when(!chevron, |e| {
                                    e.size(px(ACTION_ICON)).ml(px(ACTION_ICON_MARGIN[0]))
                                })
                                .when_some(action_tooltip, |e, text| {
                                    e.tooltip(move |_, cx| {
                                        cx.new(|_| FluentTooltip::new(text.clone(), light)).into()
                                    })
                                })
                                .child(action),
                        )
                    }),
            )
            .children(footer);
        if interactive {
            root.role(Role::Button)
                .aria_label(header.clone())
                .track_focus(&focus)
                .tab_stop(true)
                .when(show_focus, |e| {
                    e.child(focus_outline(light, FOCUS_MARGIN, FOCUS_MARGIN))
                })
                .on_hover(move |over, w, _| {
                    hover.borrow_mut().hovered = *over;
                    w.refresh();
                })
                .on_mouse_down(MouseButton::Left, move |_, w, _| {
                    pressing.borrow_mut().pressed = true;
                    w.refresh();
                })
                .on_mouse_up(MouseButton::Left, move |_, w, _| {
                    up.borrow_mut().pressed = false;
                    w.refresh();
                })
                .on_mouse_up_out(MouseButton::Left, move |_, w, _| {
                    out.borrow_mut().pressed = false;
                    w.refresh();
                })
                .on_key_down(move |event, w, _| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        key_down.borrow_mut().key_pressed = true;
                        w.refresh();
                    }
                })
                .on_key_up(move |event, w, _| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        key_up.borrow_mut().key_pressed = false;
                        w.refresh();
                    }
                })
                .when_some(clicked, |e, f| {
                    e.on_click(move |event, w, cx| {
                        // Embedded controls own their pointer/keyboard input independently.
                        let in_content = invoke
                            .borrow()
                            .content_bounds
                            .is_some_and(|b| b.contains(&event.position()));
                        let from_header = match event {
                            ClickEvent::Mouse(_) => !in_content,
                            _ => focus.is_focused(w),
                        };
                        if from_header {
                            f(event, w, cx);
                        }
                    })
                })
        } else {
            root.role(Role::Group).aria_label(header)
        }
    }
}

impl RenderOnce for SettingsCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.header(window, cx)
    }
}

fn symbol(glyph: &'static str, size: f32) -> Div {
    div()
        .font(Font {
            fallbacks: Some(FontFallbacks::from_fonts(vec!["Segoe MDL2 Assets".into()])),
            ..font("Segoe Fluent Icons")
        })
        .text_size(px(size))
        .line_height(px(size))
        .child(glyph)
}

struct ExpanderState {
    expanded: bool,
    body: Motion,
    measured_height: Option<f32>,
}

/// The Toolkit compound row with a right-hand action slot and a collapsible
/// collection of subordinate SettingsCards.
#[derive(IntoElement)]
pub struct SettingsExpander {
    header: SettingsCard,
    items: Vec<SettingsCard>,
    items_header: Option<AnyElement>,
    items_footer: Option<AnyElement>,
    expanded: Option<bool>,
    initial: bool,
    changed: Option<Changed>,
}

impl SettingsExpander {
    pub fn new(id: impl Into<ElementId>, header: impl Into<SharedString>) -> Self {
        Self {
            header: SettingsCard::new(id, header),
            items: Vec::new(),
            items_header: None,
            items_footer: None,
            expanded: None,
            initial: false,
            changed: None,
        }
    }
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.header = self.header.description(description);
        self
    }
    pub fn header_icon(mut self, icon: impl IntoElement) -> Self {
        self.header = self.header.header_icon(icon);
        self
    }
    pub fn bitmap_header_icon(mut self, icon: impl IntoElement) -> Self {
        self.header = self.header.bitmap_header_icon(icon);
        self
    }
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.header = self.header.content(content);
        self
    }
    pub fn toggle_switch(mut self, switch: ToggleSwitch) -> Self {
        self.header = self.header.toggle_switch(switch);
        self
    }
    pub fn item(mut self, item: SettingsCard) -> Self {
        self.items.push(item);
        self
    }
    pub fn items_header(mut self, header: impl IntoElement) -> Self {
        self.items_header = Some(header.into_any_element());
        self
    }
    pub fn items_footer(mut self, footer: impl IntoElement) -> Self {
        self.items_footer = Some(footer.into_any_element());
        self
    }
    pub fn light_theme(mut self, light: bool) -> Self {
        self.header = self.header.light_theme(light);
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.header = self.header.enabled(enabled);
        self
    }
    pub fn default_expanded(mut self, expanded: bool) -> Self {
        self.initial = expanded;
        self
    }
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }
    pub fn on_expanded_changed(
        mut self,
        changed: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.changed = Some(Box::new(changed));
        self
    }
}

impl RenderOnce for SettingsExpander {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = Instant::now();
        let initial = self.expanded.unwrap_or(self.initial);
        let id = self.header.id.clone();
        let state = window
            .use_keyed_state((id.clone(), "settings-expander"), cx, |_, _| {
                Rc::new(RefCell::new(ExpanderState {
                    expanded: initial,
                    body: Motion::new(f32::from(initial), now),
                    measured_height: None,
                }))
            })
            .read(cx)
            .clone();
        let reduced = cx.reduce_motion();
        let (expanded, show, progress, measured) = {
            let mut s = state.borrow_mut();
            let expanded = self.expanded.unwrap_or(s.expanded);
            let spec = if expanded {
                EXPANDER_OPEN
            } else {
                EXPANDER_CLOSE
            };
            let (progress, moving) = s.body.apply(spec, now, reduced);
            if moving {
                window.request_animation_frame();
            }
            (expanded, expanded || moving, progress, s.measured_height)
        };
        let light = self.header.light;
        let choose = state.clone();
        let controlled = self.expanded.is_some();
        let changed = self.changed.take();
        let mut header =
            self.header
                .action_tooltip("Show all settings")
                .on_click(move |_, w, cx| {
                    if !controlled {
                        choose.borrow_mut().expanded = !expanded;
                    }
                    if let Some(f) = &changed {
                        f(!expanded, w, cx);
                    }
                    w.refresh();
                });
        header.id = "header".into();
        header.disclosure = Some((expanded, show));
        let mut root = div()
            .id(id)
            .w_full()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(header);
        if show {
            let [l, t, r, b] = EXPANDER_CONTENT_BORDER;
            let border = expander_border(light);
            let content = div()
                .relative()
                .flex()
                .flex_col()
                .w_full()
                .flex_shrink_0()
                .min_h(px(EXPANDER_CONTENT_MIN_H))
                .rounded_b(px(CORNER))
                .overflow_hidden()
                .border_l(px(l))
                .border_t(px(t))
                .border_r(px(r))
                .border_b(px(b))
                .border_color(border)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .mt(px(EXPANDER_CONTENT_MARGIN[1]))
                        .children(self.items_header)
                        .children(self.items.into_iter().map(|mut card| {
                            card.item = true;
                            card.light = light;
                            card
                        }))
                        .children(self.items_footer),
                )
                .child(
                    canvas(
                        move |bounds, w, _| {
                            let mut s = state.borrow_mut();
                            let height = f32::from(bounds.size.height);
                            if s.measured_height != Some(height) {
                                s.measured_height = Some(height);
                                w.request_animation_frame();
                            }
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                );
            root = root.child(
                div()
                    .relative()
                    .w_full()
                    .overflow_hidden()
                    .when(progress < 1. || !expanded, |el| {
                        el.h(px(measured.unwrap_or(0.) * progress))
                    })
                    .child(content.mt(px(-measured.unwrap_or(0.) * (1. - progress)))),
            );
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wraps_at_both_toolkit_breakpoints() {
        assert_eq!(
            arrangement(SettingsContentAlignment::Right, 477.),
            Arrangement::Inline
        );
        assert_eq!(
            arrangement(SettingsContentAlignment::Right, 476.),
            Arrangement::Wrapped { icon: true }
        );
        assert_eq!(
            arrangement(SettingsContentAlignment::Right, 286.),
            Arrangement::Wrapped { icon: false }
        );
        assert_eq!(
            arrangement(SettingsContentAlignment::Vertical, 200.),
            Arrangement::Wrapped { icon: true }
        );
        assert_eq!(
            arrangement(SettingsContentAlignment::Left, 720.),
            Arrangement::Left
        );
    }
    #[test]
    fn chevron_selects_generated_hover_and_pressed_tracks() {
        let off = ChevronState::new(false, V::Normal);
        let hover = ChevronState::new(false, V::PointerOver);
        let press = ChevronState::new(false, V::Pressed);
        let on_hover = ChevronState::new(true, V::PointerOver);
        assert!(off.segment(hover).is_some());
        assert!(hover.segment(press).is_some());
        assert!(press.segment(on_hover).is_some());
    }
    #[test]
    fn body_retargets_using_toolkit_curves() {
        let now = Instant::now();
        let mut body = Motion::new(0., now);
        assert_eq!(EXPANDER_OPEN.duration_ms, 333);
        assert_eq!(EXPANDER_CLOSE.duration_ms, 167);
        assert_eq!(body.apply(EXPANDER_OPEN, now, false), (0., true));
        let mid = now + Duration::from_millis(100);
        let p = body.value(mid).0;
        assert!(p > 0. && p < 1.);
        assert_eq!(body.apply(EXPANDER_CLOSE, mid, false), (p, true));
        assert_eq!(body.apply(EXPANDER_CLOSE, mid, true), (0., false));
    }
}
