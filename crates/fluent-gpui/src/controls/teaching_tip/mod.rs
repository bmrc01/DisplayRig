//! WinUI 3 `TeachingTip` targeted and non-targeted callout overlay.
use crate::controls::flyout::{
    DismissReason, FlyoutAnchor, OVERLAY_PRIORITY, OnDismiss, OverlayMotion, OverlayMotionFrame,
    SharedOverlayState, flyout_surface_colors, size_changed, viewport_container,
};
use crate::generated::control_resources::OVERLAY_CORNER_RADIUS;
use crate::primitives::colors::system_fallback_accent;
use crate::primitives::flyout_placement::{
    BeakSide, FlyoutPlacementMode, MajorPlacement, PlacementResult, place_around_target_with_gap,
    resolve_beak,
};
use crate::{Button, ButtonTheme, ButtonVariant};
use gpui::{
    AnchoredPositionMode, AnyElement, App, Bounds, ClickEvent, ElementId, FocusHandle, Font,
    FontFallbacks, FontWeight, IntoElement, PathBuilder, Pixels, Rgba, Role, SharedString, Window,
    anchored, canvas, deferred, div, font, point, prelude::*, px, size,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

const DEFAULT_MAX_WIDTH: f32 = 336.0;
const DEFAULT_MIN_WIDTH: f32 = 256.0;
const BEAK_HALF: f32 = 8.0;
const BEAK_DEPTH: f32 = 8.0;
const BEAK_GAP: f32 = BEAK_DEPTH + 2.0;
const NON_TARGETED_MARGIN: f32 = 20.0;

type TipClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

struct TipButton {
    label: SharedString,
    variant: ButtonVariant,
    on_click: TipClick,
}

fn close_icon_font() -> Font {
    Font {
        fallbacks: Some(FontFallbacks::from_fonts(vec!["Segoe MDL2 Assets".into()])),
        ..font("Segoe Fluent Icons")
    }
}

/// A WinUI 3 `TeachingTip` contextual callout with optional anchor target,
/// computed beak/tail, elevation shadow, light-dismiss, and action buttons.
#[derive(IntoElement)]
pub struct TeachingTip {
    id: ElementId,
    target: Option<FlyoutAnchor>,
    placement: FlyoutPlacementMode,
    title: SharedString,
    subtitle: SharedString,
    badge: Option<SharedString>,
    icon: Option<AnyElement>,
    hero_content: Option<AnyElement>,
    action_button: Option<TipButton>,
    close_button: Option<TipButton>,
    footer: Option<AnyElement>,
    show_close_x: Option<bool>,
    light_dismiss: bool,
    preserve_focus: bool,
    initial_focus: Option<FocusHandle>,
    open: bool,
    light: bool,
    accent: Option<Rgba>,
    max_width: Pixels,
    on_dismiss: Option<OnDismiss>,
}

impl TeachingTip {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            target: None,
            placement: FlyoutPlacementMode::Bottom,
            title: "".into(),
            subtitle: "".into(),
            badge: None,
            icon: None,
            hero_content: None,
            action_button: None,
            close_button: None,
            footer: None,
            show_close_x: None,
            light_dismiss: false,
            preserve_focus: true,
            initial_focus: None,
            open: false,
            light: false,
            accent: None,
            max_width: px(DEFAULT_MAX_WIDTH),
            on_dismiss: None,
        }
    }

    pub fn target(mut self, anchor: &FlyoutAnchor) -> Self {
        self.target = Some(anchor.clone());
        self
    }

    pub fn placement(mut self, placement: FlyoutPlacementMode) -> Self {
        self.placement = placement;
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = title.into();
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = subtitle.into();
        self
    }

    /// Optional step badge displayed alongside the header (e.g. "1 of 3").
    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    pub fn icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(icon.into_any_element());
        self
    }

    pub fn hero_content(mut self, hero: impl IntoElement) -> Self {
        self.hero_content = Some(hero.into_any_element());
        self
    }

    pub fn action_button(
        mut self,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.action_button = Some(TipButton {
            label: label.into(),
            variant: ButtonVariant::Accent,
            on_click: Rc::new(on_click),
        });
        self
    }

    pub fn close_button(
        mut self,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.close_button = Some(TipButton {
            label: label.into(),
            variant: ButtonVariant::Standard,
            on_click: Rc::new(on_click),
        });
        self
    }

    /// Supply custom footer controls (e.g. Back / Next / Done in a guided tour).
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    pub fn show_close_x(mut self, show: bool) -> Self {
        self.show_close_x = Some(show);
        self
    }

    pub fn light_dismiss(mut self, enabled: bool) -> Self {
        self.light_dismiss = enabled;
        self
    }

    /// Keep keyboard focus on the page when opening (default `true` for automatic tips).
    /// Set `false` for user-initiated tours where focus should move into the tip.
    pub fn preserve_focus(mut self, preserve: bool) -> Self {
        self.preserve_focus = preserve;
        self
    }

    pub fn initial_focus(mut self, focus: &FocusHandle) -> Self {
        self.initial_focus = Some(focus.clone());
        self
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn light_theme(mut self, light: bool) -> Self {
        self.light = light;
        self
    }

    pub fn with_accent(mut self, accent: Rgba) -> Self {
        self.accent = Some(accent);
        self
    }

    pub fn max_width(mut self, width: Pixels) -> Self {
        self.max_width = width;
        self
    }

    pub fn on_dismiss(
        mut self,
        handler: impl Fn(DismissReason, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

fn non_targeted_placement(desired: gpui::Size<Pixels>, container: Bounds<Pixels>) -> PlacementResult {
    let clamped = size(
        desired.width.min(container.size.width).max(px(1.)),
        desired.height.min(container.size.height).max(px(1.)),
    );
    let x = (container.right() - clamped.width - px(NON_TARGETED_MARGIN)).max(container.left());
    let y = (container.bottom() - clamped.height - px(NON_TARGETED_MARGIN)).max(container.top());
    PlacementResult {
        bounds: Bounds::new(point(x, y), clamped),
        major: MajorPlacement::Full,
    }
}

fn paint_beak(
    window: &mut Window,
    card_bounds: Bounds<Pixels>,
    side: BeakSide,
    center: f32,
    fill: Rgba,
    stroke: Rgba,
) {
    let overlap = 1.5;
    let (p_start, p_tip, p_end, b_start, b_end) = match side {
        BeakSide::Top => {
            let y = card_bounds.top();
            let cx = card_bounds.left() + px(center);
            (
                point(cx - px(BEAK_HALF), y + px(0.5)),
                point(cx, y - px(BEAK_DEPTH)),
                point(cx + px(BEAK_HALF), y + px(0.5)),
                point(cx - px(BEAK_HALF), y + px(overlap)),
                point(cx + px(BEAK_HALF), y + px(overlap)),
            )
        }
        BeakSide::Bottom => {
            let y = card_bounds.bottom();
            let cx = card_bounds.left() + px(center);
            (
                point(cx - px(BEAK_HALF), y - px(0.5)),
                point(cx, y + px(BEAK_DEPTH)),
                point(cx + px(BEAK_HALF), y - px(0.5)),
                point(cx - px(BEAK_HALF), y - px(overlap)),
                point(cx + px(BEAK_HALF), y - px(overlap)),
            )
        }
        BeakSide::Left => {
            let x = card_bounds.left();
            let cy = card_bounds.top() + px(center);
            (
                point(x + px(0.5), cy - px(BEAK_HALF)),
                point(x - px(BEAK_DEPTH), cy),
                point(x + px(0.5), cy + px(BEAK_HALF)),
                point(x + px(overlap), cy - px(BEAK_HALF)),
                point(x + px(overlap), cy + px(BEAK_HALF)),
            )
        }
        BeakSide::Right => {
            let x = card_bounds.right();
            let cy = card_bounds.top() + px(center);
            (
                point(x - px(0.5), cy - px(BEAK_HALF)),
                point(x + px(BEAK_DEPTH), cy),
                point(x - px(0.5), cy + px(BEAK_HALF)),
                point(x - px(overlap), cy - px(BEAK_HALF)),
                point(x - px(overlap), cy + px(BEAK_HALF)),
            )
        }
    };
    let mut fill_path = PathBuilder::fill();
    fill_path.move_to(b_start);
    fill_path.line_to(p_tip);
    fill_path.line_to(b_end);
    fill_path.close();
    if let Ok(path) = fill_path.build() {
        window.paint_path(path, fill);
    }

    let mut stroke_path = PathBuilder::stroke(px(1.));
    stroke_path.move_to(p_start);
    stroke_path.line_to(p_tip);
    stroke_path.line_to(p_end);
    if let Ok(path) = stroke_path.build() {
        window.paint_path(path, stroke);
    }
}

impl RenderOnce for TeachingTip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| {
            RefCell::new(SharedOverlayState::new(cx))
        });

        let now = Instant::now();
        let reduced = cx.reduce_motion();
        let preserve_focus = self.preserve_focus;
        let (visible_now, focus_to_set) = {
            let mut st = state.read(cx).borrow_mut();
            let mut focus_to_set = None;
            if self.open && !st.was_open {
                st.was_open = true;
                st.pending_dismiss = None;
                st.dismiss_queued = false;
                st.previous_focus = (!preserve_focus).then(|| window.focused(cx)).flatten();
                st.motion = Some(OverlayMotion::opening(now, reduced));
                if !preserve_focus {
                    focus_to_set = Some(
                        self.initial_focus
                            .clone()
                            .unwrap_or_else(|| st.focus.clone()),
                    );
                }
            } else if !self.open && st.was_open {
                st.was_open = false;
                st.pending_dismiss = None;
                st.dismiss_queued = false;
                st.motion = None;
                st.previous_focus = None;
            }
            (self.open || st.pending_dismiss.is_some(), focus_to_set)
        };
        if let Some(target_focus) = focus_to_set {
            window.defer(cx, move |w, cx| {
                target_focus.focus(w, cx);
            });
        }

        if let Some(target) = &self.target {
            target.set_watched(visible_now);
            if visible_now {
                target.begin_frame();
            }
        }
        if !visible_now {
            return div().into_any_element();
        }

        let container = viewport_container(window);
        let target_bounds = self
            .target
            .as_ref()
            .and_then(|anchor| anchor.bounds_in(window));
        let measured = state.read(cx).borrow().measured;
        let desired = measured
            .unwrap_or_else(|| size(self.max_width.min(container.size.width), px(140.)));
        let target_visible = target_bounds.is_some_and(|t| {
            t.right() > container.left()
                && t.left() < container.right()
                && t.bottom() > container.top()
                && t.top() < container.bottom()
        });
        let placed = match target_bounds.filter(|_| target_visible) {
            Some(target) => {
                place_around_target_with_gap(self.placement, target, desired, container, BEAK_GAP)
            }
            None => non_targeted_placement(desired, container),
        };
        let beak = target_bounds.and_then(|target| {
            resolve_beak(placed, target, container, OVERLAY_CORNER_RADIUS, BEAK_HALF)
        });
        // Wait 1 frame for measurement before showing to avoid initial jump.
        let ready = measured.is_some();

        let (frame, closing, popup_focus, deferred_dismiss) = {
            let mut st = state.read(cx).borrow_mut();
            let closing = st.pending_dismiss.is_some();
            let frame = st.motion.as_mut().map_or(
                OverlayMotionFrame {
                    opacity: 1.,
                    offset: point(px(0.), px(0.)),
                    animating: false,
                    finished_closing: false,
                },
                |m| m.sample(placed.major, now, reduced),
            );
            let mut deferred_dismiss = None;
            if frame.finished_closing && !st.dismiss_queued {
                st.dismiss_queued = true;
                let dismissed = st.pending_dismiss.take();
                let previous = st.previous_focus.take();
                st.was_open = false;
                st.motion = None;
                if let Some((reason, restore)) = dismissed {
                    deferred_dismiss = Some((reason, restore, previous, self.on_dismiss.clone()));
                }
            }
            (frame, closing, st.focus.clone(), deferred_dismiss)
        };
        if let Some((reason, restore, previous, on_dismiss)) = deferred_dismiss {
            window.defer(cx, move |w, cx| {
                if restore && let Some(prev) = previous {
                    prev.focus(w, cx);
                }
                if let Some(cb) = on_dismiss {
                    cb(reason, w, cx);
                }
            });
        }

        if frame.animating {
            window.request_animation_frame();
        }

        let (bg, border, fg) = flyout_surface_colors(self.light);
        let subtitle_color = Rgba {
            a: fg.a * 0.9,
            ..fg
        };
        let accent = self
            .accent
            .unwrap_or_else(|| system_fallback_accent(self.light));
        let button_theme = (if self.light {
            ButtonTheme::light()
        } else {
            ButtonTheme::dark()
        })
        .with_accent(accent);
        let max_w = self.max_width.min(container.size.width);
        let min_w = px(DEFAULT_MIN_WIDTH).min(max_w);
        let max_h = container.size.height;
        let opacity = if ready { frame.opacity } else { 0. };

        let close_x_state = state.clone();
        let out_state = state.clone();
        let key_state = state.clone();
        let measure_state = state.clone();
        let target_for_out = self.target.clone();
        let light_dismiss = self.light_dismiss;
        let has_default_buttons = self.action_button.is_some() || self.close_button.is_some();
        // Match WinUI 3: top-right X shows by default only when no footer CloseButton is set.
        let show_close_x = self
            .show_close_x
            .unwrap_or(self.close_button.is_none() && self.footer.is_none());

        let header = div()
            .flex()
            .items_start()
            .gap_3()
            .when_some(self.icon, |el, icon| el.child(div().pt(px(2.)).child(icon)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .when_some(self.badge, |el, badge| {
                        el.child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(accent)
                                .mb(px(2.))
                                .child(badge),
                        )
                    })
                    .when(!self.title.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.title.clone()),
                        )
                    })
                    .when(!self.subtitle.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .text_color(subtitle_color)
                                .child(self.subtitle),
                        )
                    }),
            )
            .when(show_close_x, |el| {
                el.child(
                    Button::new((self.id.clone(), "close-x"), "")
                        .variant(ButtonVariant::Subtle)
                        .theme(button_theme)
                        .enabled(!closing)
                        .icon(
                            div()
                                .font(close_icon_font())
                                .text_size(px(12.))
                                .line_height(px(12.))
                                .child("\u{e711}"),
                        )
                        .customize(|el| {
                            el.w(px(28.))
                                .h(px(28.))
                                .px_0()
                                .py_0()
                                .mt(px(-4.))
                                .mr(px(-6.))
                                .aria_label(rust_i18n::t!("close").into_owned())
                        })
                        .on_click(move |_, window, cx| {
                            close_x_state.read(cx).borrow_mut().begin_dismiss(
                                DismissReason::CloseButton,
                                true,
                                Instant::now(),
                            );
                            window.refresh();
                        }),
                )
            });

        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .p(px(14.))
            .child(header)
            .when_some(self.footer, |el, footer| el.child(footer))
            .when(has_default_buttons, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when_some(self.action_button, |row, btn| {
                            let cb = btn.on_click;
                            row.child(
                                Button::new((self.id.clone(), "action-btn"), btn.label)
                                    .variant(btn.variant)
                                    .theme(button_theme)
                                    .enabled(!closing)
                                    .customize(|el| el.flex_1())
                                    .on_click(move |e, w, cx| cb(e, w, cx)),
                            )
                        })
                        .when_some(self.close_button, |row, btn| {
                            let cb = btn.on_click;
                            row.child(
                                Button::new((self.id.clone(), "close-btn"), btn.label)
                                    .variant(btn.variant)
                                    .theme(button_theme)
                                    .enabled(!closing)
                                    .customize(|el| el.flex_1())
                                    .on_click(move |e, w, cx| cb(e, w, cx)),
                            )
                        }),
                )
            });

        let beak_fill = bg;
        let beak_stroke = border;

        let card = div()
            .id((self.id.clone(), "tip-card"))
            .role(Role::Dialog)
            .aria_label(self.title)
            .track_focus(&popup_focus)
            .relative()
            .min_w(min_w)
            .max_w(max_w)
            .max_h(max_h)
            .rounded(px(OVERLAY_CORNER_RADIUS))
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_color(fg)
            .font_family("Segoe UI Variable Text")
            .shadow_xl()
            .opacity(opacity)
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let mut st = measure_state.read(cx).borrow_mut();
                        if st
                            .measured
                            .is_none_or(|prev| size_changed(prev, bounds.size))
                        {
                            st.measured = Some(bounds.size);
                            // GPUI ignores `window.refresh()` during prepaint; schedule next frame.
                            window.request_animation_frame();
                        }
                    },
                    move |bounds, (), window, _| {
                        if ready && let Some((side, center)) = beak {
                            paint_beak(window, bounds, side, center, beak_fill, beak_stroke);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .id((self.id.clone(), "tip-scroll"))
                    .w_full()
                    .max_h(max_h)
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .flex()
                    .flex_col()
                    .when_some(self.hero_content, |el, hero| {
                        el.child(
                            div()
                                .w_full()
                                .overflow_hidden()
                                .rounded_t(px(OVERLAY_CORNER_RADIUS - 1.))
                                .child(hero),
                        )
                    })
                    .child(body),
            )
            .when(!closing, |el| {
                el.occlude()
                    .on_mouse_down_out(move |event, window, cx| {
                        let on_target = target_for_out
                            .as_ref()
                            .is_some_and(|anchor| anchor.contains_in(window, event.position));
                        if light_dismiss && !on_target {
                            out_state.read(cx).borrow_mut().begin_dismiss(
                                DismissReason::LightDismiss,
                                false,
                                Instant::now(),
                            );
                            window.refresh();
                        }
                    })
                    .on_key_down(move |event, window, cx| {
                        if event.keystroke.key == "escape" {
                            key_state.read(cx).borrow_mut().begin_dismiss(
                                DismissReason::Escape,
                                true,
                                Instant::now(),
                            );
                            cx.stop_propagation();
                            window.refresh();
                        }
                    })
            });

        let pos = point(
            placed.bounds.origin.x + frame.offset.x,
            placed.bounds.origin.y + frame.offset.y,
        );
        deferred(
            anchored()
                .position_mode(AnchoredPositionMode::Window)
                .position(pos)
                .child(card),
        )
        .with_priority(OVERLAY_PRIORITY)
        .into_any_element()
    }
}
