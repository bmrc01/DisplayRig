//! Mode, refresh rate, rotation and scale choices for the selected display.
use super::{Change, Editor, format_refresh_rate};
use crate::app::DisplayPanel;
use crate::app::components::dropdown::Dropdown;
use crate::app::theme::{ButtonStyle, ICON_CHECK, ICON_DISPLAY, ICON_HDR, Theme, icon};
use crate::displays::SCALE_PERCENTAGES;
use crate::profiles::{DisplaySettings, Orientation};
use gpui::{Context, Div, ElementId, FontWeight, Window, div, prelude::*, px};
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
        let scaling = std::iter::once((tr!("unchanged").into(), Change::Scale(None)))
            .chain(scales.into_iter().map(|percent| {
                (
                    tr!("percentage", value = percent),
                    Change::Scale(Some(percent)),
                )
            }))
            .collect();
        let mut controls = vec![
            (
                "\u{e7ad}",
                tr!("orientation"),
                settings
                    .orientation
                    .map_or(tr!("windows_default"), Orientation::label)
                    .into(),
                orientation,
            ),
            (
                ICON_DISPLAY,
                tr!("resolution"),
                settings
                    .resolution()
                    .map_or(tr!("windows_default").into(), |(w, h)| {
                        tr!("dimensions", width = w, height = h)
                    }),
                resolution,
            ),
            (
                "\u{e8a3}",
                tr!("scale"),
                settings
                    .scale_percent
                    .map_or(tr!("unchanged").into(), |percent| {
                        tr!("percentage", value = percent)
                    }),
                scaling,
            ),
            (
                "\u{e823}",
                tr!("refresh_rate"),
                settings
                    .refresh_rate
                    .map_or(tr!("windows_default").into(), format_refresh_rate),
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
                (tr!("unchanged"), None),
                (tr!("on"), Some(true)),
                (tr!("off"), Some(false)),
            ];
            let value = match settings.hdr_enabled {
                None => tr!("unchanged"),
                Some(true) => tr!("on"),
                Some(false) => tr!("off"),
            };
            controls.push((
                ICON_HDR,
                tr!("hdr"),
                value.into(),
                choices
                    .into_iter()
                    .map(|(label, state)| (label.into(), Change::Hdr(state)))
                    .collect(),
            ));
        }
        let primary = Self::editor_is_primary(editor, id);
        let can_make_primary = Self::editor_can_make_primary(editor, id);
        let can_disable = Self::editor_can_disable(editor, id);
        let can_edit = !self.busy && !self.switching;
        let primary_target = id.to_owned();
        let disable_target = id.to_owned();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .mb_1()
                    .child(
                        div().min_w_0().flex_1().child(
                            crate::app::theme::section_title(&self.display_name(id)).truncate(),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(if primary {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .px_2()
                                    .py_1()
                                    .text_size(px(13.))
                                    .line_height(px(18.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.accent)
                                    .child(icon(ICON_CHECK, 13.))
                                    .child(tr!("main_display"))
                                    .into_any_element()
                            } else {
                                theme
                                    .button(
                                        (ElementId::from(id.to_owned()), "make-primary"),
                                        tr!("make_primary"),
                                        can_edit && can_make_primary,
                                        cx.listener(move |panel, _, _, cx| {
                                            panel.editor_make_primary(&primary_target, cx);
                                        }),
                                    )
                                    .into_any_element()
                            })
                            .child(
                                theme
                                    .styled_button(
                                        (ElementId::from(id.to_owned()), "disable-display"),
                                        ButtonStyle::Subtle,
                                        can_edit && can_disable,
                                        cx.listener(move |panel, _, _, cx| {
                                            panel.editor_disable_display(&disable_target, cx);
                                        }),
                                    )
                                    .icon(icon("\u{e738}", 14.))
                                    .label(tr!("disable_display"))
                                    .customize(move |el| {
                                        el.when(!can_disable, |el| {
                                            el.tooltip(move |_, cx| {
                                                cx.new(|_| {
                                                    fluent_gpui::FluentTooltip::new(
                                                        tr!("keep_one"),
                                                        theme.light,
                                                    )
                                                })
                                                .into()
                                            })
                                        })
                                    }),
                            ),
                    ),
            )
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
                tr!("dimensions", width = shown.0, height = shown.1),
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
    let mut refresh = vec![(tr!("windows_default").into(), Change::Refresh(None))];
    for (rate, nominal) in &candidates {
        if *nominal
            && candidates.iter().any(|(precise, is_nominal)| {
                if *is_nominal || !super::nominal_matches(*rate, *precise) {
                    return false;
                }
                // When both 23 and 24 are advertised for 23.976, replace only 23.
                let floor = precise.hz().floor();
                rate.hz() == floor
                    || (precise.hz() - rate.hz()).abs() < 0.01
                    || precise.hz().fract() < 0.5
                    || !candidates
                        .iter()
                        .any(|(other, nominal)| *nominal && other.hz() == floor)
            })
        {
            continue;
        }
        let label = format_refresh_rate(*rate);
        if shown.insert(label.clone()) {
            refresh.push((label, Change::Refresh(Some((*rate, *nominal)))));
        }
    }
    (orientation, resolution, refresh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::displays::VideoMode;
    use crate::profiles::{DesktopMode, Layout, Profiles, RefreshRate, arrangement::Draft};

    fn rate(millihertz: u32) -> RefreshRate {
        RefreshRate {
            numerator: millihertz,
            denominator: 1000,
        }
    }

    fn editor(rates: &[(u32, bool)], profiles: &Profiles) -> Editor {
        let settings = DisplaySettings {
            mode: Some(DesktopMode {
                width: 1920,
                height: 1080,
                x: 0,
                y: 0,
            }),
            ..Default::default()
        };
        let draft = Draft {
            layout: Layout::from([("1".into(), settings)]),
            ..Default::default()
        };
        let modes = rates
            .iter()
            .map(|&(mhz, nominal)| VideoMode {
                width: 1920,
                height: 1080,
                rate: rate(mhz),
                nominal,
            })
            .collect();
        Editor::new(draft, [("1".into(), modes)].into(), &[], profiles)
    }

    fn choices(editor: &Editor) -> Vec<(String, RefreshRate, bool)> {
        mode_options(editor, "1", editor.draft.layout["1"])
            .2
            .into_iter()
            .filter_map(|(label, change)| match change {
                Change::Refresh(Some((rate, nominal))) => Some((label, rate, nominal)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn truncated_nominals_leave_true_integer_timings_available() {
        for (low, precise, high, expected_precise) in [
            (59, 59940, 60, "59.94"),
            (23, 23976, 24, "23.98"),
            (29, 29970, 30, "29.97"),
            (119, 119880, 120, "119.88"),
            (143, 143850, 144, "143.85"),
        ] {
            let editor = editor(
                &[(low * 1000, true), (high * 1000, true), (precise, false)],
                &Profiles::default(),
            );
            let expected = [
                (tr!("frequency", rate = high), rate(high * 1000), true),
                (
                    tr!("frequency", rate = expected_precise),
                    rate(precise),
                    false,
                ),
            ];
            assert_eq!(choices(&editor), expected);
        }
    }

    #[test]
    fn fractional_above_integer_suppresses_truncated_nominal_and_formats_two_decimals() {
        for (nominal, precise, expected) in [
            (165, 165153, "165.15"),
            (144, 144006, "144.01"),
            (144, 144001, "144"),
            (59, 59951, "59.95"),
        ] {
            let editor = editor(
                &[(nominal * 1000, true), (precise, false)],
                &Profiles::default(),
            );
            assert_eq!(
                choices(&editor),
                [(tr!("frequency", rate = expected), rate(precise), false)]
            );
        }
    }

    #[test]
    fn near_integer_label_retains_precise_timing() {
        for precise in [59998, 60002] {
            let editor = editor(&[(60000, true), (precise, false)], &Profiles::default());
            assert_eq!(
                choices(&editor),
                [(tr!("frequency", rate = 60), rate(precise), false)]
            );
        }
    }

    #[test]
    fn resolution_change_checks_nominal_equivalence_in_both_directions() {
        for (selected, nominal, available, keep) in [
            (59940, false, 59000, true),
            (59940, false, 60000, false),
            (60000, true, 60002, true),
        ] {
            let mut editor = editor(&[(available, !nominal)], &Profiles::default());
            editor
                .draft
                .layout
                .get_mut("1")
                .unwrap()
                .mode
                .as_mut()
                .unwrap()
                .width = 1280;
            editor.change("1", Change::Refresh(Some((rate(selected), nominal))));
            editor.change("1", Change::Resolution(1920, 1080));
            assert_eq!(
                editor.draft.layout["1"].refresh_rate,
                keep.then_some(rate(selected))
            );
        }
    }

    #[test]
    fn historical_rates_only_appear_when_selected_in_the_draft() {
        let mut profiles = Profiles::default();
        let mut saved = editor(&[], &profiles).draft.layout;
        saved.get_mut("1").unwrap().refresh_rate = Some(rate(75000));
        profiles.entries.insert("1".into(), saved);
        let mut editor = editor(&[], &profiles);
        assert!(choices(&editor).is_empty());
        editor.change("1", Change::Refresh(Some((rate(75000), false))));
        assert_eq!(
            choices(&editor),
            [(tr!("frequency", rate = 75), rate(75000), false)]
        );
    }
}
