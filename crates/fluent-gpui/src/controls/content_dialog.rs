use crate::generated::control_resources::{
    DIALOG_GAP, DIALOG_INSET, DIALOG_MAX_H, DIALOG_MAX_W, DIALOG_MIN_H, DIALOG_MIN_W,
    DIALOG_SEPARATOR_BOTTOM, DIALOG_TITLE_BOTTOM, DIALOG_TITLE_LINES, DIALOG_TITLE_SIZE,
    DIALOG_TITLE_WEIGHT, dialog_motion_specs, surfaces,
};
use crate::primitives::colors::primary;
use crate::primitives::motion::Motion;
use gpui::{
    AnyElement, App, ElementId, FocusHandle, IntoElement, Role, SharedString, Window, div, point,
    prelude::*, px,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogAction {
    Primary,
    Secondary,
    Close,
}
type OnDialog = Rc<dyn Fn(DialogAction, &mut Window, &mut App)>;

// ContentDialog_themeresources.xaml, DialogShowingStates (68e78f22).
// GPUI has no subtree scale transform. Expand the centered frame around
// the content instead, keeping glyphs and control hit targets at native size.
fn dialog_motion(since: Instant, now: Instant, closing: bool, reduced: bool) -> (f32, f32, bool) {
    let [(scale, scaling), (opacity, fading)] = dialog_motion_specs(closing).map(|(from, spec)| {
        if reduced {
            (spec.target, false)
        } else {
            Motion { from, spec, since }.value(now)
        }
    });
    (opacity, scale, scaling || fading)
}

struct DialogState {
    root: FocusHandle,
    commands: [FocusHandle; 3],
    previous: Option<FocusHandle>,
    opened: Instant,
    closing: Option<(DialogAction, Instant)>,
    callback_queued: bool,
}

fn dialog_accent(
    default: Option<DialogAction>,
    focused: Option<DialogAction>,
    action: DialogAction,
) -> bool {
    default == Some(action) && focused.is_none_or(|focus| focus == action)
}

#[derive(IntoElement)]
pub struct ContentDialog {
    id: ElementId,
    title: SharedString,
    content: AnyElement,
    labels: [SharedString; 3],
    default: Option<DialogAction>,
    primary_enabled: bool,
    auto_close_primary: bool,
    initial_focus: Option<FocusHandle>,
    command_focus: [Option<FocusHandle>; 3],
    manage_tab: bool,
    standalone: bool,
    theme: Option<crate::ButtonTheme>,
    light: bool,
    on_action: OnDialog,
}
impl ContentDialog {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        content: impl IntoElement,
        on_action: impl Fn(DialogAction, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            content: content.into_any_element(),
            labels: [
                rust_i18n::t!("ok").into_owned().into(),
                "".into(),
                rust_i18n::t!("cancel").into_owned().into(),
            ],
            default: None,
            primary_enabled: true,
            auto_close_primary: true,
            initial_focus: None,
            command_focus: [None, None, None],
            manage_tab: true,
            standalone: false,
            theme: None,
            light: false,
            on_action: Rc::new(on_action),
        }
    }
    /// An empty label hides that command. Escape still reports Close.
    pub fn labels(
        mut self,
        primary: impl Into<SharedString>,
        close: impl Into<SharedString>,
    ) -> Self {
        self.labels[0] = primary.into();
        self.labels[2] = close.into();
        self
    }
    pub fn secondary_label(mut self, label: impl Into<SharedString>) -> Self {
        self.labels[1] = label.into();
        self
    }
    pub fn default_button(mut self, action: DialogAction) -> Self {
        self.default = Some(action);
        self
    }
    pub fn primary_enabled(mut self, enabled: bool) -> Self {
        self.primary_enabled = enabled;
        self
    }
    /// Let the host keep the dialog open when a primary action fails validation.
    pub fn auto_close_primary(mut self, enabled: bool) -> Self {
        self.auto_close_primary = enabled;
        self
    }
    pub fn initial_focus(mut self, handle: &FocusHandle) -> Self {
        self.initial_focus = Some(handle.clone());
        self
    }
    pub fn command_focus(mut self, action: DialogAction, handle: &FocusHandle) -> Self {
        self.command_focus[action as usize] = Some(handle.clone());
        self
    }
    pub fn manage_tab(mut self, enabled: bool) -> Self {
        self.manage_tab = enabled;
        self
    }
    /// Fill a dedicated popup window. Windows supplies the outer shadow.
    pub fn standalone(mut self) -> Self {
        self.standalone = true;
        self
    }
    pub fn button_theme(mut self, theme: crate::ButtonTheme) -> Self {
        self.theme = Some(theme);
        self
    }
    pub fn light_theme(mut self, light: bool) -> Self {
        self.light = light;
        self
    }
}

