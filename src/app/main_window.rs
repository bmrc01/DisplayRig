//! Native main window and the panel rendered inside it.
use crate::app::theme::{BODY_FONT, ButtonStyle, Theme, WINDOW_BACKDROP, icon};
use crate::app::{
    APP_ICON, DisplayPanel, NextControl, PreviousControl, native_window,
    navigation::COMPACT_PANE_WIDTH, show_hidden_window,
};
use anyhow::Result;
use gpui::{
    AsyncApp, Bounds, Context, Entity, Role, Window, WindowBounds, WindowHandle, WindowOptions,
    div, img, prelude::*, px, size,
};

#[cfg(debug_assertions)]
pub(crate) fn preview_settings() {
    gpui_platform::application().run(|cx| {
        fluent_gpui::bind_text_box_keys(cx);
        let panel = cx.new(|_| DisplayPanel {
            page: crate::app::Page::Settings,
            preview_mock: true,
            startup_enabled: Some(false),
            displays: crate::displays::preview_displays(),
            ..DisplayPanel::default()
        });
        cx.spawn(async move |cx| {
            open_panel(panel, cx).await.expect("open settings preview");
        })
        .detach();
    });
}

pub(super) async fn open_panel(
    panel: Entity<DisplayPanel>,
    cx: &mut AsyncApp,
) -> Result<WindowHandle<DisplayPanel>> {
    let window = create_panel_window(panel, true, cx).await?;
    window.update(cx, |_, window, _| -> Result<()> {
        show_hidden_window(native_window(window)?)?;
        window.activate_window();
        Ok(())
    })??;
    Ok(window)
}

pub(super) async fn create_panel_window(
    panel: Entity<DisplayPanel>,
    show: bool,
    cx: &mut AsyncApp,
) -> Result<WindowHandle<DisplayPanel>> {
    let bounds =
        cx.update(|cx| Bounds::centered(None, size(px(700. + COMPACT_PANE_WIDTH), px(670.)), cx));
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(fluent_gpui::TitleBar::window_options(tr!("brand"))),
            window_background: WINDOW_BACKDROP,
            show,
            focus: show,
            window_min_size: Some(size(px(480. + COMPACT_PANE_WIDTH), px(460.))),
            ..Default::default()
        },
        |window, cx| {
            let on_close = panel.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                on_close
                    .update(cx, DisplayPanel::request_close)
                    .unwrap_or(true)
            });
            panel.update(cx, |_panel, cx| {
                cx.observe_window_appearance(window, |panel, _, cx| {
                    panel.mica.invalidate();
                    cx.notify();
                })
                .detach();
                cx.observe_window_activation(window, |panel, window, cx| {
                    if !window.is_window_active() {
                        panel.brightness_drag = None;
                        panel.pause_shortcut_capture(cx);
                    }
                })
                .detach();
            });
            panel
        },
    )
    .await
}

impl DisplayPanel {
    fn showing_editor(&self) -> bool {
        self.page == crate::app::Page::Home && self.editor.is_some()
    }

    fn can_go_back(&self) -> bool {
        self.showing_editor()
            && !self.busy
            && !self.switching
            && self.shortcut_capture.is_none()
            && self.profile_name.is_none()
            && self.discard_editor.is_none()
            && self.delete_profile.is_none()
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.can_go_back() {
            self.navigation.dismiss_overlay();
            self.cancel_editor(crate::app::DiscardAction::Cancel, cx);
        }
    }
}

