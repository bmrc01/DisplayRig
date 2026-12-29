use super::*;
use gpui::{
    AnyWindowHandle, Bounds, Pixels, QuitMode, WindowBounds, WindowOptions, canvas, div, px, size,
};
use gpui::{App, prelude::*};
use std::cell::RefCell;
use std::time::Duration;

fn check_page(name: &str, scroll: &gpui::ScrollHandle, w: &mut Window, cx: &mut App) {
    w.draw(cx).clear(cx);
    let base_theme = Theme::for_window(w, ThemeChoice::System);
    let native_mica = fluent_gpui::SystemMaterial::Mica.apply(w, base_theme.light);
    let theme = base_theme.with_mica(native_mica);
    let nav = theme.navigation_theme();
    assert_eq!(nav.pane.a, theme.backdrop.a);
    assert!(nav.content.a < 1.);
    let opposite = if theme.light {
        ThemeChoice::Dark
    } else {
        ThemeChoice::Light
    };
    let fallback = Theme::for_window(w, opposite);
    assert_eq!(fallback.backdrop.a, 1.);
    assert_eq!(fallback.navigation_theme().pane, fallback.backdrop);
    let opposite_mica = fluent_gpui::SystemMaterial::Mica.apply(w, fallback.light);
    assert_eq!(opposite_mica, native_mica);
    let _ = fluent_gpui::SystemMaterial::Mica.apply(w, theme.light);

    let bounds = scroll.bounds();
    let limit = scroll.max_offset().y;
    let before = scroll.offset().y;
    assert!(
        bounds.size.height > px(0.) && bounds.bottom() <= w.viewport_size().height + px(1.),
        "{name}: {bounds:?}"
    );
    assert!(limit > px(0.), "{name}: fixture should overflow");
    w.dispatch_event(
        gpui::PlatformInput::Scroll(gpui::ScrollEvent {
            position: bounds.center(),
            delta: gpui::ScrollDelta::Lines(gpui::point(0., -3.)),
            ..Default::default()
        }),
        cx,
    );
    w.draw(cx).clear(cx);
    let after = scroll.offset().y;
    eprintln!(
        "{name}: {bounds:?}, limit {limit:?}, wheel {before:?} -> {after:?}, backdrop {:?}",
        theme.backdrop
    );
    assert!(
        after < before && after >= -limit,
        "{name}: wheel did not scroll within bounds"
    );
}

struct ToolkitInputFixture {
    events: Rc<RefCell<Vec<bool>>>,
    clicks: Rc<Cell<usize>>,
    button_center: Rc<Cell<gpui::Point<Pixels>>>,
}

impl Render for ToolkitInputFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let events = self.events.clone();
        let clicks = self.clicks.clone();
        let center = self.button_center.clone();
        let action = fluent_gpui::Button::new("settings-fixture-action", "Action")
            .on_click(move |_, _, _| clicks.set(clicks.get() + 1));
        div().size_full().child(
            fluent_gpui::SettingsExpander::new("settings-fixture", "Fixture")
                .content(
                    div().relative().child(action).child(
                        canvas(
                            move |bounds, _, _| center.set(bounds.center()),
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    ),
                )
                .item(fluent_gpui::SettingsCard::new(
                    "fixture-item",
                    "A child row",
                ))
                .on_expanded_changed(move |is_open, _, _| events.borrow_mut().push(is_open)),
        )
    }
}

fn click(position: gpui::Point<Pixels>, w: &mut Window, cx: &mut App) {
    w.dispatch_event(
        gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
            position,
            button: gpui::MouseButton::Left,
            click_count: 1,
            modifiers: Default::default(),
            first_mouse: false,
        }),
        cx,
    );
    w.dispatch_event(
        gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
            position,
            button: gpui::MouseButton::Left,
            click_count: 1,
            modifiers: Default::default(),
        }),
        cx,
    );
    w.draw(cx).clear(cx);
}

