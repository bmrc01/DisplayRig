//! Windows compositor smoke: cargo run --features visual-fixture --example materials_smoke
//! The window is non-activating and placed off-screen. GPUI frame readback
//! validates scene alpha and grain. Pass `-- --require-native` to reject solid fallbacks.

#[cfg(all(windows, feature = "visual-fixture"))]
mod probe {
    use fluent_gpui::{MaterialSurface, SystemMaterial};
    use gpui::{
        App, Bounds, Window, WindowBounds, WindowOptions, div, point, prelude::*, px, rgba, size,
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
    };

    struct Fixture(MaterialSurface);

    thread_local! {
        static FELL_BACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    impl Render for Fixture {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .size_full()
                .bg(self.0.background())
                .children(self.0.grain())
                .child(div().flex_1().h_full())
                .child(div().flex_1().h_full().bg(rgba(0x33aadd80)))
        }
    }

    const STEPS: [(SystemMaterial, bool, i32); 7] = [
        (
            SystemMaterial::DesktopAcrylic,
            false,
            DWMSBT_TRANSIENTWINDOW.0,
        ),
        (
            SystemMaterial::DesktopAcrylicThin,
            false,
            DWMSBT_TRANSIENTWINDOW.0,
        ),
        (SystemMaterial::Mica, false, DWMSBT_MAINWINDOW.0),
        (SystemMaterial::MicaAlt, true, DWMSBT_TABBEDWINDOW.0),
        (
            SystemMaterial::DesktopAcrylic,
            true,
            DWMSBT_TRANSIENTWINDOW.0,
        ),
        (
            SystemMaterial::DesktopAcrylicThin,
            true,
            DWMSBT_TRANSIENTWINDOW.0,
        ),
        (SystemMaterial::Solid, true, DWMSBT_NONE.0),
    ];

    fn get(window: &Window, attribute: DWMWINDOWATTRIBUTE) -> Option<i32> {
        let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        let mut result = 0i32;
        // SAFETY: The HWND belongs to this live GPUI window and DWM fills one i32.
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

    fn verify_step(index: usize, window: &mut Window, cx: &mut App) {
        let (material, light, expected) = STEPS[index];
        let surface = material.apply_surface(window, light);
        let native = surface.is_native();
        window
            .root::<Fixture>()
            .flatten()
            .unwrap()
            .update(cx, |fixture, cx| {
                fixture.0 = surface;
                cx.notify();
            });
        window.on_next_frame(move |window, cx| {
            let current = get(window, DWMWA_SYSTEMBACKDROP_TYPE);
            let acrylic = expected == DWMSBT_TRANSIENTWINDOW.0;
            assert_eq!(matches!(surface, MaterialSurface::DwmAcrylic { .. }), acrylic && native);
            if native {
                assert_eq!(current, Some(expected), "{material:?}");
            } else {
                if material != SystemMaterial::Solid {
                    FELL_BACK.set(true);
                    eprintln!("{material:?} light={light}: solid fallback");
                }
                if let Some(current) = current {
                    assert_eq!(current, DWMSBT_NONE.0, "{material:?} fallback");
                }
            }

            let image = window.render_to_image().expect("read GPUI scene");
            let y = image.height() / 2;
            let background = image.get_pixel(image.width() / 4, y)[3];
            let tint = image.get_pixel(image.width() * 3 / 4, y)[3];
            let grain = if native && acrylic { 5. / 255. } else { 0. };
            let alpha = 1. - (1. - surface.background().a) * (1. - grain);
            let expected = (255. * alpha).round() as u8;
            assert!(
                background.abs_diff(expected) <= 1,
                "{material:?} background alpha {background}, expected {expected}"
            );
            assert!(
                tint.abs_diff((128. + 127. * alpha).round() as u8) <= 1,
                "{material:?} tint alpha {tint}"
            );
            if native && acrylic {
                let mut samples = (1..image.width() / 2).map(|x| image.get_pixel(x, y)[0]);
                let first = samples.next().unwrap();
                assert!(samples.any(|v| v != first), "{material:?} missing grain");
                // Grain must repeat at the physical tile edge independently of DPI.
                for x in 1..32 {
                    assert_eq!(
                        image.get_pixel(x, y),
                        image.get_pixel(x + 256, y),
                        "{material:?} grain tile at {x}"
                    );
                }
            }
            eprintln!(
                "{material:?} light={light}: native={native}, DWM={current:?}, alpha={background}/{tint}"
            );
            if index + 1 == STEPS.len() {
                cx.quit();
            } else {
                verify_step(index + 1, window, cx);
            }
        });
        window.refresh();
    }

    pub(super) fn run() -> Result<(), &'static str> {
        if std::env::args_os().any(|arg| arg == "--require-composition") {
            return Err("gpui-pre 0.3.16 uses DWM for Acrylic. Use --require-native to test DWM.");
        }
        gpui_platform::application().run(|cx: &mut App| {
            let display = cx.displays()[0].visible_bounds();
            cx.spawn(async move |cx| {
                let handle = cx
                    .open_window(
                        WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(Bounds {
                                origin: point(
                                    display.origin.x - px(720.),
                                    display.origin.y - px(220.),
                                ),
                                size: size(px(620.), px(100.)),
                            })),
                            titlebar: None,
                            show: true,
                            focus: false,
                            ..Default::default()
                        },
                        |_, cx| cx.new(|_| Fixture(MaterialSurface::Solid(rgba(0xffffffff)))),
                    )
                    .await
                    .expect("open off-screen material smoke window");
                handle
                    .update(cx, |_, window, _| {
                        // GPUI runs next-frame callbacks before drawing that
                        // frame; let it lay out and paint the fixture first.
                        window.on_next_frame(|window, cx| verify_step(0, window, cx));
                        window.refresh();
                    })
                    .expect("schedule material smoke test");
            })
            .detach();
        });
        if FELL_BACK.get() && std::env::args_os().any(|arg| arg == "--require-native") {
            return Err("A native material fell back to a solid surface");
        }
        Ok(())
    }
}

fn main() -> Result<(), &'static str> {
    #[cfg(all(windows, feature = "visual-fixture"))]
    probe::run()?;
    #[cfg(not(all(windows, feature = "visual-fixture")))]
    eprintln!("Run on Windows with --features visual-fixture.");
    Ok(())
}
