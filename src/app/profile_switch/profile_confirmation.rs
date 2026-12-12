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
    App, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, Role, Window, WindowHandle,
    WindowId, div, prelude::*, px, size,
};

use super::{activate_profile_popup, profile_popup_options};
use crate::app::theme::{BODY_FONT, Theme};
use crate::app::{DisplayPanel, NextControl, PreviousControl};

const WIDTH: i32 = 400;
const HEIGHT: i32 = 240;

pub(in crate::app) enum ConfirmationStatus {
    Working(&'static str),
    Failed(String),
}

pub(in crate::app) struct ProfileConfirmation {
    panel: Entity<DisplayPanel>,
    name: String,
    focus: FocusHandle,
    id: WindowId,
}

pub(in crate::app) fn open(
    name: String,
    panel: Entity<DisplayPanel>,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<ProfileConfirmation>> {
    open_with_visibility(name, panel, true, cx)
}

pub(in crate::app) fn open_with_visibility(
    name: String,
    panel: Entity<DisplayPanel>,
    show: bool,
    cx: &mut App,
) -> anyhow::Result<WindowHandle<ProfileConfirmation>> {
    let handle = cx.open_window(
        gpui::WindowOptions {
            focus: show,
            show,
            ..profile_popup_options(size(px(WIDTH as f32), px(HEIGHT as f32)), cx)
        },
        |window, cx| {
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
                focus.focus(window, cx);
                cx.observe(&panel, |_, _, cx| cx.notify()).detach();
                cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                    .detach();
                ProfileConfirmation {
                    panel,
                    name,
                    focus,
                    id,
                }
            })
        },
    )?;
    if show {
        handle.update(cx, |popup, window, cx| {
            if let Err(error) = activate_profile_popup(window) {
                popup.dismiss(window, cx);
                return Err(error);
            }
            Ok(())
        })??;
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
        let seconds = panel
            .pending
            .as_ref()
            .filter(|pending| pending.confirmation_window_id == Some(self.id))
            .map(|pending| pending.seconds_remaining());
        let (description, failed) = match status {
            ConfirmationStatus::Working(progress) => (
                seconds.map_or_else(
                    || (*progress).to_owned(),
                    |seconds| format!("Reverting in {seconds}s."),
                ),
                false,
            ),
            ConfirmationStatus::Failed(error) => (error.clone(), true),
        };
        let ready = seconds.is_some();
        let weak = cx.entity().downgrade();
        let detail = div()
            .w_full()
            .child(div().truncate().child(self.name.clone()))
            .when_some(seconds, |el, remaining| {
                el.child(
                    div().my_2().child(
                        fluent_gpui::ProgressBar::new(
                            "revert-progress",
                            "Time remaining before restoring displays",
                            remaining as f32 * 100. / super::CONFIRMATION.as_secs_f32(),
                        )
                        .light_theme(theme.light)
                        .with_accent(theme.accent),
                    ),
                )
            })
            .child(
                fluent_gpui::InfoBar::new("confirmation-status", "", description.clone())
                    .severity(if failed {
                        fluent_gpui::InfoSeverity::Error
                    } else {
                        fluent_gpui::InfoSeverity::Informational
                    })
                    .light_theme(theme.light),
            );
        let confirm = fluent_gpui::ContentDialog::new(
            "profile-confirmation-dialog",
            if ready {
                "Keep changes?"
            } else {
                "Could not switch profile"
            },
            detail,
            move |action, window, cx| {
                let _ = weak.update(cx, |popup, cx| {
                    if ready {
                        popup.resolve(action == fluent_gpui::DialogAction::Primary, cx);
                    } else {
                        popup.dismiss(window, cx);
                    }
                });
            },
        )
        .standalone()
        .labels(
            if ready { "Keep changes" } else { "" },
            if ready { "Revert" } else { "Close" },
        )
        .button_theme(theme.button_theme())
        .light_theme(theme.light);
        if ready || failed {
            let dialog = if ready {
                confirm.default_button(fluent_gpui::DialogAction::Primary)
            } else {
                confirm
            };
            return div()
                .size_full()
                .font_family(BODY_FONT)
                .child(dialog)
                .into_any_element();
        }
        div()
            .id("tray-profile-confirmation")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .rounded(px(8.))
            .border_1()
            .border_color(theme.stroke)
            .bg(theme.backdrop)
            .font_family(BODY_FONT)
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(theme.text)
            .on_action(|_: &NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousControl, window, cx| window.focus_prev(cx))
            .on_key_down(cx.listener(|popup, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    popup.dismiss(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(20.))
                    .line_height(px(28.))
                    .font_family("Segoe UI Variable Display")
                    .child("Switch profile"),
            )
            .child(div().truncate().child(self.name.clone()))
            .child(
                fluent_gpui::ProgressBar::indeterminate("switch-progress", description.clone())
                    .light_theme(theme.light)
                    .with_accent(theme.accent),
            )
            .child(
                theme
                    .muted()
                    .id("profile-popup-status")
                    .role(Role::Status)
                    .aria_label(description.clone())
                    .overflow_y_scroll()
                    .flex_1()
                    .child(description),
            )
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
            let popup = open_with_visibility("Fixture".into(), panel.clone(), false, cx).unwrap();
            // Simulate a stale physical size left by the previous display.
            popup.update(cx, |_, window, _| window.resize(size(px(200.), px(120.)))).unwrap();
            let id = AnyWindowHandle::from(popup).window_id();
            let target_layout = crate::displays::preview_displays()
                .into_iter().take(1).map(|d| (d.id, d.settings)).collect();
            let mut fixture = crate::displays::fixture_preview(&target_layout).unwrap().unwrap();
            fixture.confirmation_position = Some(position);
            panel.update(cx, |panel, cx| panel.start_confirmation(fixture, Some(id), cx));
            cx.spawn(async move |cx| {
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
