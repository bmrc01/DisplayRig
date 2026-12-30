//! Hidden rendering fixtures and cold versus warm timing.
use super::*;

#[cfg(feature = "visual-tests")]
pub(in crate::app) async fn open_hidden_fixture(
    controls: Entity<DisplayPanel>,
    cx: &mut gpui::AsyncApp,
) -> WindowHandle<TrayBrightness> {
    let (send, _) = async_channel::unbounded();
    let bounds = cx.update(|cx| {
        let desired = controls.read(cx).tray_height();
        Bounds::centered(None, size(px(WIDTH), desired), cx)
    });
    cx.open_window(
        WindowOptions {
            show: false,
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        move |_, cx| {
            cx.new(|cx| TrayBrightness {
                controls,
                focus: cx.focus_handle(),
                scrollbar: Scrollbar::default(),
                chrome: PopoverChrome::new(PopoverBackdrop::Acrylic),
                send,
                mock: true,
                mock_message: None,
                visible: Rc::new(Cell::new(false)),
                live_placement: None,
                entrance: (0, (0, 0)),
                eviction: None,
            })
        },
    )
    .await
    .expect("create hidden popover capture window")
}

#[cfg(debug_assertions)]
pub(crate) async fn draw_hidden_fixture(cx: &mut gpui::AsyncApp) {
    let (panel, bounds) = cx.update(|cx| {
        let panel = cx.new(|_| DisplayPanel::preview_panel());
        let bounds = Bounds::centered(None, size(px(WIDTH), height(2)), cx);
        (panel, bounds)
    });
    let (send, _) = async_channel::unbounded();
    let open_started = std::time::Instant::now();
    let window = cx
        .open_window(
            WindowOptions {
                show: false,
                titlebar: None,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |_, cx| {
                cx.new(|cx| TrayBrightness {
                    controls: panel,
                    focus: cx.focus_handle(),
                    scrollbar: Scrollbar::default(),
                    chrome: PopoverChrome::new(PopoverBackdrop::Acrylic),
                    send,
                    mock: true,
                    mock_message: None,
                    pending_power: None,
                    visible: Rc::new(Cell::new(false)),
                    live_placement: None,
                    entrance: (0, (0, 0)),
                    eviction: None,
                })
            },
        )
        .await
        .expect("create hidden popover fixture");
    let open_elapsed = open_started.elapsed();
    let draw_started = std::time::Instant::now();
    cx.update_window(gpui::AnyWindowHandle::from(window), |_, w, cx| {
        w.draw(cx).clear(cx);
    })
    .expect("draw hidden popover fixture");
    let draw_elapsed = draw_started.elapsed();
    eprintln!(
        "popover fixture first rendered frame: open {open_elapsed:?}; render {draw_elapsed:?}; total {:?}",
        open_elapsed + draw_elapsed
    );
}

/// Hidden cold-versus-warm benchmark for the real popover view. It uses fixture
/// data and fixed bounds, without display enumeration or monitor I/O.
#[cfg(any(debug_assertions, test))]
#[cfg_attr(test, test)]
#[cfg_attr(test, ignore = "hidden GPUI renderer benchmark")]
pub(crate) fn frame_benchmark() {
    use std::time::{Instant, SystemTime, UNIX_EPOCH};
    let start = Instant::now();
    let entered = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_micros();
    gpui_platform::application()
        .with_windowing(gpui::WindowingRequest::Headless)
        .with_quit_mode(gpui::QuitMode::Explicit)
        .run(move |cx| {
            let headless = start.elapsed();
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.request_windowing(gpui::WindowingRequest::Windowed(
                        gpui::GraphicalEnvironment::detect(),
                    ))
                })
                .await
                .expect("initialize renderer");
                let renderer = start.elapsed() - headless;
                benchmark_draws(cx, entered, headless, renderer).await;
            })
            .detach();
        });
}

#[cfg(any(debug_assertions, test))]
async fn benchmark_draws(
    cx: &mut gpui::AsyncApp,
    entered: u128,
    headless: std::time::Duration,
    renderer: std::time::Duration,
) {
    let controls = cx.new(|_| DisplayPanel::preview_panel());
    let (send, _) = async_channel::unbounded();
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(WIDTH), height(2)));
    let mut anchor = Rect::default();
    anchor.position.x = 40.;
    anchor.position.y = 40.;
    anchor.size.width = 20;
    anchor.size.height = 20;
    let key = placement_key(anchor, None, 1., bounds);
    let visible = Rc::new(Cell::new(false));
    let cold_started = std::time::Instant::now();
    let (cold, key, _) = open_placed(
        bounds,
        None,
        controls.clone(),
        send.clone(),
        true,
        key,
        None,
        visible.clone(),
        false,
        None,
        cx,
    )
    .await
    .expect("create cold hidden popover benchmark window");
    let cold_create = cold_started.elapsed();
    let cold_draw_started = std::time::Instant::now();
    cx.update_window(gpui::AnyWindowHandle::from(cold), |_, window, cx| {
        window.draw(cx).clear(cx);
    })
    .expect("draw cold hidden popover benchmark window");
    let cold_draw = cold_draw_started.elapsed();
    let drawn = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_micros();
    let hwnd = cold.update(cx, |_, w, _| native_hwnd(w).unwrap()).unwrap();

    let reused_started = std::time::Instant::now();
    let (reused, _, _) = open_placed(
        bounds,
        None,
        controls,
        send,
        true,
        key.clone(),
        Some((cold, key)),
        visible,
        false,
        None,
        cx,
    )
    .await
    .expect("reuse exact-placement hidden popover window");
    let lookup = reused_started.elapsed();
    assert_eq!(
        gpui::AnyWindowHandle::from(cold).window_id(),
        gpui::AnyWindowHandle::from(reused).window_id(),
        "exact placement must preserve the native window identity",
    );
    let reused_draw_started = std::time::Instant::now();
    cx.update_window(gpui::AnyWindowHandle::from(reused), |_, window, cx| {
        window.draw(cx).clear(cx);
    })
    .expect("draw reused hidden popover benchmark window");
    let reused_draw = reused_draw_started.elapsed();
    assert_eq!(
        hwnd,
        reused
            .update(cx, |_, w, _| native_hwnd(w).unwrap())
            .unwrap()
    );
    // SAFETY: the window remains owned by GPUI for both draws.
    assert!(!unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd) }.as_bool());
    eprintln!(
        "fixture_us {entered} {drawn} {} {} {} {} {} {}",
        headless.as_micros(),
        renderer.as_micros(),
        cold_create.as_micros(),
        cold_draw.as_micros(),
        lookup.as_micros(),
        reused_draw.as_micros()
    );
    eprintln!(
        "popover warm benchmark (fixture, hidden, no monitor/power I/O): cold create {cold_create:?}, cold draw {cold_draw:?}, exact-key reuse {lookup:?}, reused draw {reused_draw:?}"
    );
    cx.background_executor()
        .timer(std::time::Duration::from_millis(150))
        .await;
    cx.update(|cx| cx.quit());
}