fn check_navigation(panel: &Entity<DisplayPanel>, w: &mut Window, cx: &mut App) {
    panel.update(cx, |panel, cx| {
        panel.navigate(Page::Home, cx);
        panel.benchmark_open_editor(cx);
    });
    w.draw(cx).clear(cx);
    #[cfg(feature = "visual-tests")]
    capture_fixture(w, cx, "Editor", "compact");
    click(gpui::point(px(22.), px(24.)), w, cx);
    assert!(panel.read(cx).editor.is_none());
    assert!(!panel.read(cx).navigation.is_open());

    click(gpui::point(px(22.), px(24.)), w, cx);
    assert!(panel.read(cx).navigation.is_open());
    // The click focused the TitleBar button. GPUI activates on key up.
    for (key, open) in [("space", false), ("enter", true)] {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        w.dispatch_event(
            gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
        w.draw(cx).clear(cx);
        assert_ne!(panel.read(cx).navigation.is_open(), open);
        w.dispatch_event(
            gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }),
            cx,
        );
        w.draw(cx).clear(cx);
        assert_eq!(panel.read(cx).navigation.is_open(), open, "{key}");
    }
    let footer = gpui::point(px(24.), w.viewport_size().height - px(24.));
    click(footer, w, cx);
    assert!(panel.read(cx).page == Page::Settings);
    assert!(!panel.read(cx).navigation.is_open());
    eprintln!("TitleBar click, Space, Enter and Settings overlay dismissal passed");
}

async fn check_settings_expander(cx: &mut gpui::AsyncApp) {
    let events = Rc::new(RefCell::new(Vec::new()));
    let clicks = Rc::new(Cell::new(0));
    let center = Rc::new(Cell::new(gpui::point(px(0.), px(0.))));
    let bounds = cx.update(|cx| Bounds::centered(None, size(px(540.), px(250.)), cx));
    let window = cx
        .open_window(
            WindowOptions {
                show: false,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                ..Default::default()
            },
            {
                let events = events.clone();
                let clicks = clicks.clone();
                let center = center.clone();
                move |_, cx| {
                    cx.new(|_| ToolkitInputFixture {
                        events,
                        clicks,
                        button_center: center,
                    })
                }
            },
        )
        .await
        .expect("create Toolkit fixture");
    cx.update(|cx| {
        AnyWindowHandle::from(window)
            .update(cx, |_, w, cx| {
                w.draw(cx).clear(cx);
                click(center.get(), w, cx);
                assert_eq!(clicks.get(), 1, "header action must be independent");
                assert!(
                    events.borrow().is_empty(),
                    "embedded control must not toggle the expander"
                );
                click(gpui::point(px(30.), px(35.)), w, cx);
                click(gpui::point(px(30.), px(35.)), w, cx);
                assert_eq!(
                    &*events.borrow(),
                    &[true, false],
                    "expander header toggles both directions"
                );
            })
            .expect("exercise Toolkit fixture");
    });
    eprintln!("SettingsExpander: nested button independent, header toggled open and closed");
}

