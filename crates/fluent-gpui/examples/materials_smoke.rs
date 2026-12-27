//! Windows compositor smoke: cargo run --features visual-fixture --example materials_smoke
//! The window is non-activating and placed off-screen. GPUI frame readback
//! validates scene alpha; DWM readback validates the OS-side material selection.

#[cfg(all(windows, feature = "visual-fixture"))]
mod probe {
    use fluent_gpui::SystemMaterial;
    use gpui::{
        App, Bounds, Window, WindowBounds, WindowOptions, div, point, prelude::*, px, rgba, size,
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
    };

    struct Fixture;

    impl Render for Fixture {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .size_full()
                .child(div().flex_1().h_full())
                .child(div().flex_1().h_full().bg(rgba(0x33aadd80)))
        }
    }

    #[derive(Clone, Copy)]
    enum ExpectedBackdrop {
        Dwm(i32),
        Acrylic,
    }

    const STEPS: [(SystemMaterial, bool, ExpectedBackdrop); 7] = [
        (
            SystemMaterial::DesktopAcrylic,
            false,
            ExpectedBackdrop::Acrylic,
        ),
        (
            SystemMaterial::DesktopAcrylicThin,
            false,
            ExpectedBackdrop::Acrylic,
        ),
        (
            SystemMaterial::Mica,
            false,
            ExpectedBackdrop::Dwm(DWMSBT_MAINWINDOW.0),
        ),
        (
            SystemMaterial::MicaAlt,
            true,
            ExpectedBackdrop::Dwm(DWMSBT_TABBEDWINDOW.0),
        ),
        (
            SystemMaterial::DesktopAcrylic,
            true,
            ExpectedBackdrop::Acrylic,
        ),
        (
            SystemMaterial::DesktopAcrylicThin,
            true,
            ExpectedBackdrop::Acrylic,
        ),
        (
            SystemMaterial::Solid,
            true,
            ExpectedBackdrop::Dwm(DWMSBT_NONE.0),
        ),
    ];

    fn get(window: &Window, attribute: DWMWINDOWATTRIBUTE) -> Option<i32> {
        let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        let mut result = 0i32;
        // The HWND belongs to this live GPUI window; DWM fills one i32.
        unsafe {
            DwmGetWindowAttribute(
                HWND(handle.hwnd.get() as _),
                attribute,
                (&mut result as *mut i32).cast(),
                std::mem::size_of::<i32>() as u32,
            )
        }
        .ok()?;
        Some(result)
    }

    fn verify_step(index: usize, window: &mut Window) {
        let (material, light, expected) = STEPS[index];
        let native = material.apply(window, light);
        window.on_next_frame(move |window, cx| {
            let current = get(window, DWMWA_SYSTEMBACKDROP_TYPE);
            if native {
                match expected {
                    ExpectedBackdrop::Dwm(kind) => assert_eq!(current, Some(kind), "{material:?}"),
                    ExpectedBackdrop::Acrylic => assert!(
                        current == Some(DWMSBT_NONE.0) || current == Some(DWMSBT_TRANSIENTWINDOW.0),
                        "{material:?} unexpected DWM backdrop {current:?}"
                    ),
                }
            } else if let Some(current) = current {
                assert_eq!(current, DWMSBT_NONE.0, "{material:?} fallback");
            }

            let image = window.render_to_image().expect("read GPUI scene");
            let y = image.height() / 2;
            let clear = image.get_pixel(image.width() / 4, y)[3];
            let tint = image.get_pixel(image.width() * 3 / 4, y)[3];
            if native {
                assert_eq!(clear, 0, "{material:?} clear alpha");
                assert!(
                    (127..=129).contains(&tint),
                    "{material:?} tint alpha {tint}"
                );
            } else {
                assert_eq!((clear, tint), (255, 255), "{material:?} opaque fallback");
            }
            eprintln!(
                "{material:?} light={light}: native={native}, DWM={current:?}, alpha={clear}/{tint}"
            );
            if index + 1 == STEPS.len() {
                cx.quit();
            } else {
                verify_step(index + 1, window);
            }
        });
        window.refresh();
    }

    pub(super) fn run() {
        gpui_platform::application().run(|cx: &mut App| {
            let display = cx.displays()[0].visible_bounds();
            let handle = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds {
                            origin: point(display.origin.x - px(280.), display.origin.y - px(220.)),
                            size: size(px(180.), px(100.)),
                        })),
                        titlebar: None,
                        show: true,
                        focus: false,
                        ..Default::default()
                    },
                    |_, cx| cx.new(|_| Fixture),
                )
                .expect("open off-screen material smoke window");
            handle
                .update(cx, |_, window, _| {
                    // GPUI runs next-frame callbacks before drawing that
                    // frame; let it lay out and paint the fixture first.
                    window.on_next_frame(|window, _| verify_step(0, window));
                    window.refresh();
                })
                .expect("schedule material smoke test");
        });
    }
}

fn main() {
    #[cfg(all(windows, feature = "visual-fixture"))]
    probe::run();
    #[cfg(not(all(windows, feature = "visual-fixture")))]
    eprintln!("Run on Windows with --features visual-fixture.");
}
