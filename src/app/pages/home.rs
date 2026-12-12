use crate::app::DisplayPanel;
use crate::app::components::monitor_power;
use crate::app::theme::{ButtonStyle, Theme, icon, page, section_title};
use crate::displays::Display;
use crate::profiles::layout_matches;
use gpui::{Context, Div, ElementId, SharedString, div, prelude::*, px};

impl DisplayPanel {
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
            control = control.child(self.brightness_control(display, level, theme, cx));
        } else {
            row = row.description("Brightness unavailable");
        }
        control = control.child(power);
        if wide {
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
                    .mt_6()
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
                        profiles.entries.iter().map(|(name, saved)| {
                            (name, saved, profiles.shortcuts.profiles.get(name))
                        })
                    })
                    .map(|(name, saved, chord)| {
                        let active = self
                            .active
                            .as_ref()
                            .is_some_and(|current| layout_matches(saved, current));
                        let id = ElementId::from(SharedString::from(name.clone()));
                        let edit_name = name.clone();
                        let apply_layout = saved.clone();
                        let apply_name = name.clone();
                        let subtitle = match (active, chord) {
                            (true, Some(chord)) => Some(format!("In use · {chord}").into()),
                            (true, None) => Some("In use".into()),
                            (false, Some(chord)) => Some(chord.to_string().into()),
                            (false, None) => None,
                        };
                        theme.control_card(
                            theme
                                .control_row(icon("\u{e8a5}", 20.), name.clone(), subtitle)
                                .child(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .child(theme.button(
                                            (id.clone(), "edit"),
                                            "Edit",
                                            enabled,
                                            cx.listener(move |panel, _, _, cx| {
                                                panel.open_editor(Some(edit_name.clone()), cx)
                                            }),
                                        ))
                                        .child(theme.button(
                                            (id, "apply"),
                                            "Apply",
                                            enabled && !saved.is_empty() && !active,
                                            cx.listener(move |panel, _, _, cx| {
                                                panel.apply(
                                                    apply_name.clone(),
                                                    apply_layout.clone(),
                                                    cx,
                                                )
                                            }),
                                        )),
                                ),
                        )
                    }),
            )
    }
}
