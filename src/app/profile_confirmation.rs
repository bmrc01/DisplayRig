use gpui::{
    App, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, Role, Window, WindowHandle,
    WindowId, div, prelude::*, px, size,
};

use super::theme::{BODY_FONT, Theme};
use super::{NextControl, Panel, PreviousControl, activate_profile_popup, profile_popup_options};

pub(super) enum PopupStatus {
    Working(&'static str),
    Failed(String),
}

pub(super) struct Confirmation {
    panel: Entity<Panel>,
    name: String,
    focus: FocusHandle,
    id: WindowId,
}

pub(super) fn open(
    name: String,
    panel: Entity<Panel>,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<Confirmation>> {
    open_with_visibility(name, panel, true, cx)
}

pub(super) fn open_with_visibility(
    name: String,
    panel: Entity<Panel>,
    show: bool,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<Confirmation>> {
    let handle = cx.open_window(
        gpui::WindowOptions {
            focus: show,
            show,
            ..profile_popup_options(size(px(400.), px(240.)), cx)
        },
        |window, cx| {
            let id = window.window_handle().window_id();
            window.set_window_title("DisplayRig profile confirmation");
            panel.update(cx, |panel, cx| {
                panel.profile_popup = Some((id, PopupStatus::Working("Applying profile…")));
                cx.notify();
            });
            let on_close = panel.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                let _ = on_close.update(cx, |panel, cx| panel.cancel_popup(id, cx));
                true
            });
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                cx.observe(&panel, |_, _, cx| cx.notify()).detach();
                cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                    .detach();
                Confirmation {
                    panel,
                    name,
                    focus,
                    id,
                }
            })
        },
    )?;
    if show {
        handle.update(cx, |popup, window, cx| {
            if let Err(error) = activate_profile_popup(window) {
                popup.dismiss(window, cx);
                return Err(error);
            }
            Ok(())
        })??;
    }
    Ok(handle)
}

impl Confirmation {
    fn resolve(&self, keep: bool, cx: &mut Context<Self>) {
        self.panel.update(cx, |panel, cx| {
            if panel
                .pending
                .as_ref()
                .is_some_and(|pending| pending.popup == Some(self.id))
            {
                panel.finish_preview(keep, cx);
            }
        });
    }

    fn dismiss(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel
            .update(cx, |panel, cx| panel.cancel_popup(self.id, cx));
        window.remove_window();
    }
}

impl Render for Confirmation {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self.panel.read(cx);
        let Some((_, status)) = panel
            .profile_popup
            .as_ref()
            .filter(|(id, _)| *id == self.id)
        else {
            window.remove_window();
            return div().into_any_element();
        };
        let theme = Theme::for_window(window, panel.theme_choice);
        let seconds = panel
            .pending
            .as_ref()
            .filter(|pending| pending.popup == Some(self.id))
            .map(|pending| pending.seconds_remaining());
        let (description, failed) = match status {
            PopupStatus::Working(progress) => (
                seconds.map_or_else(
                    || (*progress).to_owned(),
                    |seconds| format!("Reverting in {seconds}s."),
                ),
                false,
            ),
            PopupStatus::Failed(error) => (error.clone(), true),
        };
        let ready = seconds.is_some();
        let weak = cx.entity().downgrade();
        let detail = div()
            .w(px(296.))
            .child(div().truncate().child(self.name.clone()))
            .child(
                fluent_gpui::InfoBar::new("confirmation-status", "", description.clone())
                    .severity(if failed {
                        fluent_gpui::InfoSeverity::Error
                    } else {
                        fluent_gpui::InfoSeverity::Informational
                    })
                    .light_theme(theme.light),
            );
        let confirm = fluent_gpui::ContentDialog::new(
            "profile-confirmation-dialog",
            if ready {
                "Keep changes?"
            } else {
                "Could not switch profile"
            },
            detail,
            move |action, window, cx| {
                let _ = weak.update(cx, |popup, cx| {
                    if ready {
                        popup.resolve(action == fluent_gpui::DialogAction::Primary, cx);
                    } else {
                        popup.dismiss(window, cx);
                    }
                });
            },
        )
        .labels(
            if ready { "Keep changes" } else { "" },
            if ready { "Revert" } else { "Close" },
        )
        .button_theme(theme.button_theme())
        .light_theme(theme.light);
        if ready || failed {
            let dialog = if ready {
                confirm.default_button(fluent_gpui::DialogAction::Primary)
            } else {
                confirm
            };
            return div()
                .size_full()
                .font_family(BODY_FONT)
                .bg(theme.backdrop)
                .child(dialog)
                .into_any_element();
        }
        div()
            .id("tray-profile-confirmation")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .rounded(px(8.))
            .border_1()
            .border_color(theme.stroke)
            .bg(theme.backdrop)
            .font_family(BODY_FONT)
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(theme.text)
            .on_action(|_: &NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousControl, window, cx| window.focus_prev(cx))
            .on_key_down(cx.listener(|popup, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    popup.dismiss(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(18.))
                    .child(if ready {
                        "Keep changes?"
                    } else if failed {
                        "Could not switch profile"
                    } else {
                        "Switch profile"
                    }),
            )
            .child(div().truncate().child(self.name.clone()))
            .child(
                theme
                    .muted()
                    .id("profile-popup-status")
                    .role(Role::Status)
                    .aria_label(description.clone())
                    .overflow_y_scroll()
                    .flex_1()
                    .when(failed, |el| el.text_color(theme.error))
                    .child(description),
            )
            .into_any_element()
    }
}