impl RenderOnce for ContentDialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use crate::{Button, ButtonTheme, ButtonVariant};
        use gpui::{AnchoredPositionMode, anchored, deferred};

        let actions = [
            DialogAction::Primary,
            DialogAction::Secondary,
            DialogAction::Close,
        ];
        let shown = self.labels.each_ref().map(|label| !label.is_empty());
        let enabled = [self.primary_enabled, true, true];
        let default = self
            .default
            .filter(|action| shown[*action as usize] && enabled[*action as usize]);
        let requested_focus = self.initial_focus.clone();
        let manage_tab = self.manage_tab;
        let state = window.use_keyed_state(self.id.clone(), cx, |window, cx| {
            let root = cx.focus_handle().tab_index(isize::MIN);
            let commands = actions.map(|_| cx.focus_handle().tab_index(isize::MIN));
            let initial = root.clone();
            let buttons = commands.clone();
            // ContentDialog_Partial.cpp::SetInitialFocusElement: content,
            // then the default command, then the first visible command.
            window.on_next_frame(move |w, cx| {
                if let Some(handle) = requested_focus {
                    handle.focus(w, cx);
                    return;
                }
                initial.focus(w, cx);
                w.focus_next(cx);
                if !initial.contains_focused(w, cx) {
                    initial.focus(w, cx);
                } else if let Some(action) = default
                    && buttons.iter().any(|button| button.contains_focused(w, cx))
                {
                    buttons[action as usize].focus(w, cx);
                    w.focus_next(cx);
                }
            });
            RefCell::new(DialogState {
                root,
                commands,
                previous: window.focused(cx),
                opened: Instant::now(),
                closing: None,
                callback_queued: false,
            })
        });
        let data = state.read(cx).borrow();
        let root = data.root.clone();
        let commands = data.commands.clone();
        let focused = actions
            .into_iter()
            .find(|action| commands[*action as usize].contains_focused(window, cx));
        let closing = data.closing;
        let callback_queued = data.callback_queued;
        let since = closing.map_or(data.opened, |(_, time)| time);
        let (opacity, scale, moving) = if self.standalone {
            (1., 1., false)
        } else {
            dialog_motion(since, Instant::now(), closing.is_some(), cx.reduce_motion())
        };
        drop(data);
        if moving {
            window.request_animation_frame();
        } else if let Some((action, _)) = closing
            && !callback_queued
        {
            let callback = self.on_action.clone();
            let mut data = state.read(cx).borrow_mut();
            data.callback_queued = true;
            let previous = data.previous.take();
            window.on_next_frame(move |w, cx| {
                if let Some(previous) = previous {
                    previous.focus(w, cx);
                }
                callback(action, w, cx);
            });
        }
        let primary_callback = self.on_action.clone();
        let auto_close_primary = self.auto_close_primary;
        let finish: OnDialog = Rc::new(move |action, w, cx| {
            if action == DialogAction::Primary && !auto_close_primary {
                primary_callback(action, w, cx);
                return;
            }
            let mut data = state.read(cx).borrow_mut();
            if data.closing.is_none() {
                data.closing = Some((action, Instant::now()));
                w.refresh();
            }
        });
        let theme = self.theme.unwrap_or_else(|| {
            if self.light {
                ButtonTheme::light()
            } else {
                ButtonTheme::dark()
            }
        });
        // A single visible button occupies the right half of CommandSpace.
        let count = shown.into_iter().filter(|show| *show).count();
        let last = shown
            .iter()
            .rposition(|show| *show)
            .map(|index| commands[index].clone());
        let mut row = div()
            .flex()
            .flex_shrink_0()
            .gap(px(DIALOG_GAP))
            .p(px(DIALOG_INSET));
        if count == 1 {
            row = row.child(div().flex_1());
        }
        for (i, label) in self.labels.into_iter().enumerate() {
            if label.is_empty() {
                continue;
            }
            let action = actions[i];
            let style = if dialog_accent(default, focused, action) {
                ButtonVariant::Accent
            } else {
                ButtonVariant::Standard
            };
            let click = finish.clone();
            row = row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .track_focus(&commands[i])
                    .tab_group()
                    .tab_index(i as isize + 1)
                    .tab_stop(false)
                    .child(
                        Button::new(("dialog-command", i), label)
                            .theme(theme)
                            .variant(style)
                            .enabled(enabled[i])
                            .when_some(self.command_focus[i].as_ref(), |button, handle| {
                                button.focus(handle)
                            })
                            .on_click(move |_, w, cx| click(action, w, cx)),
                    ),
            );
        }

        let [_, body, border, separator] = surfaces(self.light);
        let colors = crate::MaterialTokens::for_theme(self.light);
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width).min(DIALOG_MAX_W);
        let height = f32::from(viewport.height).min(DIALOG_MAX_H);
        let dx = (scale - 1.) * DIALOG_MIN_W / 2.;
        let dy = (scale - 1.) * DIALOG_MIN_H / 2.;
        let panel = div()
            .when(self.standalone, |el| el.size_full())
            .when(!self.standalone, |el| {
                el.min_w(px((DIALOG_MIN_W * scale).min(width)))
                    .max_w(px(width))
                    .min_h(px((DIALOG_MIN_H * scale).min(height)))
                    .max_h(px(height))
                    .shadow_lg()
            })
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(body)
            .text_color(primary(self.light))
            .text_size(px(14.))
            .line_height(px(20.))
            .whitespace_normal()
            .child(
                div()
                    .id("dialog-content")
                    .flex_grow(1.)
                    .min_h_0()
                    .overflow_y_scroll()
                    .bg(colors.dialog_top)
                    .border_b(px(DIALOG_SEPARATOR_BOTTOM))
                    .border_color(separator)
                    .px(px(DIALOG_INSET + dx))
                    .pt(px(DIALOG_INSET + dy))
                    .pb(px(DIALOG_INSET))
                    .flex()
                    .flex_col()
                    .gap(px(DIALOG_TITLE_BOTTOM))
                    .when(!self.title.is_empty(), |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(DIALOG_TITLE_SIZE))
                                .line_height(px(28.))
                                .font_weight(DIALOG_TITLE_WEIGHT)
                                .line_clamp(DIALOG_TITLE_LINES)
                                .child(self.title.clone()),
                        )
                    })
                    .child(div().flex_shrink_0().child(self.content)),
            )
            .when(count > 0, |el| {
                el.child(row.px(px(DIALOG_INSET + dx)).pb(px(DIALOG_INSET + dy)))
            });

        let cycle = root.clone();
        let overlay = div()
            .id(self.id)
            .role(Role::Dialog)
            .aria_label(self.title)
            .track_focus(&root)
            .tab_group()
            .tab_index(isize::MAX)
            .tab_stop(false)
            .w(viewport.width)
            .h(viewport.height)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .when(!self.standalone, |el| el.bg(colors.smoke))
            .opacity(opacity)
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .capture_key_down(move |event, w, cx| {
                match event.keystroke.key.as_str() {
                    _ if closing.is_some() => {}
                    "escape" => finish(DialogAction::Close, w, cx),
                    "enter"
                        if let Some(action) = default
                            && !event.keystroke.modifiers.modified()
                            && !commands.iter().any(|button| button.contains_focused(w, cx)) =>
                    {
                        finish(action, w, cx);
                    }
                    "tab" if manage_tab => {
                        let reverse = event.keystroke.modifiers.shift;
                        if reverse {
                            w.focus_prev(cx);
                        } else {
                            w.focus_next(cx);
                        }
                        if !cycle.contains_focused(w, cx) {
                            if reverse && let Some(last) = &last {
                                last.focus(w, cx);
                            } else {
                                cycle.focus(w, cx);
                            }
                            w.focus_next(cx);
                            if !cycle.contains_focused(w, cx) {
                                cycle.focus(w, cx);
                            }
                        }
                    }
                    _ => return,
                }
                w.prevent_default();
                cx.stop_propagation();
            })
            .child(panel)
            .when(closing.is_some(), |el| {
                el.child(div().absolute().inset_0().occlude())
            });
        if self.standalone {
            return overlay.into_any_element();
        }
        deferred(
            anchored()
                .position_mode(AnchoredPositionMode::Window)
                .anchor(gpui::Anchor::TopLeft)
                .position(point(px(0.), px(0.)))
                .child(overlay),
        )
        .with_priority(3)
        .into_any_element()
    }
}

