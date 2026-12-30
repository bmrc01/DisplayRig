//! Interactive demo scenes for full-desktop Microsoft Store screenshots.
//! Uses deterministic fixture displays and profiles without touching Windows display settings.

use super::*;
use crate::displays::{Display, VideoMode};
use crate::profiles::{DesktopMode, DisplaySettings, Layout, Orientation, Profiles, RefreshRate};
use gpui::{
    AppContext, Bounds, Pixels, QuitMode, Size, WindowBounds, WindowOptions, point, px, size,
};
use std::time::Duration;
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos,
};

struct DemoFixture {
    displays: Vec<Display>,
    active: Layout,
    profiles: Profiles,
    modes: BTreeMap<String, Vec<VideoMode>>,
}

fn build_fixture(hdr_on: bool) -> DemoFixture {
    let main_id = "demo-main".to_owned();
    let portrait_id = "demo-portrait".to_owned();
    let tv_id = "demo-tv".to_owned();

    let rate_144 = RefreshRate {
        numerator: 144,
        denominator: 1,
    };
    let rate_60 = RefreshRate {
        numerator: 60,
        denominator: 1,
    };

    let main_settings = DisplaySettings {
        orientation: Some(Orientation::Landscape),
        mode: Some(DesktopMode {
            width: 2560,
            height: 1440,
            x: 0,
            y: 0,
        }),
        refresh_rate: Some(rate_144),
        scale_percent: Some(100),
        hdr_enabled: Some(hdr_on),
        nominal_refresh_rate: false,
    };

    let portrait_settings = DisplaySettings {
        orientation: Some(Orientation::Portrait),
        mode: Some(DesktopMode {
            width: 1920,
            height: 1080,
            x: -1080,
            y: -240,
        }),
        refresh_rate: Some(rate_60),
        scale_percent: Some(100),
        hdr_enabled: None,
        nominal_refresh_rate: false,
    };

    let tv_settings = DisplaySettings {
        orientation: Some(Orientation::Landscape),
        mode: Some(DesktopMode {
            width: 3840,
            height: 2160,
            x: 0,
            y: 0,
        }),
        refresh_rate: Some(RefreshRate {
            numerator: 120,
            denominator: 1,
        }),
        scale_percent: Some(200),
        hdr_enabled: Some(true),
        nominal_refresh_rate: false,
    };

    let displays = vec![
        Display::store_fixture(
            &main_id,
            "Main monitor",
            true,
            main_settings,
            Some(70),
            hdr_on.then_some(45),
        ),
        Display::store_fixture(
            &portrait_id,
            "Portrait",
            true,
            portrait_settings,
            Some(45),
            None,
        ),
        Display::store_fixture(&tv_id, "Living room TV", false, tv_settings, None, None),
    ];

    let desk_layout = Layout::from([
        (
            main_id.clone(),
            DisplaySettings {
                hdr_enabled: None,
                ..main_settings
            },
        ),
        (portrait_id.clone(), portrait_settings),
    ]);
    let tv_layout = Layout::from([(tv_id.clone(), tv_settings)]);
    let active = Layout::from([
        (main_id.clone(), main_settings),
        (portrait_id.clone(), portrait_settings),
    ]);

    let profiles = Profiles {
        entries: BTreeMap::from([("Desk".into(), desk_layout), ("TV".into(), tv_layout)]),
        order: vec!["Desk".into(), "TV".into()],
        shortcuts: crate::shortcuts::ShortcutSettings::default(),
    };

    let modes = BTreeMap::from([
        (
            main_id,
            vec![
                VideoMode {
                    width: 2560,
                    height: 1440,
                    rate: rate_144,
                    nominal: false,
                },
                VideoMode {
                    width: 2560,
                    height: 1440,
                    rate: rate_60,
                    nominal: false,
                },
                VideoMode {
                    width: 1920,
                    height: 1080,
                    rate: rate_144,
                    nominal: false,
                },
            ],
        ),
        (
            portrait_id,
            vec![VideoMode {
                width: 1920,
                height: 1080,
                rate: rate_60,
                nominal: false,
            }],
        ),
    ]);

    DemoFixture {
        displays,
        active,
        profiles,
        modes,
    }
}

fn build_panel(
    page: Page,
    theme_choice: ThemeChoice,
    hdr_on: bool,
    fixture: &DemoFixture,
) -> DisplayPanel {
    let mut panel = DisplayPanel {
        page,
        preview_mock: true,
        store_screenshot: true,
        packaged: true,
        theme_choice,
        power_controls_fresh: true,
        snapshot_loaded: true,
        startup_enabled: Some(false),
        displays: fixture.displays.clone(),
        active: Some(fixture.active.clone()),
        profiles: Some(fixture.profiles.clone()),
        ..DisplayPanel::default()
    };
    if !hdr_on {
        panel.displays[0].sdr_brightness = None;
    }
    panel
}

