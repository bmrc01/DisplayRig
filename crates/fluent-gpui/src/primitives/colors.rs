use gpui::{Rgba, rgb, rgba};

pub(crate) fn primary(light: bool) -> Rgba {
    if light {
        rgba(0x000000e4)
    } else {
        rgb(0xffffff)
    }
}

pub(crate) fn system_fallback_accent(light: bool) -> Rgba {
    rgb(if light { 0x005fb8 } else { 0x60cdff })
}

pub(crate) fn accent_opacity(accent: Rgba, opacity: f32) -> Rgba {
    Rgba {
        a: accent.a * opacity,
        ..accent
    }
}
