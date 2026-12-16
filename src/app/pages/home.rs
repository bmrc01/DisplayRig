use crate::app::components::monitor_power;
use crate::app::theme::{ButtonStyle, Theme, icon, page, section_title};
use crate::app::{BrightnessTarget, DisplayPanel};
use crate::displays::Display;
use crate::profiles::layout_matches;
use gpui::{Context, Div, ElementId, SharedString, div, prelude::*, px};

impl DisplayPanel {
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
            format!("Use HDR on {}", display.name),
        )
        .state_labels("Off", "On")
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
                    .child(icon("\u{e790}", 20.))
                    .child(div().flex_1().child("Use HDR"))
                    .child(switch),
            );
        if !active {
            return controls;
        }
        let Some(level) = display.sdr_brightness else {
            return controls.child(theme.muted().child("SDR content brightness unavailable"));
        };
        let slider = self.level_control(
            BrightnessTarget::Sdr(display.id.clone()),
            format!("{} SDR content brightness", display.name),
            level,
            theme,
            cx,
        );
        controls.child(
            div()
                .flex()
                .gap_2()
                .when(wide, |row| row.items_center().justify_between())
                .when(!wide, |row| row.flex_col())
                .child("SDR content brightness")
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
        .header_icon(icon("\u{e7f4}", 20.))
        .light_theme(theme.light);
        let ready = self.power_ready();
        let id = display.id.clone();
        let power = monitor_power::monitor_off_button(
            SharedString::from(format!("home-monitor-off-{id}")),
            theme,
            ready,
            monitor_power::monitor_off_label(display, ready),
            cx.listener(move |panel, _, _, cx| panel.power_off(Some(id.clone()), cx)),
        );
        let mut control = div().flex().items_center().justify_end().gap_2();
        if let Some(level) = display.brightness {
            if let Some((width, height)) = display.settings.resolution() {
                let mut detail = format!("{width} × {height}");
                if let Some(rate) = display
                    .settings
                    .refresh_rate
                    .filter(|rate| rate.denominator > 0)
                {
                    detail.push_str(&format!(" · {:.0} Hz", rate.hz()));
                }
                if display.settings.mode.is_some_and(|m| m.is_primary()) {
                    detail.push_str(" · Main display");
                }
                row = row.description(detail);
            }
            control = control.child(self.brightness_control(display, level, theme, cx));
        } else {
            row = row.description(self.brightness_hint(display, false));
        }
        let recovering = display.brightness.is_none() && self.brightness_retry.is_some();
        if recovering || display.settings.hdr_enabled.is_some() {
            let footer = div()
                .flex()
                .flex_col()
                .when(recovering, |el| {
                    el.child(
                        div().mx_4().mb_2().child(
                            fluent_gpui::ProgressBar::indeterminate(
                                SharedString::from(format!("recover-{}", display.id)),
                                format!("Reconnecting {}", display.name),
                            )
                            .light_theme(theme.light)
                            .with_accent(theme.accent),
                        ),
                    )
                })
                .when_some(display.settings.hdr_enabled, |el, active| {
                    el.child(self.hdr_controls(display, active, wide, theme, cx))
                });
            row = row.footer(footer);
        }
        control = control.child(power);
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
        page("Display settings")
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_title("Brightness"))
                    .child(
                        theme
                            .styled_button(
                                "refresh",
                                ButtonStyle::Subtle,
                                enabled,
                                cx.listener(|panel, _, _, cx| panel.request_refresh(cx)),
                            )
                            .icon(icon("\u{e72c}", 14.))
                            .label("Refresh"),
                    ),
            )
            .when(
                !self.busy && !self.displays.iter().any(|display| display.active),
                |el| {
                    el.child(theme.control_card(theme.control_row(
                        icon("\u{e7f4}", 20.),
                        "No active displays found",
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
                    .child(div().child(section_title("Profiles")).when(custom, |el| {
                        el.child(theme.muted().child("Custom layout in use"))
                    }))
                    .child(
                        theme
                            .styled_button(
                                "new-profile",
                                ButtonStyle::Accent,
                                enabled && self.active.is_some() && self.profiles.is_some(),
                                cx.listener(|panel, _, _, cx| panel.open_editor(None, cx)),
                            )
                            .icon(icon("\u{e710}", 14.))
                            .label("New profile"),
                    ),
            )
            .when(
                self.profiles
                    .as_ref()
                    .is_some_and(|profiles| profiles.entries.is_empty()),
                |el| {
                    el.child(theme.control_card(theme.control_row(
                        icon("\u{e8a5}", 20.),
                        "No saved profiles",
                        Some("Create a profile to save a display layout.".into()),
                    )))
                },
            )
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
                        let edit_name = name.clone();
                        let apply_layout = saved.clone();
                        let apply_name = name.clone();
                        let missing = self.snapshot_loaded
                            && saved
                                .keys()
                                .any(|id| !self.displays.iter().any(|d| d.id == *id));
                        let count = saved.len();
                        let mut subtitle = match count {
                            1 => "1 display".to_string(),
                            _ => format!("{count} displays"),
                        };
                        if let Some(chord) = chord {
                            subtitle.push_str(&format!(" · {chord}"));
                        }
                        if missing {
                            subtitle = "Display disconnected".into();
                        }
                        let title = name.clone();
                        let thumb = crate::app::layout_thumbnail(saved, theme, 64., 36.);
                        let apply = theme
                            .button(
                                (id.clone(), "apply"),
                                "Apply",
                                enabled && !saved.is_empty() && !active && !missing,
                                cx.listener(move |panel, _, _, cx| {
                                    panel.apply(apply_name.clone(), apply_layout.clone(), cx)
                                }),
                            )
                            .customize({
                                let label = format!("Apply {name}");
                                move |el| el.aria_label(label)
                            });
                        let edit = theme
                            .button(
                                (id, "edit"),
                                "Edit",
                                enabled,
                                cx.listener(move |panel, _, _, cx| {
                                    panel.open_editor(Some(edit_name.clone()), cx)
                                }),
                            )
                            .customize({
                                let label = format!("Edit {name}");
                                move |el| el.aria_label(label)
                            });
                        self.profile_menu(name, index, theme, cx, move |more| {
                            theme.card().relative().child(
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
                                                el.child(
                                                    div()
                                                        .flex()
                                                        .gap_1()
                                                        .items_center()
                                                        .text_color(theme.accent)
                                                        .child(icon("\u{e73e}", 14.))
                                                        .child("In use"),
                                                )
                                            })
                                            .when(wide || active || missing, |el| el.child(edit))
                                            .when(!active && !missing, |el| el.child(apply))
                                            .child(more),
                                    ),
                            )
                        })
                    }),
            )
    }
}
