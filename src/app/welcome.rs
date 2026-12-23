use anyhow::Result;
use gpui::{
    App, Bounds, Context, FocusHandle, FontWeight, Image, ImageFormat, KeyDownEvent, Window,
    WindowBounds, WindowOptions, div, img, prelude::*, px, size,
};
use std::sync::{Arc, LazyLock};

use super::{APP_ICON, BODY_FONT, ButtonStyle, Theme, ThemeChoice, WINDOW_BACKDROP};

// A cropped Windows 11 capture of the tray overflow, bundled with the executable.
static TRAY_IMAGE: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../../assets/welcome-tray.png").to_vec(),
    ))
});

pub(super) fn should_show_packaged() -> bool {
    match crate::package::welcome_seen() {
        Ok(seen) => !seen,
        Err(error) => {
            eprintln!("Could not read DisplayRig welcome state: {error}");
            false
        }
    }
}

pub(super) fn open(packaged: bool, cx: &mut App) -> Result<()> {
    open_window(ThemeChoice::load(), packaged, cx)
}

#[cfg(debug_assertions)]
pub(super) fn open_with_theme(choice: ThemeChoice, cx: &mut App) -> Result<()> {
    open_window(choice, false, cx)
}

fn open_window(choice: ThemeChoice, packaged: bool, cx: &mut App) -> Result<()> {
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(450.), px(366.)),
                cx,
            ))),
            titlebar: Some(fluent_gpui::TitleBar::window_options(
                "Welcome to DisplayRig",
            )),
            window_background: WINDOW_BACKDROP,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        },
        move |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                    .detach();
                Welcome {
                    focus,
                    choice,
                    packaged,
                }
            })
        },
    )?;
    Ok(())
}

struct Welcome {
    focus: FocusHandle,
    choice: ThemeChoice,
    packaged: bool,
}

fn acknowledge(packaged: bool, window: &mut Window) {
    if packaged && let Err(error) = crate::package::mark_welcome_seen() {
        eprintln!("Could not save DisplayRig welcome state: {error}");
    }
    window.remove_window();
}

impl Render for Welcome {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::for_window(window, self.choice);
        let packaged = self.packaged;
        let ok = theme
            .styled_button(
                "welcome-ok",
                ButtonStyle::Accent,
                true,
                move |_, window, _| {
                    acknowledge(packaged, window);
                },
            )
            .label("OK")
            .customize(|button| button.min_w(px(84.)));
        div().id("welcome").track_focus(&self.focus)
            .on_key_down(move |event: &KeyDownEvent, window, cx| match event.keystroke.key.as_str() {
                "enter" => {
                    cx.stop_propagation();
                    acknowledge(packaged, window);
                }
                "escape" => {
                    cx.stop_propagation();
                    window.remove_window();
                }
                _ => {}
            })
            .size_full().flex().flex_col().bg(theme.backdrop).text_color(theme.text).font_family(BODY_FONT)
            .child(div().h(px(32.)).flex_shrink_0().child(
                fluent_gpui::TitleBar::new("DisplayRig")
                    .theme(theme.navigation_theme())
                    .icon(img(APP_ICON.clone()).size(px(16.)))
                    .custom_caption_glyphs(true),
            ))
            .child(div().flex().flex_col().flex_1().gap_3().p_6()
                .child(div()
                    .font_family("Segoe UI Variable Display")
                    .text_size(px(20.))
                    .line_height(px(28.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("DisplayRig is in your system tray"))
                .child(div().text_size(px(14.)).line_height(px(20.)).text_color(theme.secondary)
                    .child("Click the DisplayRig icon to adjust brightness. If you don't see it, click the arrow to show hidden icons."))
                .child(div().flex().justify_center().items_center().h(px(150.)).rounded(px(8.))
                    .border_1().border_color(theme.stroke).bg(theme.content_layer)
                    .child(img(TRAY_IMAGE.clone()).w(px(340.)).h(px(140.))))
                .child(div().mt_auto().flex().justify_end().child(ok)))
    }
}
