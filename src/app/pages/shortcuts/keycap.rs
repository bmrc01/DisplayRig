use crate::app::theme::Theme;
#[cfg(test)]
use gpui::{Context, Window};
use gpui::{Div, FontWeight, Role, div, prelude::*, px};

pub(in crate::app) fn micro_keycap(label: impl Into<String>, theme: Theme) -> Div {
    let label = label.into();
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h(px(20.))
        .min_w(px(20.))
        .px(px(5.))
        .rounded(px(4.))
        .border_1()
        .border_color(theme.stroke)
        .bg(theme.inset)
        .text_color(theme.text)
        .text_size(px(11.))
        .line_height(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(match label.as_str() {
            key if key == tr!("key_win") => div().child(windows_key_mark(10., theme.text)),
            key if key == tr!("key_shift") => div().text_size(px(13.)).child("⇧"),
            _ => div().child(label),
        })
}

pub(in crate::app) fn shortcut_keycap(
    label: String,
    theme: Theme,
    invalid: bool,
    large: bool,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .h(px(if large { 50. } else { 26. }))
        .min_w(px(if large { 50. } else { 28. }))
        .px(px(if large { 18. } else { 6. }))
        .rounded(px(if large { 8. } else { 4. }))
        .border_1()
        .border_color(if invalid {
            theme.error
        } else if large {
            theme.accent
        } else {
            theme.stroke
        })
        .bg(if invalid {
            theme.error.alpha(0.14)
        } else if !large {
            theme.inset
        } else {
            theme.accent
        })
        .text_color(if invalid {
            theme.error
        } else if !large {
            theme.text
        } else {
            theme.on_accent
        })
        .text_size(px(if large { 18. } else { 12. }))
        .line_height(px(if large { 24. } else { 16. }))
        .font_weight(FontWeight::SEMIBOLD)
        .child(match label.as_str() {
            key if key == tr!("key_win") => div().child(windows_key_mark(
                if large { 18. } else { 12. },
                if invalid {
                    theme.error
                } else if !large {
                    theme.text
                } else {
                    theme.on_accent
                },
            )),
            key if key == tr!("key_shift") => div()
                .text_size(px(if large { 24. } else { 16. }))
                .child("⇧"),
            _ => div().child(label),
        })
}

fn windows_key_mark(side: f32, color: gpui::Rgba) -> gpui::Stateful<Div> {
    let gap = px(2.);
    let tile = (px(side) - gap) / 2.;
    let row = || {
        div()
            .flex()
            .gap(gap)
            .children((0..2).map(|_| div().size(tile).flex_shrink_0().bg(color)))
    };
    div()
        .size(px(side))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(gap)
        .id("windows-key-mark")
        .role(Role::Image)
        .aria_label(tr!("key_windows"))
        .child(row())
        .child(row())
}

#[cfg(test)]
#[test]
#[ignore = "uses a hidden GPUI window on a real Windows desktop"]
fn windows_keycaps_draw_without_a_private_font_glyph() {
    struct KeycapPreview;

    impl gpui::Render for KeycapPreview {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let dark = Theme::for_window(window, crate::app::theme::ThemeChoice::Dark);
            let light = Theme::for_window(window, crate::app::theme::ThemeChoice::Light);
            div().flex().gap(px(16.)).children(
                [(dark, false), (light, false), (dark, true), (light, true)]
                    .into_iter()
                    .flat_map(|(theme, invalid)| {
                        [
                            shortcut_keycap("Win".into(), theme, invalid, false),
                            shortcut_keycap("Win".into(), theme, invalid, true),
                        ]
                    }),
            )
        }
    }

    gpui_platform::application()
        .with_quit_mode(gpui::QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                let window = cx
                    .open_window(
                        gpui::WindowOptions {
                            show: false,
                            focus: false,
                            ..Default::default()
                        },
                        |_, cx| cx.new(|_| KeycapPreview),
                    )
                    .await
                    .expect("open isolated keycap preview");
                cx.update(|cx| {
                    cx.update_window(gpui::AnyWindowHandle::from(window), |_, window, cx| {
                        window.draw(cx).clear(cx)
                    })
                    .expect("draw both Windows keycap sizes");
                    cx.quit();
                });
            })
            .detach();
        });
}