async fn open_main_at(
    panel: Entity<DisplayPanel>,
    window_size: Size<Pixels>,
    offset: (f32, f32),
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<WindowHandle<DisplayPanel>> {
    let bounds = cx.update(|cx| {
        let centered = Bounds::centered(None, window_size, cx);
        Bounds::new(
            point(
                centered.origin.x + px(offset.0),
                centered.origin.y + px(offset.1),
            ),
            window_size,
        )
    });
    let window = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(fluent_gpui::TitleBar::window_options("DisplayRig")),
                window_background: WINDOW_BACKDROP,
                show: true,
                focus: true,
                window_min_size: Some(size(px(528.), px(460.))),
                ..Default::default()
            },
            move |window, cx| {
                panel.update(cx, |_, cx| {
                    cx.observe_window_appearance(window, |panel, _, cx| {
                        panel.mica.invalidate();
                        cx.notify();
                    })
                    .detach();
                });
                panel
            },
        )
        .await?;
    window.update(cx, |_, window, _| -> anyhow::Result<()> {
        show_hidden_window(native_window(window)?)?;
        window.activate_window();
        Ok(())
    })??;
    Ok(window)
}

pub(crate) fn run(scene: &str) {
    crate::i18n::Language::English.apply();
    let scene = scene.to_owned();
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            fluent_gpui::bind_text_box_keys(cx);
            cx.spawn(async move |cx| {
                match scene.as_str() {
                    "profiles" => {
                        let fixture = build_fixture(false);
                        let connected: std::collections::BTreeSet<_> =
                            fixture.displays.iter().map(|d| d.id.clone()).collect();
                        let state = crate::displays::ProfileState {
                            connected,
                            active: fixture.active.clone(),
                        };
                        let ordered: Vec<_> = fixture
                            .profiles
                            .ordered()
                            .into_iter()
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect();
                        let panel = cx.update(|cx| {
                            cx.new(|_| build_panel(Page::Home, ThemeChoice::Dark, false, &fixture))
                        });
                        open_main_at(panel, size(px(1060.), px(760.)), (120., -20.), cx)
                            .await
                            .expect("open profiles main");
                        cx.background_executor()
                            .timer(Duration::from_millis(250))
                            .await;
                        let (send, _) = async_channel::unbounded();
                        let picker = profile_picker::open_with_visibility(
                            ordered,
                            Some(&state),
                            crate::shortcuts::ShortcutSettings::default()
                                .chord(&ShortcutAction::ProfilePicker),
                            ThemeChoice::Dark,
                            send,
                            true,
                            cx,
                        )
                        .await
                        .expect("open profile picker");
                        // Let entrance animation finish, then place picker cleanly beside the main window.
                        cx.background_executor()
                            .timer(Duration::from_millis(320))
                            .await;
                        let _ = picker.update(cx, |_, window, _| {
                            if let Ok(hwnd) = native_window(window) {
                                // SAFETY: Position the owned preview picker cleanly on the primary screen.
                                unsafe {
                                    let _ = SetWindowPos(
                                        hwnd,
                                        Some(HWND_TOPMOST),
                                        480,
                                        560,
                                        0,
                                        0,
                                        SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                                    );
                                }
                            }
                        });
                    }
                    "layout" => {
                        let fixture = build_fixture(false);
                        let modes = fixture.modes.clone();
                        let panel = cx.update(|cx| {
                            cx.new(|cx| {
                                let mut panel =
                                    build_panel(Page::Home, ThemeChoice::Dark, false, &fixture);
                                panel.open_store_editor("Desk", modes, cx);
                                panel
                            })
                        });
                        open_main_at(panel, size(px(1160.), px(1120.)), (0., -10.), cx)
                            .await
                            .expect("open layout editor");
                    }
                    "tray" => {
                        let fixture = build_fixture(true);
                        let panel = cx.update(|cx| {
                            cx.new(|_| build_panel(Page::Home, ThemeChoice::Dark, true, &fixture))
                        });
                        tray_brightness::open_store_preview(panel, cx)
                            .await
                            .expect("open tray brightness");
                    }
                    "hdr" => {
                        let fixture = build_fixture(true);
                        let panel = cx.update(|cx| {
                            cx.new(|_| build_panel(Page::Home, ThemeChoice::Dark, true, &fixture))
                        });
                        open_main_at(panel, size(px(1060.), px(820.)), (0., -20.), cx)
                            .await
                            .expect("open hdr main");
                    }
                    "shortcuts" => {
                        let fixture = build_fixture(false);
                        let panel = cx.update(|cx| {
                            cx.new(|_| {
                                build_panel(Page::Shortcuts, ThemeChoice::Light, false, &fixture)
                            })
                        });
                        open_main_at(panel.clone(), size(px(1060.), px(760.)), (0., 90.), cx)
                            .await
                            .expect("open shortcuts main");
                        cx.background_executor()
                            .timer(Duration::from_millis(250))
                            .await;
                        brightness_hud::open_store_preview(panel, cx)
                            .await
                            .expect("open brightness hud");
                    }
                    "settings" => {
                        let fixture = build_fixture(false);
                        let panel = cx.update(|cx| {
                            cx.new(|_| {
                                build_panel(Page::Settings, ThemeChoice::Light, false, &fixture)
                            })
                        });
                        open_main_at(panel, size(px(1140.), px(1100.)), (0., -40.), cx)
                            .await
                            .expect("open settings main");
                    }
                    other => {
                        eprintln!(
                            "Unknown --store-scene={other}. Expected: profiles, layout, tray, hdr, shortcuts, settings"
                        );
                        cx.update(|cx| cx.quit());
                    }
                }
            })
            .detach();
        });
}
