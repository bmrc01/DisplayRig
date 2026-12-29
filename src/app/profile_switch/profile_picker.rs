use std::time::Duration;

use async_channel::Sender;
use gpui::{
    AnyWindowHandle, Context, FocusHandle, FontWeight, KeyDownEvent, Window, WindowHandle, div,
    prelude::*, px, size,
};

use crate::app::Command;
use crate::app::components::popover::{
    self, PopoverBackdrop, PopoverChrome, PopoverTokens, animate_from_offset, move_native_by,
};
use crate::app::pages::shortcuts::keycap::micro_keycap;
use crate::profiles::{Layout, layout_matches};
use crate::shortcuts::Chord;

use super::{activate_profile_popup, profile_popup_options};
use crate::app::theme::{ICON_PROFILES, Theme, ThemeChoice, icon, in_use_badge};

const WIDTH: f32 = 360.;
const ROW_HEIGHT: f32 = fluent_gpui::ListView::ROW_HEIGHT;
const HEADER_HEIGHT: f32 = 44.;
const FOOTER_HEIGHT: f32 = 40.;
const BODY_PADDING_BOTTOM: f32 = 8.;
const RELEASE_POLL_INTERVAL: Duration = Duration::from_millis(15);

pub(in crate::app) struct ProfilePicker {
    choices: Choices,
    chord: Option<Chord>,
    chrome: PopoverChrome,
    focus: FocusHandle,
    theme: ThemeChoice,
    send: Sender<Command>,
}

struct Row {
    layout: Layout,
    name: String,
    in_use: bool,
    available: bool,
}

impl Row {
    fn status(&self) -> Option<&'static str> {
        if !self.available {
            Some(tr!("disconnected"))
        } else {
            self.in_use.then_some(tr!("in_use"))
        }
    }
}

struct Choices {
    rows: Vec<Row>,
    selected: usize,
    finished: bool,
}

impl Choices {
    fn new(profiles: impl IntoIterator<Item = (String, Layout)>, active: Option<&Layout>) -> Self {
        let rows: Vec<_> = profiles
            .into_iter()
            .map(|(name, layout)| Row {
                name,
                available: true,
                in_use: active.is_some_and(|current| layout_matches(&layout, current)),
                layout,
            })
            .collect();
        let selected = rows
            .iter()
            .position(|row| row.in_use)
            .map_or(0, |index| (index + 1) % rows.len());
        Self {
            rows,
            selected,
            finished: false,
        }
    }

    fn check_displays(&mut self, state: &crate::displays::ProfileState) {
        for row in &mut self.rows {
            row.available = state.available(&row.layout);
        }
        if self.rows.get(self.selected).is_some_and(|r| !r.available) {
            self.advance();
        }
    }

    fn advance(&mut self) {
        if !self.finished && !self.rows.is_empty() {
            for _ in 0..self.rows.len() {
                self.selected = (self.selected + 1) % self.rows.len();
                if self.rows[self.selected].available {
                    break;
                }
            }
        }
    }

    fn apply(&mut self, index: usize, send: &Sender<Command>, close: impl FnOnce()) {
        if self.finished {
            return;
        }
        let Some(row) = self.rows.get(index) else {
            return;
        };
        self.finished = true;
        if row.in_use || !row.available {
            close();
        } else {
            let _ = send.try_send(Command::PreviewProfile(row.name.clone()));
        }
    }
}

