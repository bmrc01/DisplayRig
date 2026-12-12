use crate::app::{DisplayPanel, Theme};
use gpui::{Context, Div, ElementId, div, prelude::*, px};

pub(in crate::app) struct Dropdown<T> {
    pub label: &'static str,
    pub value: String,
    pub options: Vec<(String, T)>,
    pub width: f32,
    pub enabled: bool,
}

impl<T: Copy + 'static> Dropdown<T> {
    pub(in crate::app) fn render(
        self,
        theme: Theme,
        cx: &Context<DisplayPanel>,
        on_select: impl Fn(&mut DisplayPanel, T, &mut Context<DisplayPanel>) + 'static,
    ) -> Div {
        let owner = cx.entity().downgrade();
        let Self {
            label,
            value,
            options,
            width,
            enabled,
        } = self;
        let selected = options.iter().position(|(option, _)| option == &value);
        let values: Vec<_> = options.iter().map(|(_, value)| *value).collect();
        let theme = (if theme.light {
            fluent_gpui::ComboBoxTheme::light()
        } else {
            fluent_gpui::ComboBoxTheme::dark()
        })
        .with_accent(theme.accent);
        div().flex_shrink_0().child(
            fluent_gpui::ComboBox::new((ElementId::from(label), "combo"), label)
                .show_header(false)
                .items(
                    options
                        .into_iter()
                        .enumerate()
                        .map(|(i, (name, _))| fluent_gpui::ComboBoxItem::new(i, name)),
                )
                .selected(selected)
                .placeholder(value)
                .width(px(width.max(fluent_gpui::SettingsCard::INPUT_MIN_WIDTH)))
                .enabled(enabled)
                .theme(theme)
                .on_selection_changed(move |index, _, cx| {
                    if let Some(value) = values.get(index).copied() {
                        let _ = owner.update(cx, |panel, cx| {
                            on_select(panel, value, cx);
                            cx.notify();
                        });
                    }
                }),
        )
    }
}
