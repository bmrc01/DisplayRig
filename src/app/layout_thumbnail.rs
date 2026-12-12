use super::Theme;
use crate::profiles::Layout;
use gpui::{Div, div, prelude::*, px};

pub(super) fn layout_thumbnail(layout: &Layout, theme: Theme, w: f32, h: f32) -> Div {
    let mut canvas = div()
        .relative()
        .flex_shrink_0()
        .w(px(w))
        .h(px(h))
        .overflow_hidden();
    let modes: Vec<_> = layout
        .values()
        .filter_map(|s| {
            let (width, height) = s.resolution()?;
            Some(crate::profiles::DesktopMode {
                width,
                height,
                ..s.mode?
            })
        })
        .filter(|m| m.width > 0 && m.height > 0)
        .collect();
    if modes.is_empty() || modes.len() != layout.len() {
        return canvas
            .flex()
            .items_center()
            .justify_center()
            .child(super::theme::icon("\u{e7f4}", 20.));
    }
    let left = modes.iter().map(|m| m.x).min().unwrap_or_default() as f64;
    let top = modes.iter().map(|m| m.y).min().unwrap_or_default() as f64;
    let width = modes
        .iter()
        .map(|m| m.x as f64 + m.width as f64 - left)
        .fold(0., f64::max);
    let height = modes
        .iter()
        .map(|m| m.y as f64 + m.height as f64 - top)
        .fold(0., f64::max);
    // Stands sit below the bottom row, outside the desktop coordinate space.
    let stand = if h >= 30. { 5. } else { 3. };
    let screen_h = h - stand;
    let scale = (w as f64 / width).min(screen_h as f64 / height);
    for m in modes {
        let x = ((w as f64 - width * scale) / 2. + (m.x as f64 - left) * scale) as f32;
        let y = ((screen_h as f64 - height * scale) / 2. + (m.y as f64 - top) * scale) as f32;
        let mw = (m.width as f64 * scale) as f32;
        let mh = (m.height as f64 * scale) as f32;
        let ink = if m.is_primary() {
            theme.accent
        } else {
            theme.secondary
        };
        let bottom = (m.y as f64 + m.height as f64 - top) == height;
        canvas = canvas.child(
            div()
                .absolute()
                .left(px(x + 1.))
                .top(px(y + 1.))
                .w(px((mw - 2.).max(1.)))
                .h(px((mh - 2.).max(1.)))
                .rounded(px(2.))
                .border_1()
                .border_color(ink)
                .bg(if m.is_primary() {
                    theme.selection
                } else {
                    theme.inset
                })
                .when(m.is_primary() && mw > 12. && mh > 9., |el| {
                    el.child(
                        div()
                            .absolute()
                            .inset(px(1.))
                            .rounded(px(1.))
                            .bg(theme.accent),
                    )
                }),
        );
        if bottom && mw > 9. {
            let center = x + mw / 2.;
            let base = (mw * 0.4).clamp(6., 16.);
            canvas = canvas
                .child(
                    div()
                        .absolute()
                        .left(px(center - 1.))
                        .top(px(y + mh - 1.))
                        .w(px(2.))
                        .h(px(stand))
                        .bg(ink),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(center - base / 2.))
                        .top(px(y + mh + stand - 1.5))
                        .w(px(base))
                        .h(px(1.5))
                        .rounded_full()
                        .bg(ink),
                );
        }
    }
    canvas
}
