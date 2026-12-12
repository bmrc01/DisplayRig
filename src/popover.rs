use async_channel::Sender;
use gpui::{
    App, Bounds, Context, DisplayId, Entity, FocusHandle, FontWeight, KeyDownEvent, Pixels, Window,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, div, point, prelude::*, px, size,
};
use tray_icon::Rect;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
};

use crate::app::Panel;
use crate::app::scrollbar::Scrollbar;
use crate::app::theme::{BODY_FONT, ButtonStyle, Theme, WINDOW_BACKDROP, icon};
use crate::displays;
use crate::tray::Command;

const WIDTH: f32 = 356.;
const ROW_HEIGHT: f32 = 62.;
const ROW_GAP: f32 = 4.;
const BODY_PADDING: f32 = 8.;
const HEADER_HEIGHT: f32 = 46.;
const FOOTER_HEIGHT: f32 = 48.;
const MARGIN: f32 = 8.;

pub(crate) struct Popover {
    controls: Entity<Panel>,
    focus: FocusHandle,
    scrollbar: Scrollbar,
    send: Sender<Command>,
    mock: bool,
    mock_message: Option<String>,
}

pub(crate) fn open(
    anchor: Rect,
    controls: Entity<Panel>,
    send: Sender<Command>,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<Popover>> {
    // Reading the active topology is quick. Brightness queries run on the panel's worker.
    let rows = displays::current_layout().map_or(1, |layout| layout.len().max(1));
    let fallback = Bounds::centered(None, size(px(WIDTH), height(rows)), cx);
    let (display_id, bounds) =
        placement(anchor, rows, cx).map_or((None, fallback), |(id, bounds)| (Some(id), bounds));

    open_at(bounds, display_id, controls, send, false, cx)
}

fn open_at(
    bounds: Bounds<Pixels>,
    display_id: Option<DisplayId>,
    controls: Entity<Panel>,
    send: Sender<Command>,
    mock: bool,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<Popover>> {
    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind: if mock {
                WindowKind::Normal
            } else {
                WindowKind::PopUp
            },
            show: mock,
            display_id,
            window_background: WINDOW_BACKDROP,
            is_resizable: false,
            is_minimizable: false,
            is_movable: false,
            ..Default::default()
        },
        |window, cx| {
            window.set_window_title("DisplayRig brightness");
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                cx.observe(&controls, |_, _, cx| cx.notify()).detach();
                cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                    .detach();
                cx.observe_window_activation(window, move |_, window, _| {
                    if !mock && !window.is_window_active() {
                        window.remove_window();
                    }
                })
                .detach();
                Popover {
                    controls,
                    focus,
                    scrollbar: Scrollbar::default(),
                    send,
                    mock,
                    mock_message: None,
                }
            })
        },
    )?;
    handle.update(cx, |_, window, _| {
        if mock {
            if let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window) {
                if let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw() {
                    // Show only the isolated preview window.
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindow(
                            windows::Win32::Foundation::HWND(handle.hwnd.get() as _),
                            windows::Win32::UI::WindowsAndMessaging::SW_SHOW,
                        );
                    }
                }
            }
        }
        window.activate_window()
    })?;
    Ok(handle)
}

/// Standalone UI preview: no tray, display enumeration, or power commands.
pub(crate) fn preview() {
    gpui_platform::application().run(|cx| {
        let controls = cx.new(|_| Panel::preview_panel());
        let (send, _) = async_channel::unbounded();
        let bounds = Bounds::centered(None, size(px(WIDTH), height(2)), cx);
        open_at(bounds, None, controls, send, true, cx).expect("open preview");
    });
}

fn monitor_off_icon() -> gpui::Div {
    icon("\u{ea14}", 16.)
}

const POWER_WARNING: &str = "The physical power button may be needed to turn it back on.";

struct PopoverTooltip(Theme, String);

impl Render for PopoverTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded(px(4.))
            .border_1()
            .border_color(self.0.stroke)
            .bg(self.0.surface)
            .text_color(self.0.text)
            .text_size(px(12.))
            .max_w(px(280.))
            .child(self.1.clone())
    }
}

