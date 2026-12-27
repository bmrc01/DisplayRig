//! Non-activating, off-screen RadioButtons fixture for visual comparison.
//! Example: `cargo run --locked --example radio_button_capture --features visual-fixture -- dark 0 <output.png>`
use std::path::PathBuf;

use fluent_gpui::RadioButtons;
use gpui::{
    App, Bounds, IntoElement, Render, Window, WindowBounds, WindowOptions, div, prelude::*, px,
    rgb, size,
};

struct Fixture {
    light: bool,
    selected: usize,
    accent: gpui::Rgba,
}

impl Render for Fixture {
    fn render(&mut self, _window: &mut Window, _cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .w(px(150.))
            .h(px(152.))
            .bg(rgb(if self.light { 0xf3f3f3 } else { 0x202020 }))
            .pl(px(12.))
            .pt(px(12.))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(19.))
                    .text_color(rgb(if self.light { 0x000000 } else { 0xffffff }))
                    .child("Options:"),
            )
            .child(
                div().mt(px(8.)).child(
                    RadioButtons::new(
                        "capture-radio-group",
                        "Options",
                        ["Option 1", "Option 2", "Option 3"],
                    )
                    .selected(self.selected)
                    .light_theme(self.light)
                    .with_accent(self.accent),
                ),
            )
    }
}

#[cfg(target_os = "windows")]
fn gallery_accent(light: bool) -> gpui::Rgba {
    use std::sync::OnceLock;
    use windows::UI::ViewManagement::{UIColorType, UISettings};
    static DARK: OnceLock<Option<gpui::Rgba>> = OnceLock::new();
    static LIGHT: OnceLock<Option<gpui::Rgba>> = OnceLock::new();
    let color = (if light { &LIGHT } else { &DARK }).get_or_init(|| {
        let settings = UISettings::new().ok()?;
        let color = settings
            .GetColorValue(if light {
                UIColorType::AccentDark1
            } else {
                UIColorType::AccentLight2
            })
            .ok()?;
        Some(gpui::rgb(u32::from_be_bytes([
            0, color.R, color.G, color.B,
        ])))
    });
    color.unwrap_or_else(|| gpui::rgb(if light { 0x005fb8 } else { 0x60cdff }))
}

#[cfg(not(target_os = "windows"))]
fn gallery_accent(light: bool) -> gpui::Rgba {
    gpui::rgb(if light { 0x005fb8 } else { 0x60cdff })
}

fn main() {
    let mut args = std::env::args().skip(1);
    let theme = args.next().unwrap_or_else(|| "dark".into());
    let selected = args
        .next()
        .unwrap_or_else(|| "0".into())
        .parse::<usize>()
        .expect("selected index");
    let path = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("fluent-gpui-radio-candidate.png"));
    let light = match theme.as_str() {
        "light" => true,
        "dark" => false,
        _ => panic!("theme must be light or dark"),
    };
    assert!(selected < 3);
    gpui_platform::application().run(move |cx: &mut App| {
        let visible = cx.displays()[0].visible_bounds();
        let origin = gpui::point(visible.origin.x - px(220.), visible.origin.y - px(220.));
        let output = path.clone();
        cx.spawn(async move |cx| {
            let handle = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds {
                            origin,
                            size: size(px(150.), px(152.)),
                        })),
                        show: true,
                        focus: false,
                        ..Default::default()
                    },
                    move |_, cx| {
                        cx.new(|_| Fixture {
                            light,
                            selected,
                            accent: gallery_accent(light),
                        })
                    },
                )
                .await
                .expect("open non-activating off-screen fixture");
            cx.update_window(*handle, move |_, window, _| {
                window.on_next_frame(move |window, cx| {
                    let image = window.render_to_image().expect("read fixture pixels");
                    image.save(&output).expect("save fixture capture");
                    eprintln!(
                        "saved {}x{} candidate to {}",
                        image.width(),
                        image.height(),
                        output.display()
                    );
                    cx.quit();
                });
                window.refresh();
            })
            .expect("schedule off-screen fixture capture");
        })
        .detach();
    });
}
