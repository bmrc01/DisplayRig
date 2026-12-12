use super::*;
use gpui::{
    AnyWindowHandle, Bounds, Pixels, QuitMode, WindowBounds, WindowOptions, canvas, div, px, size,
};
use gpui::{App, prelude::*};
use std::cell::RefCell;
use std::time::Duration;

fn check_page(name: &str, scroll: &gpui::ScrollHandle, w: &mut Window, cx: &mut App) {
    w.draw(cx).clear(cx);
    let theme = Theme::for_window(w, ThemeChoice::System);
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

fn check_settings_expander(cx: &mut App) {
    let events = Rc::new(RefCell::new(Vec::new()));
    let clicks = Rc::new(Cell::new(0));
    let center = Rc::new(Cell::new(gpui::point(px(0.), px(0.))));
    let bounds = Bounds::centered(None, size(px(540.), px(250.)), cx);
    let window = cx
        .open_window(
            WindowOptions {
                show: false,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                ..Default::default()
            },
            |_, cx| {
                cx.new(|_| ToolkitInputFixture {
                    events: events.clone(),
                    clicks: clicks.clone(),
                    button_center: center.clone(),
                })
            },
        )
        .expect("create Toolkit fixture");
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
    eprintln!("SettingsExpander: nested button independent, header toggled open and closed");
}

// Exercises the actual app render root with fixture data; does not show a
// window, open the tray, load user profiles, register shortcuts, or touch displays.
pub(crate) fn smoke() {
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            fluent_gpui::bind_text_box_keys(cx);
            let panel = cx.new(|_| DisplayPanel {
                startup_enabled: Some(false),
                profiles: Some(Profiles {
                    entries: (1..=8)
                        .map(|i| (format!("Desk {i}"), Layout::new()))
                        .collect(),
                    ..Default::default()
                }),
                startup_error: Some("Fixture message. ".repeat(24)),
                ..DisplayPanel::preview_panel()
            });
            let root = panel.clone();
            let bounds = Bounds::centered(None, size(px(528.), px(460.)), cx);
            let window = cx
                .open_window(
                    WindowOptions {
                        show: false,
                        window_background: WINDOW_BACKDROP,
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: Some(fluent_gpui::TitleBar::window_options("DisplayRig test")),
                        ..Default::default()
                    },
                    |_, _| root,
                )
                .expect("create hidden fixture window");
            let window = AnyWindowHandle::from(window);
            // Windows applies the requested client size asynchronously.
            window.update(cx, |_, w, _| w.resize(bounds.size)).unwrap();
            cx.spawn(async move |cx| {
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
                                check_page(name, &scroll, w, cx);
                            })
                            .expect("scroll page");
                    });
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
                    tray_brightness::draw_hidden_fixture(cx);
                    check_settings_expander(cx);
                });
                // Keep both hidden windows alive until GPUI shuts down.
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
