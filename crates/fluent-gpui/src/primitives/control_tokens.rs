use gpui::{Rgba, rgba};

/// Shared, non-accent WinUI resources used by multiple controls.
#[derive(Clone, Copy)]
pub(crate) struct ControlTokens {
    pub fill: Rgba,
    pub fill_hover: Rgba,
    pub fill_pressed: Rgba,
    pub fill_disabled: Rgba,
    pub text: Rgba,
    pub text_secondary: Rgba,
    pub text_tertiary: Rgba,
    pub text_disabled: Rgba,
    pub stroke: Rgba,
    pub stroke_secondary: Rgba,
    pub focus_outer: Rgba,
    pub subtle_hover: Rgba,
    pub subtle_pressed: Rgba,
}

impl ControlTokens {
    pub(crate) fn dark() -> Self {
        Self {
            fill: rgba(0xffffff0f),
            fill_hover: rgba(0xffffff15),
            fill_pressed: rgba(0xffffff08),
            fill_disabled: rgba(0xffffff0b),
            text: rgba(0xffffffff),
            text_secondary: rgba(0xffffffc5),
            text_tertiary: rgba(0xffffff87),
            text_disabled: rgba(0xffffff5d),
            stroke: rgba(0xffffff12),
            stroke_secondary: rgba(0xffffff18),
            focus_outer: rgba(0xffffffff),
            subtle_hover: rgba(0xffffff0f),
            subtle_pressed: rgba(0xffffff0a),
        }
    }

    pub(crate) fn light() -> Self {
        Self {
            fill: rgba(0xffffffb3),
            fill_hover: rgba(0xf9f9f980),
            fill_pressed: rgba(0xf9f9f94d),
            fill_disabled: rgba(0xf9f9f94d),
            text: rgba(0x000000e4),
            text_secondary: rgba(0x0000009e),
            text_tertiary: rgba(0x00000072),
            text_disabled: rgba(0x0000005c),
            stroke: rgba(0x0000000f),
            stroke_secondary: rgba(0x00000029),
            focus_outer: rgba(0x000000e4),
            subtle_hover: rgba(0x00000009),
            subtle_pressed: rgba(0x00000006),
        }
    }
}