pub(in crate::app) async fn open(
    profiles: impl IntoIterator<Item = (String, Layout)>,
    state: Option<&crate::displays::ProfileState>,
    chord: Option<Chord>,
    theme: ThemeChoice,
    send: Sender<Command>,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<WindowHandle<ProfilePicker>> {
    open_with_visibility(profiles, state, chord, theme, send, true, cx).await
}

pub(in crate::app) async fn open_with_visibility(
    profiles: impl IntoIterator<Item = (String, Layout)>,
    state: Option<&crate::displays::ProfileState>,
    chord: Option<Chord>,
    theme: ThemeChoice,
    send: Sender<Command>,
    show: bool,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<WindowHandle<ProfilePicker>> {
    let mut choices = Choices::new(profiles, state.map(|s| &s.active));
    if let Some(state) = state {
        choices.check_displays(state);
    }
    let has_profiles = !choices.rows.is_empty();
    let footer = if has_profiles { FOOTER_HEIGHT } else { 0. };
    let height = HEADER_HEIGHT
        + ROW_HEIGHT * choices.rows.len().clamp(1, 7) as f32
        + BODY_PADDING_BOTTOM
        + 2.
        + footer;
    let options = cx.update(|cx| gpui::WindowOptions {
        focus: show,
        show,
        ..profile_popup_options(size(px(WIDTH), px(height)), cx)
    });
    let handle = cx
        .open_window(options, move |window, cx| {
            window.set_window_title(tr!("picker_window"));
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                cx.observe_window_appearance(window, |picker: &mut ProfilePicker, _, cx| {
                    picker.chrome.invalidate();
                    cx.notify();
                })
                .detach();
                let mut activated = window.is_window_active();
                cx.observe_window_activation(
                    window,
                    move |picker: &mut ProfilePicker, window, _| {
                        if window.is_window_active() {
                            activated = true;
                        } else if activated {
                            picker.choices.finished = true;
                            window.remove_window();
                        }
                    },
                )
                .detach();
                ProfilePicker {
                    choices,
                    chord,
                    chrome: PopoverChrome::new(PopoverBackdrop::Acrylic),
                    focus,
                    theme,
                    send,
                }
            })
        })
        .await?;
    cx.update(|cx| -> anyhow::Result<()> {
        if show {
            let offset = if cx.reduce_motion() { (0, 0) } else { (0, 25) };
            let shifted = handle.update(cx, |_, window, _| -> anyhow::Result<bool> {
                let shifted = offset != (0, 0) && move_native_by(window, offset).is_ok();
                activate_profile_popup(window)?;
                Ok(shifted)
            })??;
            if shifted {
                animate_from_offset(AnyWindowHandle::from(handle), offset, cx);
            }
        }
        if show
            && has_profiles
            && let Some(chord) = chord
        {
            cx.spawn(async move |cx| {
                while chord.modifiers_held() {
                    cx.background_executor().timer(RELEASE_POLL_INTERVAL).await;
                    if handle
                        .read_with(cx, |picker, _| picker.choices.finished)
                        .unwrap_or(true)
                    {
                        return;
                    }
                }
                let _ = handle.update(cx, |picker, window, _| {
                    picker.apply(picker.choices.selected, window);
                });
            })
            .detach();
        }
        Ok(())
    })?;
    Ok(handle)
}

impl ProfilePicker {
    pub(in crate::app) fn advance(&mut self, cx: &mut Context<Self>) {
        self.choices.advance();
        cx.notify();
    }

    fn apply(&mut self, index: usize, window: &mut Window) {
        self.choices
            .apply(index, &self.send, || window.remove_window());
    }
}

