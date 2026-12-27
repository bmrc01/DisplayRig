use super::*;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}

#[test]
fn bottom_tray_centers_on_icon_until_the_work_area_edge() {
    let monitor = rect(-1920., 0., 1920., 1080.);
    let work = rect(-1920., 0., 1920., 1040.);
    let icon = rect(-650., 1048., 24., 24.);
    let popup = anchored_bounds(icon, monitor, work, height(2));
    assert_eq!(popup.center().x, icon.center().x);
    assert_eq!(popup.bottom(), px(1036.));

    let corner = rect(-30., 1048., 24., 24.);
    assert_eq!(
        anchored_bounds(corner, monitor, work, height(2)).right(),
        px(-8.)
    );
}

#[test]
fn left_tray_and_auto_hidden_top_tray_use_the_respective_edge() {
    let monitor = rect(0., 0., 1920., 1080.);
    let icon = rect(10., 480., 24., 24.);
    let popup = anchored_bounds(icon, monitor, rect(48., 0., 1872., 1080.), height(2));
    assert_eq!(popup.left(), px(52.));
    assert_eq!(popup.center().y, icon.center().y);

    let top_icon = rect(900., 2., 24., 24.);
    let popup = anchored_bounds(top_icon, monitor, monitor, height(2));
    assert_eq!(popup.top(), px(30.));
    assert_eq!(popup.center().x, top_icon.center().x);
}

#[test]
fn entrance_moves_inward_from_each_edge_without_overshoot() {
    for (edge, offset) in [
        (TrayEdge::Left, (-25, 0)),
        (TrayEdge::Right, (25, 0)),
        (TrayEdge::Top, (0, -25)),
        (TrayEdge::Bottom, (0, 25)),
    ] {
        assert_eq!(edge.entrance_offset(25), offset);
        assert_eq!(entrance_at(offset, 0.), offset);
        assert_eq!(
            entrance_at(offset, 0.5),
            (3 * offset.0.signum(), 3 * offset.1.signum())
        );
        assert_eq!(entrance_at(offset, 1.), (0, 0));
    }
}

#[test]
#[ignore = "requires an interactive Windows desktop; creates hidden mock popovers only"]
fn cold_fixture_grows_without_scrolling() {
    check_flyout_growth(false);
}

#[test]
#[ignore = "requires an interactive Windows desktop; creates a hidden mock popover"]
fn hdr_fixture_grows_without_scrolling() {
    check_flyout_growth(true);
}

fn check_flyout_growth(hdr: bool) {
    let measurements = Rc::new(std::cell::RefCell::new(Vec::new()));
    let results = measurements.clone();
    gpui_platform::application()
        .with_quit_mode(gpui::QuitMode::Explicit)
        .run(move |cx| {
            let anchor = Rect::default();
            let (id, one_row, scale, _) = placement(anchor, height(1), cx).unwrap();
            let (_, expanded, _, _) = placement(
                anchor,
                height(2) + px(if hdr { SDR_HEIGHT } else { 0. }),
                cx,
            )
            .unwrap();
            let controls = cx.new(|_| {
                let mut panel = DisplayPanel::preview_panel();
                panel.set_preview_monitor_count(1);
                panel
            });
            let (send, _) = async_channel::unbounded();
            let key = placement_key(anchor, Some(id), scale, one_row);
            cx.spawn(async move |cx| {
                let popover = open_at(
                    one_row,
                    Some(id),
                    controls.clone(),
                    send,
                    true,
                    Rc::new(Cell::new(true)),
                    false,
                    true,
                    cx,
                )
                .await
                .unwrap();
                cx.update(|cx| {
                    popover
                        .update(cx, |popover, window, _| {
                            hide_native(window).unwrap();
                            popover.live_placement = Some((anchor, one_row, key, height(1)));
                        })
                        .unwrap();
                    controls.update(cx, |panel, cx| {
                        panel.set_preview_monitor_count(2);
                        if hdr {
                            panel.displays[0].settings.hdr_enabled = Some(true);
                            panel.displays[0].sdr_brightness = Some(40);
                        }
                        cx.notify();
                    });
                });
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                cx.update(|cx| {
                    cx.update_window(gpui::AnyWindowHandle::from(popover), |_, window, cx| {
                        window.draw(cx).clear(cx);
                    })
                    .unwrap();
                    popover
                        .update(cx, |popover, window, _| {
                            let live_height =
                                popover.live_placement.as_ref().unwrap().1.size.height;
                            let viewport = window.viewport_size().height;
                            let offset = popover.scrollbar.max_vertical_offset();
                            results.borrow_mut().push((
                                expanded.size.height,
                                live_height,
                                viewport,
                                offset,
                            ));
                        })
                        .unwrap();
                    cx.quit();
                });
            })
            .detach();
        });
    let measurements = measurements.borrow();
    assert_eq!(measurements.len(), 1);
    let (expected, positioned, viewport, overflow) = measurements[0];
    eprintln!(
        "cold-to-two: expected={expected:?}, positioned={positioned:?}, viewport={viewport:?}, overflow={overflow:?}"
    );
    assert_eq!(expected, positioned);
    assert!((viewport - expected).abs() <= px(1.));
    assert_eq!(overflow, px(0.));
}

#[test]
#[ignore = "requires an interactive Windows desktop; creates one hidden fixture window"]
fn hidden_popover_warm_reuse_cancels_retirement_and_idle_releases_window() {
    let completed = Rc::new(Cell::new(false));
    let result = completed.clone();
    gpui_platform::application()
        .with_quit_mode(gpui::QuitMode::Explicit)
        .run(move |cx| {
            let controls = cx.new(|_| DisplayPanel::preview_panel());
            let (send, _) = async_channel::unbounded();
            let bounds = Bounds::centered(None, size(px(WIDTH), height(2)), cx);
            let key = placement_key(Rect::default(), None, 1.0, bounds);
            let visible = Rc::new(Cell::new(false));
            cx.spawn(async move |cx| {
                let (initial, _, _) = open_placed(
                    bounds,
                    None,
                    controls.clone(),
                    send.clone(),
                    false,
                    key.clone(),
                    None,
                    visible.clone(),
                    false,
                    None,
                    cx,
                )
                .await
                .unwrap();
                let grace = Duration::from_millis(500);
                initial
                    .update(cx, |p, w, cx| {
                        // Logical visibility only: the fixture never shows or focuses its HWND.
                        p.kept_visible();
                        p.hide_with_grace(grace, w, cx)
                    })
                    .unwrap()
                    .unwrap();

                let (reopened, _, created) = open_placed(
                    bounds,
                    None,
                    controls,
                    send,
                    false,
                    key.clone(),
                    Some((initial, key)),
                    visible,
                    false,
                    None,
                    cx,
                )
                .await
                .unwrap();
                assert!(!created);
                reopened.update(cx, |p, _, _| p.kept_visible()).unwrap();
                cx.background_executor().timer(grace * 2).await;
                reopened
                    .update(cx, |p, w, cx| {
                        assert!(p.visible.get());
                        p.hide_with_grace(grace, w, cx)
                    })
                    .unwrap()
                    .unwrap();
                cx.background_executor().timer(grace * 2).await;
                assert!(reopened.update(cx, |_, _, _| ()).is_err());
                result.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    assert!(completed.get());
}