// Exercises the actual app render root with fixture data; does not show a
// window, open the tray, load user profiles, register shortcuts, or touch displays.
pub(crate) fn smoke() {
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            fluent_gpui::bind_text_box_keys(cx);
            let layout: Layout = displays::preview_displays()
                .into_iter()
                .enumerate()
                .map(|(i, d)| {
                    (
                        d.id,
                        crate::profiles::DisplaySettings {
                            mode: Some(crate::profiles::DesktopMode {
                                width: 1920,
                                height: 1080,
                                x: 1920 * i as i32,
                                y: 0,
                            }),
                            ..Default::default()
                        },
                    )
                })
                .collect();
            let panel = cx.new(|_| DisplayPanel {
                theme_choice: ThemeChoice::Dark,
                active: Some(layout.clone()),
                startup_enabled: Some(false),
                profiles: Some(Profiles {
                    entries: (1..=8)
                        .map(|i| {
                            (
                                if i == 2 {
                                    "A long profile name for testing narrow windows".into()
                                } else {
                                    match i {
                                        1 => "Desk".into(),
                                        3 => "Laptop only".into(),
                                        _ => format!("Workspace {i}"),
                                    }
                                },
                                layout
                                    .iter()
                                    .skip(usize::from(i == 3))
                                    .take(if i == 1 { 2 } else { 1 })
                                    .map(|(k, v)| {
                                        let mut settings = *v;
                                        if i == 3 {
                                            settings.mode.as_mut().unwrap().x = 0;
                                        }
                                        (k.clone(), settings)
                                    })
                                    .collect(),
                            )
                        })
                        .collect(),
                    ..Default::default()
                }),
                startup_error: Some("Fixture message. ".repeat(24)),
                ..DisplayPanel::preview_panel()
            });
            let root = panel.clone();
            let bounds = Bounds::centered(None, size(px(528.), px(460.)), cx);
            cx.spawn(async move |cx| {
                let window = cx
                    .open_window(
                        WindowOptions {
                            show: false,
                            window_background: WINDOW_BACKDROP,
                            window_bounds: Some(WindowBounds::Windowed(bounds)),
                            titlebar: Some(fluent_gpui::TitleBar::window_options(
                                "DisplayRig test",
                            )),
                            ..Default::default()
                        },
                        move |_, _| root,
                    )
                    .await
                    .expect("create hidden fixture window");
                let window = AnyWindowHandle::from(window);
                // Windows applies the requested client size asynchronously.
                cx.update(|cx| window.update(cx, |_, w, _| w.resize(bounds.size)).unwrap());
                for (name, page) in [
                    ("Home", Page::Home),
                    ("Shortcuts", Page::Shortcuts),
                    ("Settings", Page::Settings),
                ] {
                    cx.update(|cx| {
                        if page == Page::Settings {
                            window
                                .update(cx, |_, w, cx| check_navigation(&panel, w, cx))
                                .expect("exercise navigation");
                        } else {
                            panel.update(cx, |panel, cx| panel.navigate(page, cx));
                        }
                        window.update(cx, |_, w, cx| w.draw(cx).clear(cx)).unwrap();
                    });
                    // Let NavigationFrame finish its entrance before hit testing.
                    cx.background_executor()
                        .timer(Duration::from_millis(400))
                        .await;
                    cx.update(|cx| {
                        let panel = panel.read(cx);
                        let scroll = match page {
                            Page::Home => &panel.home_scroll,
                            Page::Shortcuts => &panel.shortcuts_scroll,
                            Page::Settings => &panel.settings_scroll,
                        }
                        .scroll
                        .clone();
                        window
                            .update(cx, |_, w, cx| {
                                #[cfg(feature = "visual-tests")]
                                capture_fixture(w, cx, name, "compact");
                                #[cfg(feature = "visual-tests")]
                                if page == Page::Shortcuts {
                                    capture_portuguese(w, cx, name, "compact");
                                }
                                check_page(name, &scroll, w, cx);
                            })
                            .expect("scroll page");
                    });
                }
                // Exercise the same selection handler without writing user settings.
                cx.update(|cx| {
                    use crate::i18n::Language;
                    panel.update(cx, |p, cx| {
                        assert!(p.preview_mock);
                        p.settings_scroll
                            .scroll
                            .set_offset(gpui::point(px(0.), px(0.)));
                        p.change_language(Language::Portuguese, cx);
                        assert_eq!(tr!("settings"), "Configurações");
                        assert_eq!(tr!("display_count", count = 2), "2 telas");
                    });
                    window
                        .update(cx, |_, w, cx| {
                            w.draw(cx).clear(cx);
                            #[cfg(feature = "visual-tests")]
                            capture_fixture(w, cx, "Settings-pt-BR", "compact");
                        })
                        .unwrap();
                    panel.update(cx, |p, cx| {
                        p.change_language(Language::English, cx);
                        assert_eq!(tr!("settings"), "Settings");
                        p.theme_choice = ThemeChoice::System;
                        p.change_language(Language::System, cx);
                        assert_eq!(p.theme_choice.label(), p.app_settings.language.label());
                        assert_eq!(p.app_settings.language, Language::System);
                    });
                    #[cfg(feature = "visual-tests")]
                    window
                        .update(cx, |_, w, cx| {
                            panel
                                .read(cx)
                                .settings_scroll
                                .scroll
                                .set_offset(gpui::point(px(0.), px(-180.)));
                            capture_fixture(w, cx, "Settings-system", "compact");
                        })
                        .unwrap();
                    panel.update(cx, |p, cx| p.change_language(Language::English, cx));
                });
                #[cfg(feature = "visual-tests")]
                {
                    cx.update(|cx| {
                        window
                            .update(cx, |_, w, _| w.resize(size(px(748.), px(670.))))
                            .unwrap();
                        panel.update(cx, |p, cx| {
                            p.startup_error = None;
                            p.theme_choice = ThemeChoice::Light;
                            for display in &mut p.displays {
                                display.settings = p.active.as_ref().unwrap()[&display.id];
                            }
                            cx.notify();
                        });
                    });
                    // A hidden Windows client applies its new size asynchronously.
                    // Start pane motion at that size before sampling the first page.
                    cx.background_executor()
                        .timer(Duration::from_millis(150))
                        .await;
                    cx.update(|cx| window.update(cx, |_, w, cx| w.draw(cx).clear(cx)).unwrap());
                    for (name, page) in [
                        ("Home", Page::Home),
                        ("Settings", Page::Settings),
                        ("Shortcuts", Page::Shortcuts),
                    ] {
                        cx.update(|cx| {
                            panel.update(cx, |p, cx| {
                                p.navigate(page, cx);
                                for scroll in
                                    [&p.home_scroll, &p.settings_scroll, &p.shortcuts_scroll]
                                {
                                    scroll.scroll.set_offset(gpui::point(px(0.), px(0.)));
                                }
                            });
                            window.update(cx, |_, w, cx| w.draw(cx).clear(cx)).unwrap();
                        });
                        cx.background_executor()
                            .timer(Duration::from_millis(450))
                            .await;
                        cx.update(|cx| {
                            window
                                .update(cx, |_, w, cx| {
                                    capture_fixture(w, cx, name, "regular");
                                    if page == Page::Settings {
                                        panel.update(cx, |p, cx| {
                                            p.packaged = true;
                                            cx.notify();
                                        });
                                        capture_fixture(w, cx, "Settings-Store-light", "regular");
                                        panel.update(cx, |p, cx| {
                                            p.theme_choice = ThemeChoice::Dark;
                                            cx.notify();
                                        });
                                        w.draw(cx).clear(cx);
                                    }
                                })
                                .unwrap()
                        });
                        if page == Page::Settings {
                            cx.background_executor()
                                .timer(Duration::from_millis(120))
                                .await;
                            cx.update(|cx| {
                                window
                                    .update(cx, |_, w, cx| {
                                        capture_fixture(w, cx, "Settings-Store-dark", "regular");
                                        panel.update(cx, |p, cx| {
                                            p.packaged = false;
                                            p.preview_update_state =
                                                Some(crate::updates::State::Current);
                                            cx.notify();
                                        });
                                        capture_fixture(w, cx, "Settings-GitHub-dark", "regular");
                                        panel.update(cx, |p, cx| {
                                            p.preview_update_state = None;
                                            cx.notify();
                                        });
                                        capture_fixture(w, cx, "Settings-Dev-dark", "regular");
                                        panel.update(cx, |p, cx| {
                                            p.theme_choice = ThemeChoice::Light;
                                            cx.notify();
                                        });
                                        w.draw(cx).clear(cx);
                                    })
                                    .unwrap();
                            });
                            cx.background_executor()
                                .timer(Duration::from_millis(120))
                                .await;
                            cx.update(|cx| {
                                window
                                    .update(cx, |_, w, cx| {
                                        let scroll = panel.read(cx).settings_scroll.scroll.clone();
                                        scroll.set_offset(gpui::point(
                                            px(0.),
                                            -scroll.max_offset().y,
                                        ));
                                        capture_fixture(w, cx, "Diagnostics", "regular");
                                    })
                                    .unwrap();
                            });
                        }
                    }
                }
                cx.update(|cx| {
                    panel.update(cx, |panel, cx| {
                        let field = cx.new(|cx| fluent_gpui::TextBox::new("Desk", cx));
                        panel.profile_name = Some((field, false));
                        cx.notify();
                    });
                    window
                        .update(cx, |_, w, cx| w.draw(cx).clear(cx))
                        .expect("draw name dialog");
                });
                tray_brightness::draw_hidden_fixture(cx).await;
                check_settings_expander(cx).await;
                #[cfg(feature = "visual-tests")]
                welcome::capture_fixtures(cx).await;
                #[cfg(feature = "visual-tests")]
                capture_popovers(cx).await;
                // Keep both hidden windows alive until GPUI shuts down.
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}

#[cfg(feature = "visual-tests")]
pub(super) fn capture_portuguese(w: &mut Window, cx: &mut App, name: &str, size: &str) {
    let previous = rust_i18n::locale().to_string();
    crate::i18n::Language::Portuguese.apply();
    cx.refresh_windows();
    capture_fixture(w, cx, &format!("{name}-pt-BR"), size);
    rust_i18n::set_locale(&previous);
    cx.refresh_windows();
}

#[cfg(feature = "visual-tests")]
pub(super) fn capture_fixture(w: &mut Window, cx: &mut App, name: &str, size: &str) {
    w.draw(cx).clear(cx);
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("{name}-{size}.png"));
    // A width change is measured in prepaint. Draw again for adaptive card layout.
    w.draw(cx).clear(cx);
    w.draw(cx).clear(cx);
    w.render_to_image()
        .expect("capture hidden GPUI fixture")
        .save(output)
        .expect("save fixture");
}

#[cfg(feature = "visual-tests")]
async fn capture_popovers(cx: &mut gpui::AsyncApp) {
    let active: Layout = displays::preview_displays()
        .into_iter()
        .enumerate()
        .map(|(i, d)| {
            (
                d.id,
                crate::profiles::DisplaySettings {
                    mode: Some(crate::profiles::DesktopMode {
                        width: 1920,
                        height: 1080,
                        x: 1920 * i as i32,
                        y: 0,
                    }),
                    ..d.settings
                },
            )
        })
        .collect();
    let tv: Layout = active
        .iter()
        .take(1)
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    for (suffix, choice) in [("dark", ThemeChoice::Dark), ("light", ThemeChoice::Light)] {
        let panel = cx.update(|cx| {
            cx.new(|_| {
                let mut panel = DisplayPanel::preview_panel();
                panel.theme_choice = choice;
                panel.power_controls_fresh = true;
                panel.snapshot_loaded = true;
                panel.displays[0].settings.hdr_enabled = Some(true);
                panel.displays[0].sdr_brightness = Some(45);
                panel.displays[1].settings.hdr_enabled = Some(false);
                panel.active = Some(active.clone());
                panel.profiles = Some(Profiles {
                    entries: BTreeMap::from([
                        ("Desk".into(), active.clone()),
                        ("TV".into(), tv.clone()),
                    ]),
                    ..Default::default()
                });
                panel
            })
        });

        let popovers = [
            (
                "Popover-TrayBrightness",
                size(px(360.), px(286.)),
                AnyWindowHandle::from(
                    tray_brightness::open_hidden_fixture(panel.clone(), cx).await,
                ),
            ),
            (
                "Popover-BrightnessHud",
                size(px(276.), px(104.)),
                AnyWindowHandle::from(brightness_hud::open_hidden_fixture(panel.clone(), cx).await),
            ),
            ("Popover-ProfilePicker", size(px(360.), px(174.)), {
                let (send, _) = async_channel::unbounded();
                AnyWindowHandle::from(
                    profile_picker::open_with_visibility(
                        [
                            ("Desk".to_string(), active.clone()),
                            ("TV".to_string(), tv.clone()),
                        ],
                        Some(&displays::ProfileState {
                            connected: active.keys().cloned().collect(),
                            active: active.clone(),
                        }),
                        crate::shortcuts::ShortcutSettings::default()
                            .chord(&ShortcutAction::ProfilePicker),
                        choice,
                        send,
                        false,
                        cx,
                    )
                    .await
                    .expect("open hidden profile picker"),
                )
            }),
            ("Popover-ProfileConfirmation", size(px(400.), px(240.)), {
                let confirm_handle = profile_confirmation::open_with_visibility(
                    "TV".into(),
                    panel.clone(),
                    false,
                    cx,
                )
                .await
                .expect("open hidden profile confirmation");
                let confirm = AnyWindowHandle::from(confirm_handle);
                let confirm_id = confirm.window_id();
                let preview = displays::fixture_preview(&tv)
                    .expect("fixture preview")
                    .expect("some preview");
                cx.update(|cx| {
                    panel.update(cx, |p, cx| {
                        p.pending = Some(PendingPreview::for_fixture(preview, confirm_id, cx));
                        cx.notify();
                    });
                });
                confirm
            }),
        ];
        for (name, window_size, handle) in popovers {
            cx.update(|cx| {
                let _ = handle.update(cx, |_, w, _| w.resize(window_size));
            });
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            cx.update(|cx| {
                handle
                    .update(cx, |_, w, cx| {
                        capture_fixture(w, cx, name, suffix);
                        w.remove_window();
                    })
                    .unwrap_or_else(|error| panic!("capture {name}-{suffix}: {error}"));
            });
        }
    }
}