impl Render for ProfilePicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::for_window(window, self.theme);
        let surface = self.chrome.sync(window, theme.light);
        let tokens = PopoverTokens::for_theme(theme.light);
        let weak = cx.entity().downgrade();
        let mut list = fluent_gpui::ListView::new(
            "profile-picker-list",
            tr!("saved_profiles"),
            self.choices.rows.iter().enumerate().map(|(index, row)| {
                let item = fluent_gpui::MenuFlyoutItem::new(index, row.name.clone());
                if row.available { item } else { item.disabled() }
            }),
            move |index, window, cx| {
                let _ = weak.update(cx, |picker, _| picker.apply(index, window));
            },
        )
        .selected(Some(self.choices.selected))
        .handle_keys(false)
        .max_height(px(ROW_HEIGHT * 7.))
        .theme(theme.light, theme.accent);
        for (index, row) in self.choices.rows.iter().enumerate() {
            list = list.leading(
                index,
                crate::app::layout_thumbnail(&row.layout, theme, 44., 24.),
            );
            if let Some(status) = row.status() {
                list = list.trailing_label(index, status);
                if row.available && row.in_use {
                    list = list.trailing(index, in_use_badge(theme, 12.));
                }
            }
        }
        let key_hint = |key: String, action: &'static str| {
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(micro_keycap(key, theme))
                .child(theme.muted().child(action))
        };
        let footer = self.chord.map_or_else(
            || {
                popover::footer(FOOTER_HEIGHT, tokens)
                    .px_4()
                    .justify_between()
                    .gap_3()
                    .child(key_hint(tr!("key_enter").into(), tr!("apply")))
                    .child(key_hint(tr!("key_esc").into(), tr!("cancel")))
            },
            |chord| {
                let cycle_key = chord
                    .trigger_key_label()
                    .unwrap_or_else(|| tr!("key").into());
                popover::footer(FOOTER_HEIGHT, tokens)
                    .px_4()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(key_hint(cycle_key, tr!("cycle")))
                            .child(theme.muted().child(tr!("release"))),
                    )
                    .child(key_hint(tr!("key_esc").into(), tr!("cancel")))
            },
        );
        popover::shell("profile-picker", theme, surface)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|picker, event: &KeyDownEvent, window, cx| {
                let last = picker.choices.rows.len().saturating_sub(1);
                let selected = match event.keystroke.key.as_str() {
                    "escape" => {
                        picker.choices.finished = true;
                        window.remove_window();
                        cx.stop_propagation();
                        return;
                    }
                    "enter" if !event.is_held => {
                        picker.apply(picker.choices.selected, window);
                        cx.stop_propagation();
                        return;
                    }
                    "up" => (0..picker.choices.selected)
                        .rev()
                        .find(|&i| picker.choices.rows[i].available)
                        .unwrap_or(picker.choices.selected),
                    "down" => (picker.choices.selected + 1..=last)
                        .find(|&i| picker.choices.rows[i].available)
                        .unwrap_or(picker.choices.selected),
                    "home" => picker
                        .choices
                        .rows
                        .iter()
                        .position(|r| r.available)
                        .unwrap_or(0),
                    "end" => picker
                        .choices
                        .rows
                        .iter()
                        .rposition(|r| r.available)
                        .unwrap_or(last),
                    _ => return,
                };
                picker.choices.selected = selected;
                cx.notify();
                cx.stop_propagation();
            }))
            .child(
                div()
                    .h(px(HEADER_HEIGHT))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .child(
                        div()
                            .text_color(theme.secondary)
                            .child(icon(ICON_PROFILES, 16.)),
                    )
                    .child(
                        div()
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .font_family("Segoe UI Variable Display")
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr!("switch_profile")),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .pb(px(BODY_PADDING_BOTTOM))
                    .when(self.choices.rows.is_empty(), |el| {
                        el.child(theme.muted().px_2().py_2().child(tr!("no_profiles")))
                    })
                    .when(!self.choices.rows.is_empty(), |el| el.child(list)),
            )
            .when(!self.choices.rows.is_empty(), |el| el.child(footer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices() -> Choices {
        let active = Layout::from([("one".into(), Default::default())]);
        Choices::new(
            [
                ("Desk".repeat(80), active.clone()),
                (
                    "TV".into(),
                    Layout::from([("two".into(), Default::default())]),
                ),
            ],
            Some(&active),
        )
    }

    #[test]
    fn disconnected_profiles_are_skipped_and_never_dispatched() {
        let mut choices = choices();
        choices.check_displays(&crate::displays::ProfileState {
            active: choices.rows[0].layout.clone(),
            connected: ["one".to_string()].into(),
        });
        assert_eq!(choices.rows[1].status(), Some("Disconnected"));
        assert_eq!(choices.selected, 0);
        choices.advance();
        assert_eq!(choices.selected, 0);
        let (tx, rx) = async_channel::unbounded();
        let mut closed = false;
        choices.apply(1, &tx, || closed = true);
        assert!(closed && rx.is_empty());
    }

    #[test]
    fn cycle_keeps_in_use_label_and_closes_without_dispatch() {
        let mut choices = choices();
        let (send, receive) = async_channel::unbounded();
        assert_eq!(choices.selected, 1);
        assert_eq!(choices.rows[0].name, "Desk".repeat(80));
        assert_eq!(choices.rows[0].status(), Some("In use"));
        assert_eq!(choices.rows[1].name, "TV");
        assert_eq!(choices.rows[1].status(), None);
        choices.advance();
        assert_eq!(choices.selected, 0);
        assert_eq!(choices.rows[0].status(), Some("In use"));
        choices.advance();
        assert_eq!(choices.selected, 1);
        choices.advance();
        let mut closed = false;
        choices.apply(choices.selected, &send, || closed = true);
        assert!(closed);
        choices.apply(1, &send, || panic!("already closed"));
        assert!(receive.is_empty());
    }

    #[test]
    fn click_uses_clicked_row_and_release_cannot_override_it() {
        let (send, receive) = async_channel::unbounded();
        let mut rows = choices();
        let mut closed = false;
        rows.apply(0, &send, || closed = true);
        assert!(closed && receive.is_empty());

        let mut rows = choices();
        rows.advance();
        rows.apply(1, &send, || panic!("expected confirmation"));
        rows.apply(rows.selected, &send, || panic!("already dispatched"));
        assert!(matches!(receive.try_recv(), Ok(Command::PreviewProfile(name)) if name == "TV"));
        assert!(receive.is_empty());
    }
}