fn height(rows: usize) -> Pixels {
    px(HEADER_HEIGHT
        + FOOTER_HEIGHT
        + 2. * BODY_PADDING
        + 2.
        + rows as f32 * ROW_HEIGHT
        + rows.saturating_sub(1) as f32 * ROW_GAP)
}

fn placement(anchor: Rect, rows: usize, cx: &App) -> Option<(DisplayId, Bounds<Pixels>)> {
    let left = anchor.position.x as i32;
    let top = anchor.position.y as i32;
    let rect = RECT {
        left,
        top,
        right: left + anchor.size.width as i32,
        bottom: top + anchor.size.height as i32,
    };
    let mut monitor_info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: The rectangle and monitor info are initialized and valid for the calls.
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) };
    if !unsafe { GetMonitorInfoW(monitor, &mut monitor_info) }.as_bool() {
        return None;
    }
    let id = DisplayId::new(monitor.0 as u64);
    let display = cx
        .displays()
        .into_iter()
        .find(|display| display.id() == id)?;
    let physical_width = (monitor_info.rcMonitor.right - monitor_info.rcMonitor.left) as f32;
    let scale = display.bounds().size.width.as_f32() / physical_width;
    let work = display.visible_bounds();
    let margin = px(MARGIN);
    let width = px(WIDTH).min(work.size.width - 2. * margin);
    let height = height(rows).min(work.size.height - 2. * margin);
    let anchor_left = px(rect.left as f32 * scale);
    let anchor_right = px(rect.right as f32 * scale);
    let anchor_top = px(rect.top as f32 * scale);
    let anchor_bottom = px(rect.bottom as f32 * scale);

    let x = if anchor_right <= work.left() {
        anchor_right + margin
    } else if anchor_left >= work.right() {
        anchor_left - width - margin
    } else {
        anchor_right - width
    };
    let y = if anchor_bottom <= work.top() {
        anchor_bottom + margin
    } else if anchor_top - height - margin >= work.top() {
        anchor_top - height - margin
    } else {
        anchor_bottom + margin
    };
    Some((
        id,
        Bounds::new(
            point(
                x.clamp(work.left() + margin, work.right() - width - margin),
                y.clamp(work.top() + margin, work.bottom() - height - margin),
            ),
            size(width, height),
        ),
    ))
}

