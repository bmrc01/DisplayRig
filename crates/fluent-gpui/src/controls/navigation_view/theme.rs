use gpui::{Rgba, rgb, rgba};

/// Prototype tokens. These are not yet verified against a pinned WinUI build.
#[derive(Clone, Copy)]
pub struct NavigationTheme {
    pub pane: Rgba,
    pub content: Rgba,
    pub content_border: Rgba,
    pub text: Rgba,
    pub hover: Rgba,
    pub selected: Rgba,
    pub accent: Rgba,
}

impl NavigationTheme {
    pub fn dark() -> Self {
        Self {
            pane: rgb(0x201f23),
            content: rgb(0x28272b),
            content_border: rgba(0xffffff16),
            text: rgb(0xf4f3f5),
            hover: rgb(0x38363b),
            selected: rgb(0x343237),
            accent: rgb(0xd3bfdf),
        }
    }

    pub fn light() -> Self {
        Self {
            pane: rgb(0xf4f3f6),
            content: rgb(0xffffff),
            content_border: rgba(0x00000018),
            text: rgb(0x242228),
            hover: rgb(0xece9ef),
            selected: rgb(0xe9e5ed),
            accent: rgb(0x72568a),
        }
    }
}
