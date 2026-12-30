use crate::app::theme::{ButtonStyle, Theme, icon};
use gpui::{App, Window, prelude::*, px};

pub(in crate::app) fn monitor_off_icon() -> gpui::Div {
    icon("\u{ea14}", 16.)
}

pub(in crate::app) fn monitor_off_label(display: &crate::displays::Display, ready: bool) -> String {
    let name = &display.name;
    if ready {
        tr!("turn_off", name = name, warning = tr!("power_warning"))
    } else {
        tr!("power_unavailable", name = name)
    }
}

pub(in crate::app) fn monitor_off_button(
    id: gpui::SharedString,
    theme: Theme,
    enabled: bool,
    label: String,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> fluent_gpui::Button {
    monitor_off_button_with_tooltip(id, theme, enabled, label, true, on_click)
}

pub(in crate::app) fn monitor_off_button_with_tooltip(
    id: gpui::SharedString,
    theme: Theme,
    enabled: bool,
    label: String,
    show_tooltip: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> fluent_gpui::Button {
    let tooltip = label.clone();
    theme
        .styled_button(id, ButtonStyle::Subtle, enabled, on_click)
        .customize(move |el| {
            el.w(px(32.))
                .px_0()
                .flex_shrink_0()
                .aria_label(label)
                .when(show_tooltip, |el| {
                    el.tooltip(move |_, cx| {
                        cx.new(|_| fluent_gpui::FluentTooltip::new(tooltip.clone(), theme.light))
                            .into()
                    })
                })
        })
        .icon(monitor_off_icon())
}