#[cfg(test)]
mod dialog_tests {
    use super::*;
    use DialogAction::*;

    #[test]
    fn default_accent_follows_command_focus() {
        for action in [Primary, Secondary, Close] {
            assert!(!dialog_accent(None, None, action));
            assert!(dialog_accent(Some(action), None, action));
            assert!(dialog_accent(Some(action), Some(action), action));
            for other in [Primary, Secondary, Close] {
                if action != other {
                    assert!(!dialog_accent(Some(action), Some(other), action));
                    assert!(!dialog_accent(Some(action), Some(other), other));
                }
            }
        }
    }

    #[test]
    fn dialog_fade_finishes_before_scale_in_both_directions() {
        let since = Instant::now();
        let sample = |ms: f32, closing, reduced| {
            dialog_motion(
                since,
                since + std::time::Duration::from_secs_f32(ms / 1000.),
                closing,
                reduced,
            )
        };
        assert_eq!(sample(0., false, false), (0., 1.05, true));
        assert_eq!(sample(0., true, false), (1., 1., true));
        for closing in [true, false] {
            let end = if closing {
                (0., 1.05, false)
            } else {
                (1., 1., false)
            };
            let duration = if closing { 167. } else { 250. };
            assert!((sample(41.5, closing, false).0 - 0.5).abs() < 0.00001);
            assert_eq!(sample(83., closing, false).0, end.0);
            assert!(sample(duration - 1., closing, false).2);
            assert_eq!(sample(duration, closing, false), end);
            assert_eq!(sample(0., closing, true), end);
        }
    }
}
