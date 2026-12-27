use super::*;
use crate::app::Command;
use crate::displays::Snapshot;
use gpui::{AnyWindowHandle, GraphicalEnvironment, QuitMode, WindowingRequest};
use gpui::{App, prelude::*};
use std::time::Duration;

fn snapshot(complete: bool) -> Snapshot {
    let mut displays = displays::preview_displays();
    displays[0].brightness_control = Some(Arc::new(displays::BrightnessControl::fixture()));
    Snapshot {
        displays,
        active: None,
        power_complete: complete,
    }
}

pub(super) fn scan(
    needed: impl Fn() -> bool,
    publish: impl Fn(Snapshot),
    power_only: bool,
) -> Result<Snapshot> {
    if !power_only {
        std::thread::sleep(Duration::from_millis(125));
    }
    publish(snapshot(false));
    for _ in 0..4 {
        if !needed() {
            return Ok(snapshot(false));
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    Ok(snapshot(true))
}

pub(super) mod switch_io {
    use super::*;

    pub(crate) use displays::fixture_preview as preview;

    // Type-check both backends without invoking the Windows implementation.
    const _: fn(&Layout) -> Result<Option<displays::Preview>> = displays::preview;

    pub(crate) fn scan() -> Result<Snapshot> {
        std::thread::sleep(Duration::from_millis(125));
        Ok(snapshot(false))
    }
}

#[test]
#[ignore = "headless queue timings with simulated I/O"]
fn queues() {
    gpui_platform::application()
        .with_windowing(WindowingRequest::Headless)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            cx.spawn(async move |cx| {
                for _ in 0..7 {
                    let panel = cx.update(|cx| cx.new(|_| DisplayPanel::preview_panel()));
                    let start = Instant::now();
                    panel.update(cx, |p, cx| {
                        p.prepare_tray_scan(cx);
                        p.prepare_tray_scan(cx);
                        assert!(!p.refresh_pending);
                    });
                    wait(&panel, cx, |p| {
                        !p.refresh_in_flight && !p.refresh_pending && !p.busy
                    })
                    .await;
                    let cold = start.elapsed();
                    let start = Instant::now();
                    panel.update(cx, |p, cx| {
                        p.queued_brightness = vec![5, 5, 5];
                        p.start_pending_work(cx);
                        assert_eq!(
                            p.brightness_level(&BrightnessTarget::Hardware("preview-1".into())),
                            Some(85)
                        );
                    });
                    let input = start.elapsed();
                    wait(&panel, cx, |p| !p.brightness_in_flight()).await;
                    let burst = start.elapsed();
                    let writes = panel.update(cx, |p, _| {
                        p.displays[0].brightness_control.as_ref().unwrap().writes()
                    });
                    assert_eq!(writes, [85]);
                    let start = Instant::now();
                    panel.update(cx, |p, cx| {
                        p.brightness(&BrightnessTarget::Hardware("preview-1".into()), 13, cx);
                        p.brightness(&BrightnessTarget::Hardware("preview-1".into()), 44, cx);
                    });
                    wait(&panel, cx, |p| !p.brightness_in_flight()).await;
                    let retry = start.elapsed();
                    wait(&panel, cx, |p| p.brightness_updates.is_empty()).await;
                    let readback = start.elapsed() - retry;
                    let layout = Layout::from([("preview-1".into(), Default::default())]);
                    let start = Instant::now();
                    for _ in 0..1000 {
                        std::hint::black_box(displays::fixture_preview(&layout).unwrap().unwrap());
                    }
                    let prep = start.elapsed();
                    let start = Instant::now();
                    panel.update(cx, |p, cx| {
                        assert_eq!(p.displays[0].brightness, Some(44));
                        assert!(
                            p.displays[0]
                                .brightness_control
                                .as_ref()
                                .unwrap()
                                .writes()
                                .ends_with(&[13, 44])
                        );
                        p.request_power_refresh(cx);
                        p.apply_profile(layout, ApplyMode::Immediate { show_errors: false }, cx);
                    });
                    wait(&panel, cx, |p| p.status == "Profile applied." && !p.error).await;
                    let switch_notified = start.elapsed();
                    eprintln!("profile_ack_us {}", switch_notified.as_micros());
                    panel.update(cx, |p, cx| {
                        // Success must be visible while the fixture's 125 ms
                        // topology/brightness read is still in flight.
                        assert!(p.switching && p.busy);
                        p.brightness(&BrightnessTarget::Hardware("preview-1".into()), 1, cx);
                        assert_eq!(
                            p.brightness_level(&BrightnessTarget::Hardware("preview-1".into())),
                            Some(44)
                        );
                    });
                    wait(&panel, cx, |p| {
                        !p.switching && p.queued_profile.is_none() && !p.error
                    })
                    .await;
                    let switched = start.elapsed();
                    wait(&panel, cx, |p| !p.refresh_in_flight && !p.refresh_pending).await;
                    panel.update(cx, |p, _| {
                        assert!(p.power_controls_fresh);
                        assert_eq!(p.status, "Profile applied.");
                    });
                    eprintln!(
                        "queue_us {} {} {} {} {} {} {} {} {}",
                        cold.as_micros(),
                        input.as_micros(),
                        burst.as_micros(),
                        writes.len(),
                        retry.as_micros(),
                        readback.as_micros(),
                        prep.as_micros(),
                        switched.as_micros(),
                        start.elapsed().as_micros()
                    );
                }
                // Exercise the same timer and queue as a failed DDC command, using
                // only fixture handles. The first read must replace the stale handle.
                let recovery = cx.update(|cx| {
                    cx.new(|_| DisplayPanel {
                        displays: snapshot(true).displays,
                        ..Default::default()
                    })
                });
                recovery.update(cx, |p, cx| {
                    p.brightness(&BrightnessTarget::Hardware("preview-1".into()), 13, cx)
                });
                wait(&recovery, cx, |p| p.brightness_retry.is_some()).await;
                recovery.update(cx, |p, _| {
                    assert!(p.displays[0].brightness_control.is_none());
                    assert!(p.displays[0].brightness_error.is_some());
                    p.displays[1].brightness = Some(91);
                });
                wait(&recovery, cx, |p| {
                    p.brightness_retry.is_none() && !p.refresh_in_flight
                })
                .await;
                recovery.update(cx, |p, _| {
                    assert_eq!(p.brightness_attempt, 1);
                    assert!(p.displays[0].brightness_control.is_some());
                    assert!(p.displays[0].brightness_error.is_none());
                    assert_eq!(p.displays[1].brightness, Some(91));
                });
                // An actual display notification must still queue a full scan.
                let panel = cx.update(|cx| cx.new(|_| DisplayPanel::preview_panel()));
                panel.update(cx, |p, cx| {
                    p.prepare_tray_scan(cx);
                    p.request_refresh(cx);
                    p.prepare_tray_scan(cx);
                    assert!(p.refresh_pending && !p.refresh_pending_power_only);
                    p.tray_brightness_hidden();
                });
                wait(&panel, cx, |p| !p.refresh_in_flight && !p.refresh_pending).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}

#[test]
fn profile_noop_and_error_outcomes_use_mocked_switch_worker() -> Result<()> {
    // Run the worker synchronously. No application loop, display scan or pending task.
    let active: Layout = displays::preview_displays()
        .into_iter()
        .map(|display| (display.id, display.settings))
        .collect();
    let direct = ApplyMode::Immediate { show_errors: true };
    let mut panel = DisplayPanel::preview_panel();
    panel.switching = true;
    assert!(matches!(direct.run(&active)?, (None, false)));
    panel.finish_profile_noop(direct.confirmation_window_id());
    assert!(!panel.switching && !panel.error && panel.status.is_empty());
    assert!(panel.tray_brightness_message().is_none());

    let missing = Layout::from([("disconnected".into(), Default::default())]);
    let Err(error) = direct.run(&missing) else {
        panic!("a disconnected display must fail");
    };
    panel.report_error(error);
    assert!(panel.error);
    assert!(
        panel
            .tray_brightness_message()
            .unwrap()
            .contains("disconnected")
    );
    Ok(())
}

#[test]
fn different_profile_returns_a_reversible_fixture_preview() -> Result<()> {
    let layout = Layout::from([("preview-1".into(), Default::default())]);
    let (Some(preview), false) = ApplyMode::Confirm(None).run(&layout)? else {
        panic!("a different profile needs confirmation");
    };
    assert_eq!(preview.layout, layout);
    preview.restore()
}

async fn wait(
    panel: &Entity<DisplayPanel>,
    cx: &mut gpui::AsyncApp,
    ready: impl Fn(&DisplayPanel) -> bool,
) {
    let start = Instant::now();
    while !panel.update(cx, |p, _| ready(p)) {
        assert!(start.elapsed() < Duration::from_secs(4), "queue stalled");
        cx.background_executor()
            .timer(Duration::from_millis(1))
            .await;
    }
}

fn assert_hidden<R: 'static + gpui::Render>(window: WindowHandle<R>, cx: &mut App) {
    window
        .update(cx, |_, window, _| {
            let hwnd = native_window(window).expect("native fixture window");
            // SAFETY: GPUI owns this live HWND on the current UI thread.
            assert!(
                !unsafe { IsWindowVisible(hwnd) }.as_bool(),
                "fixture must stay hidden"
            );
        })
        .expect("fixture window exists");
}

fn draw_sample<R: 'static + gpui::Render>(window: WindowHandle<R>, cx: &mut App) {
    cx.update_window(AnyWindowHandle::from(window), |_, window, cx| {
        window.draw(cx).clear(cx);
    })
    .expect("draw fixture window");
}

fn remove_sample<R: 'static + gpui::Render>(window: WindowHandle<R>, cx: &mut App) {
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
}

fn report(case: &str, start: Instant) {
    eprintln!("ui_sample_us {case} {}", start.elapsed().as_micros());
}

#[test]
#[ignore = "Windows UI fixture; no real profiles, device writes, tray registration or visible windows"]
fn windows_and_pages() {
    let began = Instant::now();
    gpui_platform::application()
        .with_windowing(WindowingRequest::Headless)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            report("headless_start", began);
            fluent_gpui::bind_text_box_keys(cx);
            cx.spawn(async move |cx| {
                let start = Instant::now();
                cx.update(|cx| {
                    cx.request_windowing(WindowingRequest::Windowed(GraphicalEnvironment::detect()))
                })
                .await
                .expect("initialize fixture renderer");
                report("renderer_start", start);
                for _ in 0..21 {
                    let active: Layout = displays::preview_displays()
                        .into_iter()
                        .map(|d| (d.id, d.settings))
                        .collect();
                    let desk = active.clone();
                    let tv: Layout = active
                        .iter()
                        .take(1)
                        .map(|(k, v)| (k.clone(), *v))
                        .collect();
                    let panel = cx.update(|cx| {
                        cx.new(|_| {
                            let mut panel = DisplayPanel::preview_panel();
                            panel.displays[0].settings.hdr_enabled = Some(true);
                            panel.displays[0].sdr_brightness = Some(40);
                            panel.displays[1].brightness = None;
                            panel.displays[1].settings.hdr_enabled = Some(true);
                            panel.displays[1].sdr_brightness = Some(65);
                            panel.startup_enabled = Some(false);
                            panel.active = Some(active.clone());
                            panel.profiles = Some(Profiles {
                                entries: BTreeMap::from([
                                    ("Desk".into(), desk.clone()),
                                    ("TV".into(), tv.clone()),
                                ]),
                                ..Default::default()
                            });
                            panel
                        })
                    });
                    let start = Instant::now();
                    let main = create_panel_window(panel.clone(), false, cx).await.unwrap();
                    // GPUI draws the first frame during open_window.
                    report("main_window", start);
                    cx.update(|cx| {
                        assert_hidden(main, cx);

                        for (name, page) in [
                            ("shortcuts_page", Page::Shortcuts),
                            ("settings_page", Page::Settings),
                            ("home_page", Page::Home),
                        ] {
                            let start = Instant::now();
                            panel.update(cx, |p, cx| p.navigate(page, cx));
                            draw_sample(main, cx);
                            report(name, start);
                        }
                        let start = Instant::now();
                        panel.update(cx, |p, cx| {
                            p.navigation.toggle();
                            cx.notify();
                        });
                        draw_sample(main, cx);
                        report("sidebar_toggle", start);

                        let start = Instant::now();
                        panel.update(cx, |p, cx| p.benchmark_open_editor(cx));
                        draw_sample(main, cx);
                        report("profile_editor_ui", start);
                        let start = Instant::now();
                        panel.update(cx, |p, cx| p.benchmark_open_profile_name(cx));
                        draw_sample(main, cx);
                        report("profile_name_dialog", start);
                        remove_sample(main, cx);
                    });

                    let (send, _) = async_channel::unbounded();
                    let start = Instant::now();
                    let picker = profile_picker::open_with_visibility(
                        [("Desk".to_string(), desk), ("TV".to_string(), tv)],
                        Some(&displays::ProfileState {
                            connected: active.keys().cloned().collect(),
                            active: active.clone(),
                        }),
                        Some(crate::shortcuts::Chord::space()),
                        ThemeChoice::System,
                        send,
                        false,
                        cx,
                    )
                    .await
                    .unwrap();
                    report("profile_picker", start);
                    cx.update(|cx| {
                        assert_hidden(picker, cx);
                        remove_sample(picker, cx);
                    });

                    let start = Instant::now();
                    let confirm = profile_confirmation::open_with_visibility(
                        "TV".to_string(),
                        panel,
                        false,
                        cx,
                    )
                    .await
                    .unwrap();
                    report("profile_confirmation", start);
                    cx.update(|cx| {
                        assert_hidden(confirm, cx);
                        remove_sample(confirm, cx);
                    });
                    // Give GPUI a dispatcher turn to collect destroyed native windows.
                    cx.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                }
                // Let the native close notifications drain before tearing
                // down the Windows renderer and its test dispatcher.
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}

#[test]
#[ignore = "interactive Windows: shows and hides a fixture tray popover; no hardware writes"]
fn native_tray_brightness() {
    gpui_platform::application()
        .with_windowing(WindowingRequest::Headless)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            let controls = cx.new(|_| DisplayPanel {
                power_controls_fresh: true,
                snapshot_loaded: true,
                ..DisplayPanel::preview_panel()
            });
            let (send, _receive) = async_channel::unbounded();
            let tray = tray_icon::TrayIconBuilder::new()
                .with_tooltip("DisplayRig benchmark (simulated displays)")
                .build()
                .expect("register benchmark tray icon");
            cx.spawn(async move |cx| {
                let _receive = _receive;
                let ui = Rc::new(std::cell::RefCell::new(WindowManager {
                    panel: Some(controls),
                    ..WindowManager::default()
                }));

                // Let Explorer place the benchmark icon before asking for its real rectangle.
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
                let anchor = tray
                    .rect()
                    .expect("Windows Explorer returned the tray icon bounds");
                for turn in 0..11 {
                    let cooled = turn > 0 && turn % 2 == 0;
                    if cooled {
                        // Same GPUI lifecycle as the real tray expiration, with
                        // the idle wait outside the measured opening interval.
                        cx.update(|cx| ui.borrow_mut().destroy_tray_brightness(cx));
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        cx.update(|cx| {
                            assert!(cx.windows().is_empty());
                            cx.request_windowing(WindowingRequest::Headless)
                        })
                        .await
                        .expect("release renderer between cold reopen samples");
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                    }
                    let start = Instant::now();
                    if turn == 0 || cooled {
                        cx.update(|cx| {
                            ui.borrow_mut().prepare_tray_brightness(cx);
                            cx.request_windowing(WindowingRequest::Windowed(
                                GraphicalEnvironment::detect(),
                            ))
                        })
                        .await
                        .expect("prepare popover renderer");
                    }
                    let next_frame = Rc::new(Cell::new(false));
                    WindowManager::handle(&ui, Command::ToggleTrayBrightness(anchor), &send, cx)
                        .await
                        .unwrap();
                    cx.update(|cx| {
                        let handle = AnyWindowHandle::from(
                            ui.borrow().tray_brightness.expect("open native popover"),
                        );
                        let next_frame = next_frame.clone();
                        cx.update_window(handle, |_, window, _| {
                            // SAFETY: GPUI owns this live HWND on the current UI thread.
                            assert!(
                                unsafe { IsWindowVisible(native_window(window).unwrap()) }
                                    .as_bool()
                            );
                            window.refresh();
                            window.on_next_frame(move |_, _| next_frame.set(true));
                        })
                        .unwrap();
                    });
                    report(
                        if turn == 0 {
                            "tray_first_visible"
                        } else if cooled {
                            "tray_cooled_reopen_visible"
                        } else {
                            "tray_reopen_visible"
                        },
                        start,
                    );
                    while !next_frame.get() {
                        assert!(
                            start.elapsed() < Duration::from_secs(3),
                            "popover never requested a frame"
                        );
                        cx.background_executor()
                            .timer(Duration::from_millis(1))
                            .await;
                    }
                    // SAFETY: DwmFlush only waits for queued desktop composition.
                    unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.unwrap();
                    report(
                        if turn == 0 {
                            "tray_first_composition"
                        } else if cooled {
                            "tray_cooled_reopen_composition"
                        } else {
                            "tray_reopen_composition"
                        },
                        start,
                    );
                    cx.background_executor()
                        .timer(Duration::from_millis(180))
                        .await;
                    cx.update(|cx| ui.borrow_mut().close_tray_brightness(cx));
                    cx.background_executor()
                        .timer(Duration::from_millis(80))
                        .await;
                }
                cx.update(|cx| ui.borrow_mut().destroy_tray_brightness(cx));
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