impl Render for Popover {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::for_window(window, self.controls.read(cx).theme_choice);
        let send = self.send.clone();
        let mock = self.mock;
        let mock_view = cx.entity().downgrade();
        let mock_message = self.mock_message.clone();
        let panel_view = self.controls.downgrade();
        let ready = self.controls.read(cx).power_ready();
        let supported = self
            .controls
            .read(cx)
            .active_displays()
            .filter(|d| d.power_control.is_some())
            .count();
        let total = self.controls.read(cx).active_displays().count();
        let supported = if mock { 1 } else { supported };
        let global_enabled = ready && supported > 0;
        let global_label = if supported == 0 {
            "No active monitors support power off".into()
        } else if !ready {
            "Turn off monitors is temporarily unavailable".into()
        } else if supported == total {
            format!("Turn off all monitors. {POWER_WARNING}")
        } else {
            format!(
                "Turn off monitors ({supported} of {total}). Unsupported monitors stay on. {POWER_WARNING}"
            )
        };
        let global_tooltip = global_label.clone();
        let global_panel = self.controls.downgrade();
        let rows = self.controls.update(cx, |panel, cx| {
            div()
                .id("active-displays")
                .flex()
                .flex_col()
                .py(px(BODY_PADDING))
                .px_4()
                .gap(px(ROW_GAP))
                .children(panel.active_displays().map(|display| {
                    let view = mock_view.clone();
                    let panel_view = panel_view.clone();
                    let id = display.id.clone();
                    let can_turn_off = if mock {
                        display.id == "preview-1"
                    } else {
                        display.power_control.is_some()
                    };
                    let enabled = ready && can_turn_off;
                    let name = display.name.clone();
                    let label = if !can_turn_off {
                        format!("{name} does not support power off")
                    } else if !ready {
                        format!("Turn off {name} is temporarily unavailable")
                    } else {
                        format!("Turn off {name}. {POWER_WARNING}")
                    };
                    let tooltip = label.clone();
                    let row = div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .h(px(ROW_HEIGHT))
                        .justify_center()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().truncate().child(display.name.clone()))
                                .child(
                                    theme
                                        .styled_button(
                                            gpui::SharedString::from(format!(
                                                "monitor-off-{}",
                                                display.id
                                            )),
                                            ButtonStyle::Subtle,
                                            enabled,
                                            move |_, _, cx| {
                                                if mock {
                                                    let _ = view.update(cx, |popover, cx| {
                                                        popover.mock_message = Some(
                                                            "Preview: individual action only"
                                                                .into(),
                                                        );
                                                        cx.notify();
                                                    });
                                                } else {
                                                    let _ = panel_view.update(cx, |panel, cx| {
                                                        panel.power_off(Some(id.clone()), cx)
                                                    });
                                                }
                                            },
                                        )
                                        .customize(move |el| {
                                            el.w(px(32.)).px_0().aria_label(label).tooltip(
                                                move |_, cx| {
                                                    cx.new(|_| {
                                                        PopoverTooltip(theme, tooltip.clone())
                                                    })
                                                    .into()
                                                },
                                            )
                                        })
                                        .icon(monitor_off_icon()),
                                ),
                        );
                    if let Some(level) = display.brightness {
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(icon("\u{e706}", 16.))
                                .child(panel.brightness_control(display, level, theme, cx)),
                        )
                    } else {
                        row.child(theme.muted().child("Brightness unavailable"))
                    }
                }))
                .when_some(panel.popover_message(), |el, message| {
                    el.child(theme.muted().child(message.to_owned()))
                })
        });

        div()
            .id("brightness-popover")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(8.))
            .border_1()
            .border_color(theme.stroke)
            .bg(theme.backdrop)
            .font_family(BODY_FONT)
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(theme.text)
            .on_key_down(|event: &KeyDownEvent, window, _| {
                if event.keystroke.key == "escape" {
                    window.remove_window();
                }
            })
            .on_action(|_: &crate::app::NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &crate::app::PreviousControl, window, cx| window.focus_prev(cx))
            .child(
                div()
                    .h(px(HEADER_HEIGHT))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px_4()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Brightness")
                    .when_some(mock_message, |el, message| {
                        el.child(
                            div()
                                .ml_auto()
                                .text_size(px(11.))
                                .text_color(theme.secondary)
                                .child(message),
                        )
                    }),
            )
            .child(self.scrollbar.wrap(rows, theme))
            .child(
                div()
                    .h(px(FOOTER_HEIGHT))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .border_t_1()
                    .border_color(theme.stroke)
                    .bg(theme.surface)
                    .child(
                        theme
                            .styled_button(
                                "turn-off-all",
                                ButtonStyle::Subtle,
                                global_enabled,
                                move |_, _, cx| {
                                    if mock {
                                        let _ = mock_view.update(cx, |popover, cx| {
                                            popover.mock_message =
                                                Some("Preview: global action only".into());
                                            cx.notify();
                                        });
                                    } else {
                                        let _ = global_panel
                                            .update(cx, |panel, cx| panel.power_off(None, cx));
                                    }
                                },
                            )
                            .customize(move |el| {
                                el.w(px(32.)).px_0().aria_label(global_label).tooltip(
                                    move |_, cx| {
                                        cx.new(|_| PopoverTooltip(theme, global_tooltip.clone()))
                                            .into()
                                    },
                                )
                            })
                            .icon(monitor_off_icon()),
                    )
                    .child(
                        theme
                            .styled_button("settings", ButtonStyle::Subtle, true, move |_, _, _| {
                                let _ = send.try_send(Command::Home);
                            })
                            .customize(move |el| {
                                el.w(px(32.)).px_0().aria_label("Display settings").tooltip(
                                    move |_, cx| {
                                        cx.new(|_| PopoverTooltip(theme, "Display settings".into()))
                                            .into()
                                    },
                                )
                            })
                            .icon(icon("\u{e713}", 16.)),
                    ),
            )
    }
}
