//! In-process WinUI geometry candidate captures for ToggleSwitch and Slider.
//!
//! Examples (Windows):
//! `cargo run --locked --example toggle_slider_capture --features visual-fixture -- slider 0 <output.png>`
//! `cargo run --locked --example toggle_slider_capture --features visual-fixture -- slider 50 <output.png>`
//! `cargo run --locked --example toggle_slider_capture --features visual-fixture -- toggle off <output.png>`
//!
//! Captures use a #202020 background and the dark theme AccentLight2 system accent
//! (falling back to #60CDFF). Slider and ToggleSwitch each use a 200x32 control
//! surface. Compare the Slider's full surface to the Gallery's equal 200x32
//! crop. The non-activating capture window is positioned fully outside the
//! visible desktop bounds.

use fluent_gpui::{Slider, ToggleSwitch};
use gpui::{
    App, Bounds, IntoElement, Render, Window, WindowBounds, WindowOptions, div, prelude::*, px,
    rgb, size,
};
use std::path::PathBuf;

#[derive(Clone, Copy)]
enum Capture {
    Slider { value: f32 },
    Toggle { on: bool },
}

struct Fixture {
    capture: Capture,
    accent: gpui::Rgba,
}

impl Render for Fixture {
    fn render(&mut self, _window: &mut Window, _cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let width = match self.capture {
            Capture::Slider { .. } => 200.,
            Capture::Toggle { .. } => 200.,
        };
        let surface = div().w(px(width)).h(px(32.)).bg(rgb(0x202020));
        match self.capture {
            Capture::Slider { value } => surface.child(
                Slider::new("baseline-slider", "Slider")
                    .value(value)
                    .fill_width()
                    .light_theme(false)
                    .with_accent(self.accent),
            ),
            Capture::Toggle { on } => surface.child(
                ToggleSwitch::new("baseline-toggle", "Toggle switch")
                    .on(on)
                    .light_theme(false)
                    .with_accent(self.accent),
            ),
        }
    }
}

#[cfg(target_os = "windows")]
fn system_dark_accent() -> gpui::Rgba {
    use std::sync::OnceLock;
    use windows::UI::ViewManagement::{UIColorType, UISettings};

    static ACCENT: OnceLock<Option<gpui::Rgba>> = OnceLock::new();
    ACCENT
        .get_or_init(|| {
            let color = UISettings::new()
                .ok()?
                .GetColorValue(UIColorType::AccentLight2)
                .ok()?;
            Some(gpui::rgb(u32::from_be_bytes([
                0, color.R, color.G, color.B,
            ])))
        })
        .unwrap_or_else(|| gpui::rgb(0x60cdff))
}

#[cfg(not(target_os = "windows"))]
fn system_dark_accent() -> gpui::Rgba {
    gpui::rgb(0x60cdff)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_else(|| "slider".to_owned());
    let state = args.next().unwrap_or_else(|| "0".to_owned());
    let capture = match (mode.as_str(), state.as_str()) {
        ("slider", "0") => Capture::Slider { value: 0. },
        ("slider", "50") => Capture::Slider { value: 50. },
        ("toggle", "off") => Capture::Toggle { on: false },
        ("toggle", "on") => Capture::Toggle { on: true },
        _ => panic!("usage: toggle_slider_capture <slider 0|50 | toggle off|on> [output.png]"),
    };
    let output = args.next().map(PathBuf::from).unwrap_or_else(|| {
        std::env::temp_dir().join(format!("fluent-gpui-{mode}-{state}-dark.png"))
    });

    let width = match capture {
        Capture::Slider { .. } => 200.,
        Capture::Toggle { .. } => 200.,
    };
    gpui_platform::application().run(move |cx: &mut App| {
        let visible = cx.displays()[0].visible_bounds();
        let origin = gpui::point(
            visible.origin.x - px(width + 50.),
            visible.origin.y - px(82.),
        );
        let path = output.clone();
        cx.spawn(async move |cx| {
            let window = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds {
                            origin,
                            size: size(px(width), px(32.)),
                        })),
                        show: true,
                        focus: false,
                        ..Default::default()
                    },
                    move |_, cx| {
                        cx.new(|_| Fixture {
                            capture,
                            accent: system_dark_accent(),
                        })
                    },
                )
                .await
                .expect("open offscreen non-activating fixture window");
            cx.update_window(*window, move |_, window, _| {
                window.on_next_frame(move |window, cx| {
                    let image = window.render_to_image().expect("read back fixture window");
                    assert!(image.width() >= width as u32 && image.height() >= 32);
                    image.save(&path).expect("save PNG capture");
                    eprintln!(
                        "saved {}x{} image to {}",
                        image.width(),
                        image.height(),
                        path.display()
                    );
                    cx.quit();
                });
                window.refresh();
            })
            .expect("schedule fixture capture");
        })
        .detach();
    });
}