impl Render for DisplayPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.close_requested && !self.switching {
            window.remove_window();
        }
        if let Some(pending) = self.pending.as_mut()
            && pending.confirmation_window_id.is_none()
            && std::mem::take(&mut pending.focus_on_render)
        {
            pending.focus.focus(window, cx);
        }
        let theme = Theme::for_window(window, self.theme_choice);
        let theme = theme.with_mica(self.mica.sync(window, theme.light));
        if let Some((field, _)) = &self.profile_name {
            field.update(cx, |field, cx| {
                field.set_theme(theme.light, theme.accent, theme.selection, cx)
            });
        }
        let viewport = window.viewport_size();
        self.navigation
            .update_size(f32::from(viewport.width), f32::from(viewport.height));
        let owner = cx.entity().downgrade();
        let back_owner = owner.clone();
        div()
            .id("panel")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.backdrop)
            .font_family(BODY_FONT)
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(theme.text)
            .on_action(cx.listener(|panel, _: &NextControl, window, cx| {
                if panel.move_shortcut_focus(false, window, cx) {
                    return;
                }
                window.focus_next(cx);
            }))
            .on_action(cx.listener(|panel, _: &PreviousControl, window, cx| {
                if panel.move_shortcut_focus(true, window, cx) {
                    return;
                }
                window.focus_prev(cx);
            }))
            .on_key_down(
                cx.listener(|panel, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "left"
                        && event.keystroke.modifiers == gpui::Modifiers::alt()
                        && !event.is_held
                        && panel.can_go_back()
                    {
                        panel.go_back(cx);
                        cx.stop_propagation();
                    } else if event.keystroke.key == "escape" {
                        if panel.cancel_shortcut_capture(window, cx)
                            || panel.dismiss_overlay_on_escape()
                            || panel.navigation.dismiss_overlay()
                        {
                            cx.stop_propagation();
                            cx.notify();
                        } else if panel.main_preview().is_some() {
                            panel.finish_preview(false, cx);
                            cx.stop_propagation();
                        }
                    }
                }),
            )
            .child(
                fluent_gpui::TitleBar::new(tr!("brand"))
                    .force_expanded_height(true)
                    .theme(theme.navigation_theme())
                    .icon(img(APP_ICON.clone()).size(px(16.)))
                    .custom_caption_glyphs(true)
                    .is_back_button_visible(self.showing_editor())
                    .is_back_button_enabled(self.can_go_back())
                    .on_back_requested(move |_, cx| {
                        let _ = back_owner.update(cx, |panel, cx| panel.go_back(cx));
                    })
                    .is_pane_toggle_button_visible(true)
                    .on_pane_toggle_requested(move |_, cx| {
                        let _ = owner.update(cx, |panel, cx| {
                            panel.shortcut_capture = None;
                            panel.navigation.toggle();
                            cx.notify();
                        });
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(self.navigation_view(theme, window, cx)),
            )
            .when_some(self.main_preview(), |el, pending| {
                let seconds = pending.seconds_remaining();
                el.child(
                    div()
                        .id("profile-confirmation")
                        .track_focus(&pending.focus)
                        .role(Role::Group)
                        .aria_label(tr!("keep_title"))
                        .on_key_down(cx.listener(
                            |panel, event: &gpui::KeyDownEvent, window, cx| {
                                if event.keystroke.key == "enter"
                                    && !event.is_held
                                    && panel
                                        .main_preview()
                                        .is_some_and(|pending| pending.focus.is_focused(window))
                                {
                                    panel.finish_preview(true, cx);
                                    cx.stop_propagation();
                                }
                            },
                        ))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_5()
                        .py_3()
                        .border_t_1()
                        .border_color(theme.stroke)
                        .child(
                            div().flex_1().min_w(px(220.)).child(
                                fluent_gpui::InfoBar::new(
                                    "profile-countdown",
                                    tr!("keep_prompt"),
                                    tr!("reverting", seconds = seconds),
                                )
                                .severity(fluent_gpui::InfoSeverity::Warning)
                                .light_theme(theme.light),
                            ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    theme
                                        .styled_button(
                                            "keep",
                                            ButtonStyle::Accent,
                                            true,
                                            cx.listener(|panel, _, _, cx| {
                                                panel.finish_preview(true, cx)
                                            }),
                                        )
                                        .label(tr!("keep")),
                                )
                                .child(theme.button(
                                    "revert",
                                    tr!("revert"),
                                    true,
                                    cx.listener(|panel, _, _, cx| panel.finish_preview(false, cx)),
                                )),
                        ),
                )
            })
            .when(!self.status.is_empty(), |el| {
                let working = self.busy && !self.error;
                let severity = if self.error {
                    fluent_gpui::InfoSeverity::Error
                } else if working || self.switching {
                    fluent_gpui::InfoSeverity::Informational
                } else {
                    fluent_gpui::InfoSeverity::Success
                };
                el.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .when(working, |el| {
                            el.child(
                                fluent_gpui::ProgressBar::indeterminate(
                                    "panel-working",
                                    self.status.clone(),
                                )
                                .light_theme(theme.light)
                                .with_accent(theme.accent),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .px_2()
                                .py_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .max_h(px(128.))
                                        .id("panel-message")
                                        .overflow_y_scroll()
                                        .child(
                                            fluent_gpui::InfoBar::new(
                                                "displayrig-status",
                                                "",
                                                self.status.clone(),
                                            )
                                            .light_theme(theme.light)
                                            .with_accent(theme.accent)
                                            .severity(severity),
                                        ),
                                )
                                .when(!working, |el| {
                                    el.child(
                                        theme
                                            .styled_button(
                                                "dismiss-status",
                                                ButtonStyle::Subtle,
                                                true,
                                                cx.listener(|panel, _, _, cx| {
                                                    panel.status.clear();
                                                    panel.error = false;
                                                    cx.notify();
                                                }),
                                            )
                                            .customize(move |el| {
                                                el.w(px(32.))
                                                    .px_0()
                                                    .aria_label(tr!("dismiss_notification"))
                                                    .tooltip(move |_, cx| {
                                                        cx.new(|_| {
                                                            fluent_gpui::FluentTooltip::new(
                                                                tr!("dismiss"),
                                                                theme.light,
                                                            )
                                                        })
                                                        .into()
                                                    })
                                            })
                                            .icon(icon("\u{e711}", 14.)),
                                    )
                                }),
                        ),
                )
            })
            .when_some(self.home_power_confirm_flyout(theme, cx), |el, flyout| {
                el.child(flyout)
            })
            .when_some(self.sdr_help_flyout(theme, cx), |el, flyout| {
                el.child(flyout)
            })
            .when_some(self.active_teaching_tip(theme, window, cx), |el, tip| {
                el.child(tip)
            })
            .when_some(self.profile_action_dialog(theme, cx), |el, dialog| {
                el.child(dialog)
            })
            .when_some(self.profile_name_dialog(theme, cx), |el, dialog| {
                el.child(dialog)
            })
            .when_some(self.shortcut_dialog(theme, cx), |el, dialog| {
                el.child(dialog)
            })
    }
}
