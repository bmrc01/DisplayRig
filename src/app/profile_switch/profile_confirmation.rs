use anyhow::{Result, ensure};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowRect, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SetWindowPos,
};

use gpui::{
    AnyWindowHandle, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, Role, Window,
    WindowHandle, WindowId, div, prelude::*, px, size,
};

use super::{activate_profile_popup, profile_popup_options};
use crate::app::components::popover::{
    self, PopoverBackdrop, PopoverChrome, PopoverTokens, animate_from_offset, move_native_by,
};
use crate::app::theme::{ButtonStyle, ICON_DISPLAY, Theme, icon};
use crate::app::{DisplayPanel, NextControl, PreviousControl};

const WIDTH: i32 = 400;
const HEIGHT: i32 = 240;
const FOOTER_HEIGHT: f32 = 64.;

pub(in crate::app) enum ConfirmationStatus {
    Working(&'static str),
    Failed(String),
}

pub(in crate::app) struct ProfileConfirmation {
    panel: Entity<DisplayPanel>,
    name: String,
    chrome: PopoverChrome,
    focus: FocusHandle,
    keep_focus: FocusHandle,
    revert_focus: FocusHandle,
    id: WindowId,
}

pub(in crate::app) async fn open(
    name: String,
    panel: Entity<DisplayPanel>,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<WindowHandle<ProfileConfirmation>> {
    open_with_visibility(name, panel, true, cx).await
}

pub(in crate::app) async fn open_with_visibility(
    name: String,
    panel: Entity<DisplayPanel>,
    show: bool,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<WindowHandle<ProfileConfirmation>> {
    let options = cx.update(|cx| gpui::WindowOptions {
        focus: show,
        show,
        ..profile_popup_options(size(px(WIDTH as f32), px(HEIGHT as f32)), cx)
    });
    let handle = cx
        .open_window(options, move |window, cx| {
            let id = window.window_handle().window_id();
            window.set_window_title("DisplayRig profile confirmation");
            panel.update(cx, |panel, cx| {
                panel.confirmation_status =
                    Some((id, ConfirmationStatus::Working("Applying profile…")));
                cx.notify();
            });
            let on_close = panel.downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                let _ = on_close.update(cx, |panel, cx| panel.cancel_confirmation(id, cx));
                true
            });
            cx.new(|cx| {
                let focus = cx.focus_handle();
                let keep_focus = cx.focus_handle();
                let revert_focus = cx.focus_handle();
                focus.focus(window, cx);
                cx.observe(&panel, |_, _, cx| cx.notify()).detach();
                cx.observe_window_appearance(window, |popup: &mut ProfileConfirmation, _, cx| {
                    popup.chrome.invalidate();
                    cx.notify();
                })
                .detach();
                ProfileConfirmation {
                    panel,
                    name,
                    chrome: PopoverChrome::new(PopoverBackdrop::Acrylic),
                    focus,
                    keep_focus,
                    revert_focus,
                    id,
                }
            })
        })
        .await?;
    if show {
        cx.update(|cx| -> anyhow::Result<()> {
            let offset = if cx.reduce_motion() { (0, 0) } else { (0, 25) };
            let shifted = handle.update(cx, |popup, window, cx| -> anyhow::Result<bool> {
                let shifted = offset != (0, 0) && move_native_by(window, offset).is_ok();
                if let Err(error) = activate_profile_popup(window) {
                    popup.dismiss(window, cx);
                    return Err(error);
                }
                Ok(shifted)
            })??;
            if shifted {
                animate_from_offset(AnyWindowHandle::from(handle), offset, cx);
            }
            Ok(())
        })?;
    }
    Ok(handle)
}

fn physical_size(dpi: u32) -> (i32, i32) {
    let scale = |logical| (logical * dpi as i32 + 48) / 96;
    (scale(WIDTH), scale(HEIGHT))
}

fn centered(area: RECT, width: i32, height: i32) -> (i32, i32) {
    (
        area.left + ((area.right - area.left - width) / 2).max(0),
        area.top + ((area.bottom - area.top - height) / 2).max(0),
    )
}

pub(in crate::app) fn show_on_display(hwnd: HWND, position: Option<(i32, i32)>) -> Result<()> {
    // SAFETY: The popup is live on this UI thread and all output buffers are local.
    unsafe {
        let mut flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        let mut outer = RECT::default();
        GetWindowRect(hwnd, &mut outer)?;
        let area = if let Some((x, y)) = position {
            let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            ensure!(
                GetMonitorInfoW(monitor, &mut info).as_bool(),
                "Windows could not locate the display for confirmation."
            );
            // Let Windows deliver WM_DPICHANGED before measuring the destination
            // frame. Its suggested rectangle can still reflect the old layout.
            let (x, y) = centered(
                info.rcWork,
                outer.right - outer.left,
                outer.bottom - outer.top,
            );
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            )?;
            GetWindowRect(hwnd, &mut outer)?;
            Some(info.rcWork)
        } else {
            flags |= SWP_NOMOVE;
            None
        };
        let dpi = GetDpiForWindow(hwnd);
        ensure!(
            dpi != 0,
            "Windows could not read the confirmation window DPI."
        );
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client)?;
        let (w, h) = physical_size(dpi);
        let width = w + (outer.right - outer.left) - client.right;
        let height = h + (outer.bottom - outer.top) - client.bottom;
        let (x, y) = area.map_or((0, 0), |area| centered(area, width, height));
        SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, width, height, flags)?;
        let _ = super::SetForegroundWindow(hwnd);
    }
    Ok(())
}

