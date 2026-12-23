//! Mode, refresh rate, rotation and scale choices for the selected display.
use super::{Change, Editor};
use crate::app::DisplayPanel;
use crate::app::components::dropdown::Dropdown;
use crate::app::theme::{ICON_DISPLAY, ICON_HDR, Theme, icon};
use crate::displays::SCALE_PERCENTAGES;
use crate::profiles::{DisplaySettings, Orientation, RefreshRate};
use gpui::{Context, Div, ElementId, Window, div, prelude::*};
use std::collections::BTreeSet;

impl DisplayPanel {
    pub(super) fn display_settings(
        &self,
        editor: &Editor,
        id: &str,
        theme: Theme,
        _window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(settings) = editor.draft.layout.get(id) else {
            return div();
        };
        let (orientation, resolution, refresh) = mode_options(editor, id, *settings);
        let mut scales = self
            .displays
            .iter()
            .find(|display| display.id == id)
            .map_or(SCALE_PERCENTAGES.as_slice(), |display| {
                if display.settings.resolution() == settings.resolution() {
                    display.scale_options()
                } else {
                    // Windows can report a different range once the new mode is active.
                    &SCALE_PERCENTAGES
                }
            })
            .to_vec();
        scales.extend(settings.scale_percent);
        scales.sort_unstable();
        scales.dedup();
        let scaling = std::iter::once(("Leave unchanged".into(), Change::Scale(None)))
            .chain(
                scales
                    .into_iter()
                    .map(|percent| (format!("{percent}%"), Change::Scale(Some(percent)))),
            )
            .collect();
        let section = editor.replace_main.then(|| {
            theme
                .card()
                .child(
                    theme
                        .muted()
                        .child("Choose a new main display to disable this one."),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .children(
                            editor
                                .draft
                                .layout
                                .iter()
                                .filter(|(other, mode)| other.as_str() != id && mode.mode.is_some())
                                .map(|(other, _)| {
                                    let replacement = other.clone();
                                    let disabled = id.to_owned();
                                    theme.button(
                                        (ElementId::from(other.clone()), "replacement"),
                                        &self.display_name(other),
                                        !self.busy,
                                        cx.listener(move |panel, _, _, cx| {
                                            if let Some(editor) = panel.editor.as_mut() {
                                                editor.draft.make_primary(&replacement);
                                                if let Err(error) = editor.disable(&disabled) {
                                                    panel.report_error(error);
                                                } else {
                                                    panel.status.clear();
                                                }
                                                cx.notify();
                                            }
                                        }),
                                    )
                                }),
                        )
                        .child(theme.button(
                            "cancel-main-replacement",
                            "Cancel",
                            !self.busy,
                            cx.listener(|panel, _, _, cx| {
                                if let Some(editor) = panel.editor.as_mut() {
                                    editor.replace_main = false;
                                    cx.notify();
                                }
                            }),
                        )),
                )
        });
        let mut controls = vec![
            (
                "\u{e7ad}",
                "Orientation",
                settings
                    .orientation
                    .map_or("Windows default", Orientation::label)
                    .into(),
                orientation,
            ),
            (
                ICON_DISPLAY,
                "Resolution",
                settings
                    .resolution()
                    .map_or("Windows default".into(), |(w, h)| format!("{w} × {h}")),
                resolution,
            ),
            (
                "\u{e8a3}",
                "Scale",
                settings
                    .scale_percent
                    .map_or("Leave unchanged".into(), |percent| format!("{percent}%")),
                scaling,
            ),
            (
                "\u{e823}",
                "Refresh rate",
                settings
                    .refresh_rate
                    .map_or("Windows default".into(), rate_label),
                refresh,
            ),
        ];
        // Inactive targets can report their capabilities only after activation.
        if settings.hdr_enabled.is_some()
            || self
                .displays
                .iter()
                .find(|display| display.id == id)
                .is_none_or(|display| {
                    !display.active
                        || display.settings.hdr_enabled.is_some()
                        || display.settings.resolution() != settings.resolution()
                        || display.settings.refresh_rate != settings.refresh_rate
                })
        {
            let choices = [
                ("Leave unchanged", None),
                ("On", Some(true)),
                ("Off", Some(false)),
            ];
            let value = match settings.hdr_enabled {
                None => "Leave unchanged",
                Some(true) => "On",
                Some(false) => "Off",
            };
            controls.push((
                ICON_HDR,
                "HDR",
                value.into(),
                choices
                    .into_iter()
                    .map(|(label, state)| (label.into(), Change::Hdr(state)))
                    .collect(),
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                crate::app::theme::section_title(&self.display_name(id))
                    .truncate()
                    .mb_1(),
            )
            .children(section)
            .children(controls.into_iter().map(|(glyph, label, value, options)| {
                let target = id.to_owned();
                let control = Dropdown {
                    label,
                    value,
                    options,
                    width: 180.,
                    enabled: !self.busy,
                }
                .render(theme, cx, move |panel, change, _| {
                    if let Some(editor) = panel.editor.as_mut() {
                        editor.change(&target, change);
                    }
                });
                theme.control_card(
                    theme
                        .control_row(icon(glyph, 20.), label, None)
                        .child(control),
                )
            }))
    }
}

type Options = Vec<(String, Change)>;

fn mode_options(
    editor: &Editor,
    id: &str,
    settings: DisplaySettings,
) -> (Options, Options, Options) {
    let modes = editor.modes.get(id).map(Vec::as_slice).unwrap_or_default();
    let orientation = Orientation::ALL
        .into_iter()
        .map(|value| (value.label().into(), Change::Orientation(value)))
        .collect();
    let mut dimensions: Vec<_> = modes.iter().map(|mode| (mode.width, mode.height)).collect();
    if let Some(mode) = settings.mode {
        dimensions.push((mode.width, mode.height));
    }
    dimensions.sort_unstable_by(|a, b| b.cmp(a));
    dimensions.dedup();
    let resolution = dimensions
        .into_iter()
        .map(|(w, h)| {
            let shown = if settings.orientation.is_some_and(Orientation::swaps_axes) {
                (h, w)
            } else {
                (w, h)
            };
            (
                format!("{} × {}", shown.0, shown.1),
                Change::Resolution(w, h),
            )
        })
        .collect();

    let mut candidates: Vec<_> = modes
        .iter()
        .filter(|choice| {
            settings
                .mode
                .is_some_and(|mode| (choice.width, choice.height) == (mode.width, mode.height))
        })
        .map(|choice| (choice.rate, choice.nominal))
        .collect();
    if let Some(rate) = settings.refresh_rate {
        candidates.push((rate, settings.nominal_refresh_rate));
    }
    candidates.sort_by(|a, b| b.0.hz().total_cmp(&a.0.hz()).then_with(|| a.1.cmp(&b.1)));
    let mut shown = BTreeSet::new();
    let mut refresh = vec![("Windows default".into(), Change::Refresh(None))];
    for (rate, nominal) in &candidates {
        if *nominal
            && candidates
                .iter()
                .any(|(precise, is_nominal)| !is_nominal && precise.hz().round() == rate.hz())
        {
            continue;
        }
        let label = rate_label(*rate);
        if shown.insert(label.clone()) {
            refresh.push((label, Change::Refresh(Some((*rate, *nominal)))));
        }
    }
    (orientation, resolution, refresh)
}

fn rate_label(rate: RefreshRate) -> String {
    if rate.hz().fract() == 0. {
        format!("{:.0} Hz", rate.hz())
    } else {
        format!("{:.3} Hz", rate.hz())
    }
}
