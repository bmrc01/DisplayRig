use crate::app::components::monitor_power;
use crate::app::theme::{
    ButtonStyle, ICON_DISPLAY, ICON_HDR, Theme, icon, in_use_badge, page, section_title,
};
use crate::app::{BrightnessTarget, DisplayPanel};
use crate::displays::Display;
use crate::profiles::layout_matches;
use gpui::{Context, Div, ElementId, FontWeight, SharedString, div, prelude::*, px};

impl DisplayPanel {
    fn brightness_help_footer(&self, display: &Display, theme: Theme, cx: &Context<Self>) -> Div {
        let id = display.id.clone();
        let details_id = id.clone();
        let details_open = self.brightness_details_open.contains(&id);
        let reason = display
            .brightness_error
            .clone()
            .unwrap_or_else(|| tr!("no_control").to_owned());
        let owner = cx.entity().downgrade();
        let retry_enabled = !self.busy && !self.switching;
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .mx_4()
            .py_3()
            .border_t_1()
            .border_color(theme.stroke)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("brightness_help_title")),
            );
        if display.is_internal {
            body = body.child(
                div()
                    .text_color(theme.secondary)
                    .child(tr!("brightness_help_internal")),
            );
        } else {
            body = body
                .child(
                    div()
                        .text_color(theme.secondary)
                        .child(tr!("brightness_help_external_intro")),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .pl_2()
                        .text_color(theme.secondary)
                        .child(tr!("brightness_help_step_menu"))
                        .child(tr!("brightness_help_step_ddc"))
                        .child(tr!("brightness_help_step_adapter")),
                );
        }
        body.child(
            div().flex().pt_1().child(
                theme
                    .button(
                        SharedString::from(format!("retry-brightness-{id}")),
                        tr!("retry"),
                        retry_enabled,
                        cx.listener(|panel, _, _, cx| panel.request_refresh(cx)),
                    )
                    .icon(icon("\u{e72c}", 14.)),
            ),
        )
        .child(
            fluent_gpui::Expander::new(
                SharedString::from(format!("brightness-details-{id}")),
                tr!("technical_details"),
                theme.muted().child(reason),
            )
            .expanded(details_open)
            .light_theme(theme.light)
            .on_changed(move |expanded, _, cx| {
                let _ = owner.update(cx, |panel, cx| {
                    if expanded {
                        panel.brightness_details_open.insert(details_id.clone());
                    } else {
                        panel.brightness_details_open.remove(&details_id);
                    }
                    cx.notify();
                });
            }),
        )
    }
    fn hdr_controls(
        &self,
        display: &Display,
        active: bool,
        wide: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let owner = cx.entity().downgrade();
        let id = display.id.clone();
        let switch = fluent_gpui::ToggleSwitch::new(
            SharedString::from(format!("home-hdr-{id}")),
            tr!("use_hdr_on", name = display.name),
        )
        .state_labels(tr!("off"), tr!("on"))
        .on(active)
        .enabled(self.hdr_ready())
        .light_theme(theme.light)
        .with_accent(theme.accent)
        .on_changed(move |enabled, _, cx| {
            let _ = owner.update(cx, |panel, cx| panel.toggle_hdr(id.clone(), enabled, cx));
        });
        let controls = div()
            .flex()
            .flex_col()
            .gap_2()
            .mx_4()
            .py_2()
            .border_t_1()
            .border_color(theme.stroke)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(icon(ICON_HDR, 20.))
                    .child(div().flex_1().child(tr!("use_hdr")))
                    .child(switch),
            );
        if !active {
            return controls;
        }
        let Some(level) = display.sdr_brightness else {
            return controls.child(theme.muted().child(tr!("sdr_unavailable")));
        };
        let slider = self.level_control(
            BrightnessTarget::Sdr(display.id.clone()),
            tr!("sdr_on", name = display.name),
            level,
            theme,
            cx,
        );
        let sdr_help_id = display.id.clone();
        let sdr_help_anchor = self.anchors.sdr_help_button(&display.id);
        let sdr_help_open = self.sdr_help_display.as_deref() == Some(display.id.as_str());
        controls.child(
            div()
                .flex()
                .gap_2()
                .when(wide, |row| row.items_center().justify_between())
                .when(!wide, |row| row.flex_col())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(tr!("sdr_brightness"))
                        .child(
                            div()
                                .relative()
                                .child(
                                    theme
                                        .styled_button(
                                            SharedString::from(format!("sdr-help-{sdr_help_id}")),
                                            ButtonStyle::Subtle,
                                            true,
                                            cx.listener(move |panel, _, _, cx| {
                                                if panel.sdr_help_display.as_deref()
                                                    == Some(sdr_help_id.as_str())
                                                {
                                                    panel.sdr_help_display = None;
                                                } else {
                                                    panel.dismiss_transient_overlays();
                                                    panel.sdr_help_display =
                                                        Some(sdr_help_id.clone());
                                                }
                                                cx.notify();
                                            }),
                                        )
                                        .icon(icon("\u{e946}", 13.))
                                        .customize(move |el| {
                                            el.w(px(24.))
                                                .h(px(24.))
                                                .px_0()
                                                .py_0()
                                                .aria_label(tr!("sdr_help_label"))
                                                .aria_expanded(sdr_help_open)
                                                .when(!sdr_help_open, |el| {
                                                    el.tooltip(move |_, cx| {
                                                        cx.new(|_| {
                                                            fluent_gpui::FluentTooltip::new(
                                                                tr!("sdr_help_label"),
                                                                theme.light,
                                                            )
                                                        })
                                                        .into()
                                                    })
                                                })
                                        }),
                                )
                                .child(sdr_help_anchor.measure()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .when(wide, |el| el.w(px(300.)))
                        .when(!wide, |el| el.w_full())
                        .child(slider),
                ),
        )
    }

    fn display_row(&self, display: &Display, theme: Theme, wide: bool, cx: &Context<Self>) -> Div {
        let mut row = fluent_gpui::SettingsCard::new(
            SharedString::from(format!("brightness-card-{}", display.id)),
            display.name.clone(),
        )
        .header_icon(icon(ICON_DISPLAY, 20.))
        .light_theme(theme.light);
        if let Some((width, height)) = display.settings.resolution() {
            let mut detail = tr!("dimensions", width = width, height = height);
            if let Some(rate) = display
                .settings
                .refresh_rate
                .filter(|rate| rate.denominator > 0)
            {
                detail.push_str(&format!(
                    " · {}",
                    super::profile_editor::format_refresh_rate(rate)
                ));
            }
            if display.settings.mode.is_some_and(|m| m.is_primary()) {
                detail.push_str(tr!("primary_suffix"));
            }
            row = row.description(detail);
        }
        let ready = self.power_ready();
        let can_power_off = display.can_power_off();
        let id = display.id.clone();
        let power = can_power_off.then(|| {
            let id = id.clone();
            let anchor = self.anchors.power_button(&display.id);
            let show_tooltip = self.home_power_confirm.is_none();
            div()
                .relative()
                .flex_shrink_0()
                .child(monitor_power::monitor_off_button_with_tooltip(
                    SharedString::from(format!("home-monitor-off-{id}")),
                    theme,
                    ready,
                    monitor_power::monitor_off_label(display, ready),
                    show_tooltip,
                    cx.listener(move |panel, _, window, cx| {
                        panel.request_home_power_off(id.clone(), window, cx)
                    }),
                ))
                .child(anchor.measure())
        });
        let checking_brightness = display.brightness.is_none() && self.is_brightness_checking();
        let help_open = display.brightness.is_none()
            && !checking_brightness
            && self.brightness_help_open.contains(&display.id);
        let mut control = div().flex().items_center().justify_end().gap_2();
        if let Some(level) = display.brightness {
            control = control.child(self.brightness_control(display, level, theme, cx));
        } else if checking_brightness {
            control = control.child(theme.muted().child(if display.had_brightness {
                tr!("reconnect_brightness")
            } else {
                tr!("checking_brightness")
            }));
        } else {
            let toggle_id = display.id.clone();
            control = control
                .child(theme.muted().child(tr!("brightness_unavailable")))
                .child(
                    fluent_gpui::HyperlinkButton::new(
                        SharedString::from(format!("brightness-help-{}", display.id)),
                        if help_open {
                            tr!("hide_details")
                        } else {
                            tr!("learn_more")
                        },
                    )
                    .compact(true)
                    .role(gpui::Role::Button)
                    .light_theme(theme.light)
                    .with_accent(theme.accent)
                    .customize(move |el| el.aria_expanded(help_open))
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        if !panel.brightness_help_open.remove(&toggle_id) {
                            panel.brightness_help_open.insert(toggle_id.clone());
                        }
                        cx.notify();
                    })),
                );
        }
        let recovering = display.brightness.is_none()
            && display.had_brightness
            && self.brightness_retry.is_some();
        if recovering || help_open || display.settings.hdr_enabled.is_some() {
            let footer = div()
                .flex()
                .flex_col()
                .when(recovering, |el| {
                    el.child(
                        div().mx_4().mb_2().child(
                            fluent_gpui::ProgressBar::indeterminate(
                                SharedString::from(format!("recover-{}", display.id)),
                                tr!("reconnect", name = display.name),
                            )
                            .light_theme(theme.light)
                            .with_accent(theme.accent),
                        ),
                    )
                })
                .when(help_open, |el| {
                    el.child(self.brightness_help_footer(display, theme, cx))
                })
                .when_some(display.settings.hdr_enabled, |el, active| {
                    el.child(self.hdr_controls(display, active, wide, theme, cx))
                });
            row = row.footer(footer);
        }
        if let Some(power) = power {
            control = control.child(power);
        }
        if display.brightness.is_none() {
            row = row.content(control);
        } else if wide {
            row = row.content(control.w(px(300.)));
        } else {
            row = row
                .content_alignment(fluent_gpui::SettingsContentAlignment::Vertical)
                .content(control.w_full());
        }
        theme.control_card(row)
    }

    pub(in crate::app) fn home_page(
        &self,
        theme: Theme,
        content_width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let enabled = !self.busy && !self.switching;
        let can_save = enabled
            && self
                .active
                .as_ref()
                .is_some_and(|layout| !layout.is_empty());
        let no_profiles = self
            .profiles
            .as_ref()
            .is_some_and(|profiles| profiles.entries.is_empty());
        let wide = content_width >= 610.;
        let custom = self
            .active
            .as_ref()
            .zip(self.profiles.as_ref())
            .is_some_and(|(current, profiles)| {
                !profiles
                    .entries
                    .values()
                    .any(|saved| layout_matches(saved, current))
            });
        page(tr!("display_settings"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .relative()
                            .child(section_title(tr!("brightness")))
                            .child(self.anchors.brightness_section.measure()),
                    )
                    .child(
                        theme
                            .styled_button(
                                "refresh",
                                ButtonStyle::Subtle,
                                enabled,
                                cx.listener(|panel, _, _, cx| panel.request_refresh(cx)),
                            )
                            .icon(icon("\u{e72c}", 14.))
                            .label(tr!("refresh")),
                    ),
            )
            .when(
                !self.busy && !self.displays.iter().any(|display| display.active),
                |el| {
                    el.child(theme.control_card(theme.control_row(
                        icon("\u{e7f4}", 20.),
                        tr!("no_active"),
                        None,
                    )))
                },
            )
            .children(
                self.displays
                    .iter()
                    .filter(|display| display.active)
                    .map(|display| self.display_row(display, theme, wide, cx)),
            )
            .child(
                div()
                    .mt_5()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .relative()
                            .child(section_title(tr!("profiles")))
                            .when(custom, |el| {
                                el.child(theme.muted().child(tr!("custom_layout")))
                            })
                            .child(self.anchors.profiles_section.measure()),
                    )
                    .when(!no_profiles, |el| {
                        el.child(
                            theme
                                .styled_button(
                                    "new-profile",
                                    ButtonStyle::Accent,
                                    enabled && self.active.is_some() && self.profiles.is_some(),
                                    cx.listener(|panel, _, _, cx| panel.open_editor(None, cx)),
                                )
                                .icon(icon("\u{e710}", 14.))
                                .label(tr!("new_profile")),
                        )
                    }),
            )
            .when(no_profiles, |el| {
                el.child(
                    theme
                        .card()
                        .items_start()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tr!("first_profile_title")),
                        )
                        .child(
                            div()
                                .text_color(theme.secondary)
                                .child(tr!("first_profile_hint")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .pt_1()
                                .child(
                                    theme
                                        .styled_button(
                                            "save-current-layout",
                                            ButtonStyle::Accent,
                                            can_save,
                                            cx.listener(|panel, _, _, cx| {
                                                panel.save_current_profile(cx)
                                            }),
                                        )
                                        .label(tr!("save_current_layout")),
                                )
                                .child(theme.button(
                                    "customize-first-profile",
                                    tr!("customize_first"),
                                    enabled && self.active.is_some() && self.profiles.is_some(),
                                    cx.listener(|panel, _, _, cx| panel.open_editor(None, cx)),
                                )),
                        ),
                )
            })
            .children(
                self.profiles
                    .iter()
                    .flat_map(|profiles| {
                        profiles.ordered().into_iter().map(|(name, saved)| {
                            (name, saved, profiles.shortcuts.profiles.get(name))
                        })
                    })
                    .enumerate()
                    .map(|(index, (name, saved, chord))| {
                        let active = self
                            .active
                            .as_ref()
                            .is_some_and(|current| layout_matches(saved, current));
                        let id = ElementId::from(SharedString::from(name.clone()));
                        let apply_layout = saved.clone();
                        let apply_name = name.clone();
                        let missing = self.snapshot_loaded
                            && saved
                                .keys()
                                .any(|id| !self.displays.iter().any(|d| d.id == *id));
                        let count = saved.len();
                        let mut subtitle = match count {
                            1 => tr!("one_display").to_string(),
                            _ => tr!("display_count", count = count),
                        };
                        if let Some(chord) = chord {
                            subtitle.push_str(&format!(" · {chord}"));
                        }
                        if missing {
                            subtitle = tr!("disconnected_display").into();
                        }
                        let title = name.clone();
                        let thumb = crate::app::layout_thumbnail(saved, theme, 64., 36.);
                        let apply = theme
                            .button(
                                (id, "apply"),
                                tr!("apply"),
                                enabled && !saved.is_empty() && !active && !missing,
                                cx.listener(move |panel, _, _, cx| {
                                    panel.apply(apply_name.clone(), apply_layout.clone(), cx)
                                }),
                            )
                            .customize({
                                let label = tr!("apply_named", name = name);
                                move |el| el.aria_label(label)
                            });
                        let profile_anchor = self.anchors.profile_card(name);
                        self.profile_menu(name, index, theme, cx, move |more| {
                            theme
                                .card()
                                .relative()
                                .child(profile_anchor.measure())
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .when(active, |el| {
                                            el.child(
                                                div()
                                                    .absolute()
                                                    .left(px(-16.))
                                                    .w(px(3.))
                                                    .h(px(24.))
                                                    .rounded_full()
                                                    .bg(theme.accent),
                                            )
                                        })
                                        .child(thumb)
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .child(div().truncate().child(title))
                                                .child(theme.muted().truncate().child(subtitle)),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .when(active, |el| {
                                                    el.child(in_use_badge(theme, 14.))
                                                })
                                                .when(!active && !missing, |el| el.child(apply))
                                                .child(more),
                                        ),
                                )
                        })
                    }),
            )
    }
}