impl ProfileConfirmation {
    fn resolve(&self, keep: bool, cx: &mut Context<Self>) {
        self.panel.update(cx, |panel, cx| {
            if panel
                .pending
                .as_ref()
                .is_some_and(|pending| pending.confirmation_window_id == Some(self.id))
            {
                panel.finish_preview(keep, cx);
            }
        });
    }

    fn dismiss(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel
            .update(cx, |panel, cx| panel.cancel_confirmation(self.id, cx));
        window.remove_window();
    }
}

impl Render for ProfileConfirmation {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self.panel.read(cx);
        let Some((_, status)) = panel
            .confirmation_status
            .as_ref()
            .filter(|(id, _)| *id == self.id)
        else {
            window.remove_window();
            return div().into_any_element();
        };
        let theme = Theme::for_window(window, panel.theme_choice);
        let surface = self.chrome.sync(window, theme.light);
        let tokens = PopoverTokens::for_theme(theme.light);
        let pending = panel
            .pending
            .as_ref()
            .filter(|pending| pending.confirmation_window_id == Some(self.id));
        let seconds = pending.map(|pending| pending.seconds_remaining());
        let layout = pending
            .map(|pending| pending.layout())
            .or_else(|| {
                panel
                    .profiles
                    .as_ref()
                    .and_then(|profiles| profiles.entries.get(&self.name))
            })
            .cloned();
        let (description, failed) = match status {
            ConfirmationStatus::Working(progress) => (
                seconds.map_or_else(
                    || (*progress).to_owned(),
                    |seconds| format!("Reverting to previous layout in {seconds}s"),
                ),
                false,
            ),
            ConfirmationStatus::Failed(error) => (error.clone(), true),
        };
        let ready = seconds.is_some();
        let title = if ready {
            "Keep display changes?"
        } else if failed {
            "Could not switch profile"
        } else if description.starts_with("Restoring") {
            "Restoring layout"
        } else {
            "Switching profile"
        };
        let revert_focused = self.revert_focus.is_focused(window);
        let keep_style = if ready && !revert_focused {
            ButtonStyle::Accent
        } else {
            ButtonStyle::Standard
        };
        let thumbnail = layout.as_ref().map_or_else(
            || {
                div()
                    .w(px(44.))
                    .h(px(24.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.secondary)
                    .child(icon(ICON_DISPLAY, 18.))
            },
            |layout| crate::app::layout_thumbnail(layout, theme, 44., 24.),
        );
        let profile_pill = popover::card(tokens)
            .flex_row()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .child(thumbnail)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.name.clone()),
            )
            .when_some(seconds, |el, remaining| {
                el.child(
                    div()
                        .flex_shrink_0()
                        .px_2()
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(tokens.badge_bg)
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.accent)
                        .child(format!("{remaining}s")),
                )
            });

        let footer = if ready {
            popover::footer(FOOTER_HEIGHT, tokens)
                .px_5()
                .gap_2()
                .child(
                    div().flex_1().min_w_0().flex().flex_col().child(
                        theme
                            .styled_button(
                                "confirm-keep",
                                keep_style,
                                true,
                                cx.listener(|popup, _, _, cx| popup.resolve(true, cx)),
                            )
                            .focus(&self.keep_focus)
                            .label("Keep changes"),
                    ),
                )
                .child(
                    div().flex_1().min_w_0().flex().flex_col().child(
                        theme
                            .styled_button(
                                "confirm-revert",
                                ButtonStyle::Standard,
                                true,
                                cx.listener(|popup, _, _, cx| popup.resolve(false, cx)),
                            )
                            .focus(&self.revert_focus)
                            .label("Revert"),
                    ),
                )
        } else {
            let close_label = if failed { "Close" } else { "Cancel" };
            popover::footer(FOOTER_HEIGHT, tokens)
                .px_5()
                .gap_2()
                .child(div().flex_1())
                .child(
                    div().flex_1().min_w_0().flex().flex_col().child(
                        theme
                            .styled_button(
                                "confirm-dismiss",
                                ButtonStyle::Standard,
                                true,
                                cx.listener(|popup, _, window, cx| popup.dismiss(window, cx)),
                            )
                            .focus(&self.revert_focus)
                            .label(close_label),
                    ),
                )
        };

        popover::shell("tray-profile-confirmation", theme, surface)
            .role(Role::Dialog)
            .aria_label(title)
            .track_focus(&self.focus)
            .on_action(|_: &NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousControl, window, cx| window.focus_prev(cx))
            .on_key_down(cx.listener(move |popup, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        if ready {
                            popup.resolve(false, cx);
                        } else {
                            popup.dismiss(window, cx);
                        }
                        cx.stop_propagation();
                    }
                    "enter"
                        if ready
                            && !event.is_held
                            && !event.keystroke.modifiers.modified()
                            && !popup.revert_focus.is_focused(window) =>
                    {
                        popup.resolve(true, cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .px_5()
                    .pt_5()
                    .pb_4()
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(20.))
                            .line_height(px(28.))
                            .font_family("Segoe UI Variable Display")
                            .child(title),
                    )
                    .child(profile_pill)
                    .when(failed, |el| {
                        el.child(
                            div()
                                .id("profile-popup-error")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(
                                    fluent_gpui::InfoBar::new(
                                        "confirmation-status",
                                        "",
                                        description.clone(),
                                    )
                                    .severity(fluent_gpui::InfoSeverity::Error)
                                    .light_theme(theme.light),
                                ),
                        )
                    })
                    .when(!failed, |el| {
                        let status_text = description.clone();
                        el.child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .justify_center()
                                .gap_2()
                                .child(
                                    theme
                                        .muted()
                                        .id("profile-popup-status")
                                        .role(Role::Status)
                                        .aria_label(status_text.clone())
                                        .truncate()
                                        .child(status_text),
                                )
                                .child(if let Some(remaining) = seconds {
                                    fluent_gpui::ProgressBar::new(
                                        "revert-progress",
                                        "Time remaining before restoring displays",
                                        remaining as f32 * 100. / super::CONFIRMATION.as_secs_f32(),
                                    )
                                    .light_theme(theme.light)
                                    .with_accent(theme.accent)
                                } else {
                                    fluent_gpui::ProgressBar::indeterminate(
                                        "switch-progress",
                                        description.clone(),
                                    )
                                    .light_theme(theme.light)
                                    .with_accent(theme.accent)
                                }),
                        )
                    }),
            )
            .child(footer)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AnyWindowHandle;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow};

    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, IsWindowVisible, WS_EX_TOPMOST,
    };

    #[test]
    fn confirmation_follows_destination_scale() {
        let area = RECT {
            left: -3840,
            top: 0,
            right: 0,
            bottom: 2100,
        };
        for (dpi, width, height) in [
            (96, 400, 240),
            (120, 500, 300),
            (192, 800, 480),
            (288, 1200, 720),
        ] {
            assert_eq!(physical_size(dpi), (width, height));
            let (x, y) = centered(area, width, height);
            assert_eq!((x + width / 2, y + height / 2), (-1920, 1050));
        }
    }

    #[test]
    #[ignore = "opens a fixture popup on a real Windows display; no display changes"]
    fn native_confirmation_moves_and_stays_topmost() {
        let layout = crate::displays::current_layout().expect("read real desktop");
        // SAFETY: Querying the HMONITOR for the active desktop is read-only.
        let initial = unsafe {
            MonitorFromWindow(
                windows::Win32::Foundation::HWND::default(),
                MONITOR_DEFAULTTOPRIMARY,
            )
        };
        let points: Vec<_> = layout
            .values()
            .filter_map(|s| s.mode)
            .map(|m| (m.x + m.width as i32 / 2, m.y + m.height as i32 / 2))
            .collect();
        let position = points
            .iter()
            .copied()
            .find(|&(x, y)| {
                // SAFETY: There are no pointers to external memory.
                unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) != initial }
            })
            .or_else(|| points.first().copied())
            .expect("an active monitor");
        gpui_platform::application().run(move |cx| {
            let panel = cx.new(|_| DisplayPanel::default());
            cx.spawn(async move |cx| {
                let popup = open_with_visibility("Fixture".into(), panel.clone(), false, cx)
                    .await
                    .unwrap();
                cx.update(|cx| {
                    // Simulate a stale physical size left by the previous display.
                    popup
                        .update(cx, |_, window, _| window.resize(size(px(200.), px(120.))))
                        .unwrap();
                    let id = AnyWindowHandle::from(popup).window_id();
                    let target_layout = crate::displays::preview_displays()
                        .into_iter()
                        .take(1)
                        .map(|d| (d.id, d.settings))
                        .collect();
                    let mut fixture = crate::displays::fixture_preview(&target_layout)
                        .unwrap()
                        .unwrap();
                    fixture.confirmation_position = Some(position);
                    panel.update(cx, |panel, cx| {
                        panel.start_confirmation(fixture, Some(id), cx)
                    });
                });
                cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
                cx.update(|cx| {
                popup.update(cx, |_, window, _| {
                    let hwnd = crate::app::native_window(window).unwrap();
                    // SAFETY: This is the test's live window. Verify the native state, not GPUI's cache.
                    unsafe {
                        let expected = MonitorFromPoint(POINT { x: position.0, y: position.1 }, MONITOR_DEFAULTTONEAREST);
                        assert_eq!(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), expected);
                        assert!(IsWindowVisible(hwnd).as_bool());
                        let dpi = GetDpiForWindow(hwnd);
                        let mut client = RECT::default();
                        GetClientRect(hwnd, &mut client).unwrap();
                        assert_eq!((client.right, client.bottom), physical_size(dpi));
                        eprintln!("DPI {dpi}, viewport {:?}", window.viewport_size());
                        assert_eq!(window.viewport_size(), size(px(WIDTH as f32), px(HEIGHT as f32)));
                        assert_ne!(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize, 0);
                        eprintln!("Verified confirmation on expected monitor with WS_EX_TOPMOST; different from primary: {}", expected != initial);
                    }
                    window.remove_window();
                }).unwrap();
                cx.quit();
                });
            }).detach();
        });
    }
}
