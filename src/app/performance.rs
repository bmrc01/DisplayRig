use super::*;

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
                    let panel = cx.update(|cx| cx.new(|_| Panel::preview_panel()));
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
                        assert_eq!(p.brightness_level("preview-1"), Some(85));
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
                        p.brightness("preview-1", 13, cx);
                        p.brightness("preview-1", 44, cx);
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
                        p.brightness("preview-1", 1, cx);
                        assert_eq!(p.brightness_level("preview-1"), Some(44));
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
                // An actual display notification must still queue a full scan.
                let panel = cx.update(|cx| cx.new(|_| Panel::preview_panel()));
                panel.update(cx, |p, cx| {
                    p.prepare_tray_scan(cx);
                    p.request_refresh(cx);
                    p.prepare_tray_scan(cx);
                    assert!(p.refresh_pending && !p.refresh_pending_power_only);
                    p.tray_popover_hidden();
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
    let mut panel = Panel::preview_panel();
    panel.switching = true;
    assert!(matches!(direct.run(&active)?, (None, false)));
    panel.finish_profile_noop(direct.popup());
    assert!(!panel.switching && !panel.error && panel.status.is_empty());
    assert!(panel.popover_message().is_none());

    let missing = Layout::from([("disconnected".into(), Default::default())]);
    let Err(error) = direct.run(&missing) else {
        panic!("a disconnected display must fail");
    };
    panel.report_error(error);
    assert!(panel.error);
    assert!(panel.popover_message().unwrap().contains("disconnected"));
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

async fn wait(panel: &Entity<Panel>, cx: &mut gpui::AsyncApp, ready: impl Fn(&Panel) -> bool) {
    let start = Instant::now();
    while !panel.update(cx, |p, _| ready(p)) {
        assert!(start.elapsed() < Duration::from_secs(4), "queue stalled");
        cx.background_executor()
            .timer(Duration::from_millis(1))
            .await;
    }
}
