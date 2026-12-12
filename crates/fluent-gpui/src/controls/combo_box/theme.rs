use crate::primitives::control_tokens::ControlTokens;
use gpui::{Rgba, rgba};

/// State-level colors from WinUI's light/dark ComboBox resources.
/// Provide the host accent variant with `with_accent`.
#[derive(Clone, Copy)]
pub struct ComboBoxTheme {
    pub field: Rgba,
    pub field_hover: Rgba,
    pub field_pressed: Rgba,
    pub field_disabled: Rgba,
    pub field_border: Rgba,
    pub field_border_emphasis: Rgba,
    pub field_elevation_bottom: bool,
    pub text: Rgba,
    pub text_secondary: Rgba,
    pub text_tertiary: Rgba,
    pub text_disabled: Rgba,
    pub focus: Rgba,
    pub popup: Rgba,
    pub popup_border: Rgba,
    pub option_hover: Rgba,
    pub option_pressed: Rgba,
    pub accent: Rgba,
}

impl ComboBoxTheme {
    pub fn dark() -> Self {
        let control = ControlTokens::dark();
        Self {
            field: control.fill,
            field_hover: control.fill_hover,
            field_pressed: control.fill_pressed,
            field_disabled: control.fill_disabled,
            field_border: control.stroke,
            field_border_emphasis: control.stroke_secondary,
            field_elevation_bottom: false,
            text: control.text,
            text_secondary: control.text_secondary,
            text_tertiary: control.text_tertiary,
            text_disabled: control.text_disabled,
            focus: control.focus_outer,
            popup: crate::MaterialTokens::for_theme(false).combo.fallback,
            popup_border: rgba(0x00000033),
            option_hover: control.subtle_hover,
            option_pressed: control.subtle_pressed,
            accent: rgba(0x60cdffff),
        }
    }

    pub fn light() -> Self {
        let control = ControlTokens::light();
        Self {
            field: control.fill,
            field_hover: control.fill_hover,
            field_pressed: control.fill_pressed,
            field_disabled: control.fill_disabled,
            field_border: control.stroke,
            field_border_emphasis: control.stroke_secondary,
            field_elevation_bottom: true,
            text: control.text,
            text_secondary: control.text_secondary,
            text_tertiary: control.text_tertiary,
            text_disabled: control.text_disabled,
            focus: control.focus_outer,
            popup: crate::MaterialTokens::for_theme(true).combo.fallback,
            popup_border: rgba(0x0000000f),
            option_hover: control.subtle_hover,
            option_pressed: control.subtle_pressed,
            accent: rgba(0x005fb8ff),
        }
    }

    pub fn with_accent(mut self, accent: Rgba) -> Self {
        self.accent = accent;
        self
    }
}
