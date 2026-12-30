use anyhow::Result;
use gpui::{
    Bounds, Context, FocusHandle, FontWeight, Image, ImageFormat, KeyDownEvent, Window,
    WindowBounds, WindowOptions, div, img, prelude::*, px, size,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use super::theme::ButtonStyle;
use super::{APP_ICON, BODY_FONT, Command, MicaChrome, Theme, ThemeChoice, WINDOW_BACKDROP};

// A cropped Windows 11 capture of the tray overflow, bundled with the executable.
static TRAY_IMAGE: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../../assets/welcome-tray.png").to_vec(),
    ))
});

pub(super) fn should_show_packaged() -> bool {
    match crate::package::welcome_seen() {
        Ok(seen) => !seen,
        Err(error) => {
            eprintln!("Could not read DisplayRig welcome state: {error}");
            false
        }
    }
}

#[derive(Clone, Copy)]
struct Presentation {
    onboarding: bool,
    ask: bool,
    packaged: bool,
    preview: bool,
}

impl Presentation {
    fn height(self) -> f32 {
        match (self.onboarding, self.ask) {
            (true, true) => 448.,
            (false, true) => 282.,
            _ => 348.,
        }
    }
}

pub(super) async fn open(
    packaged: bool,
    onboarding: bool,
    commands: async_channel::Sender<Command>,
    cx: &mut gpui::AsyncApp,
) -> Result<()> {
    open_window(
        ThemeChoice::load(),
        Presentation {
            packaged,
            onboarding,
            ask: crate::analytics::needs_choice(),
            preview: false,
        },
        onboarding.then_some(commands),
        true,
        cx,
    )
    .await
    .map(|_| ())
}

#[cfg(debug_assertions)]
pub(super) async fn open_with_theme(
    choice: ThemeChoice,
    onboarding: bool,
    cx: &mut gpui::AsyncApp,
) -> Result<()> {
    open_window(
        choice,
        Presentation {
            packaged: false,
            onboarding,
            ask: true,
            preview: true,
        },
        None,
        true,
        cx,
    )
    .await
    .map(|_| ())
}

async fn open_window(
    choice: ThemeChoice,
    presentation: Presentation,
    commands: Option<async_channel::Sender<Command>>,
    show: bool,
    cx: &mut gpui::AsyncApp,
) -> Result<gpui::AnyWindowHandle> {
    let bounds =
        cx.update(|cx| Bounds::centered(None, size(px(466.), px(presentation.height())), cx));
    let handle = cx
        .open_window(
            WindowOptions {
                show,
                focus: show,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(fluent_gpui::TitleBar::window_options(tr!("brand"))),
                window_background: WINDOW_BACKDROP,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            },
            move |window, cx| {
                let opened_revision = crate::analytics::consent_revision();
                let handled = Rc::new(Cell::new(false));
                let close_handled = Rc::clone(&handled);
                let close_commands = commands.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    dismiss_welcome(
                        show,
                        presentation,
                        opened_revision,
                        &close_handled,
                        close_commands.as_ref(),
                        || cx.refresh_windows(),
                    );
                    true
                });
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    cx.observe_window_appearance(window, |welcome: &mut Welcome, _, cx| {
                        welcome.mica.invalidate();
                        cx.notify();
                    })
                    .detach();
                    // Covers app shutdown and any close path where the window is dropped
                    // directly. Never sends navigation commands here.
                    cx.on_release(move |_, _| {
                        if show
                            && presentation.ask
                            && !presentation.preview
                            && crate::analytics::needs_choice()
                            && crate::analytics::consent_revision() == opened_revision
                            && let Err(error) = crate::analytics::set_enabled(false)
                        {
                            crate::tray::show_error(&error.to_string());
                        }
                        if presentation.packaged
                            && presentation.onboarding
                            && let Err(error) = crate::package::mark_welcome_seen()
                        {
                            eprintln!("Could not save DisplayRig welcome state: {error}");
                        }
                    })
                    .detach();
                    Welcome {
                        privacy: cx.focus_handle().tab_stop(true),
                        focus,
                        choice,
                        mica: MicaChrome::default(),
                        presentation,
                        opened_revision,
                        share_diagnostics: true,
                        show,
                        handled,
                        commands,
                    }
                })
            },
        )
        .await?;
    Ok(handle.into())
}

fn dismiss_welcome(
    show: bool,
    presentation: Presentation,
    opened_revision: u64,
    handled: &Cell<bool>,
    commands: Option<&async_channel::Sender<Command>>,
    on_consent_updated: impl FnOnce(),
) {
    if handled.replace(true) || !show || presentation.preview {
        return;
    }
    if presentation.ask
        && crate::analytics::needs_choice()
        && crate::analytics::consent_revision() == opened_revision
    {
        if let Err(error) = crate::analytics::set_enabled(false) {
            crate::tray::show_error(&error.to_string());
        } else {
            on_consent_updated();
        }
    }
    if presentation.onboarding
        && let Some(commands) = commands
        && commands.try_send(Command::OpenOnboarding).is_err()
    {
        crate::tray::show_error(tr!("could_not_open_displayrig"));
    }
}

struct Welcome {
    privacy: FocusHandle,
    focus: FocusHandle,
    choice: ThemeChoice,
    mica: MicaChrome,
    presentation: Presentation,
    opened_revision: u64,
    share_diagnostics: bool,
    show: bool,
    handled: Rc<Cell<bool>>,
    commands: Option<async_channel::Sender<Command>>,
}

impl Welcome {
    fn finish(&self, allow: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        if self.handled.get() {
            return;
        }
        if let Some(on) = allow
            && (self.presentation.preview
                || (crate::analytics::needs_choice()
                    && crate::analytics::consent_revision() == self.opened_revision))
        {
            if let Err(error) = crate::analytics::set_enabled(on) {
                crate::tray::show_error(&error.to_string());
                return;
            }
            cx.refresh_windows();
        }
        if self.presentation.onboarding {
            crate::analytics::capture(
                "welcome_acknowledged",
                [("packaged", self.presentation.packaged.into())],
            );
            if let Some(commands) = &self.commands
                && commands.try_send(Command::OpenOnboarding).is_err()
            {
                crate::tray::show_error(tr!("could_not_open_displayrig"));
                return;
            }
        }
        self.handled.set(true);
        window.remove_window();
    }

    fn dismiss(&self, window: &mut Window, cx: &mut Context<Self>) {
        dismiss_welcome(
            self.show,
            self.presentation,
            self.opened_revision,
            &self.handled,
            self.commands.as_ref(),
            || cx.refresh_windows(),
        );
        window.remove_window();
    }
}

impl Render for Welcome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::for_window(window, self.choice);
        let theme = theme.with_mica(self.mica.sync(window, theme.light));
        let onboarding = self.presentation.onboarding;
        let ask = self.presentation.ask
            && (self.presentation.preview
                || (crate::analytics::needs_choice()
                    && crate::analytics::consent_revision() == self.opened_revision));
        if !onboarding && self.presentation.ask && !ask {
            window.defer(cx, |window, _| window.remove_window());
        }
        let heading = |text: &'static str| {
            div()
                .font_family("Segoe UI Variable Display")
                .text_size(px(20.))
                .line_height(px(28.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        };
        let description = |text: &'static str| {
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(theme.secondary)
                .child(text)
        };
        let action = |id: &'static str, label: &'static str, allow: Option<bool>| {
            let style = if allow == Some(true) || allow.is_none() {
                ButtonStyle::Accent
            } else {
                ButtonStyle::Standard
            };
            theme
                .styled_button(
                    id,
                    style,
                    true,
                    cx.listener(move |view, _, window, cx| {
                        view.finish(allow, window, cx);
                    }),
                )
                .label(label)
        };
        let privacy_link = || {
            div().flex().child(
                fluent_gpui::HyperlinkButton::new("welcome-privacy", tr!("privacy"))
                    .compact(true)
                    .light_theme(theme.light)
                    .with_accent(theme.accent)
                    .focus(&self.privacy)
                    .on_click(|_, _, cx| cx.open_url(crate::analytics::POLICY)),
            )
        };
        let mut body = div().flex().flex_col().flex_1().gap_3().p_6();
        let mut buttons = div().mt_auto().flex().justify_end().gap_2();
        if onboarding {
            body = body
                .child(heading(tr!("welcome_title")))
                .child(description(tr!("welcome_hint")))
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .items_center()
                        .h(px(116.))
                        .flex_shrink_0()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(theme.stroke)
                        .bg(theme.content_layer)
                        .child(img(TRAY_IMAGE.clone()).w(px(264.)).h(px(109.))),
                )
                .child(
                    theme
                        .muted()
                        .text_center()
                        .child(tr!("welcome_overflow_hint")),
                );
            if ask {
                let checked = if self.share_diagnostics {
                    fluent_gpui::CheckState::Checked
                } else {
                    fluent_gpui::CheckState::Unchecked
                };
                let owner = cx.entity().downgrade();
                body = body.child(
                    div()
                        .mt_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            fluent_gpui::CheckBox::new(
                                "welcome-share-diagnostics",
                                tr!("consent_checkbox"),
                            )
                            .state(checked)
                            .light_theme(theme.light)
                            .with_accent(theme.accent)
                            .on_state_changed(move |state, _, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    view.share_diagnostics =
                                        state == fluent_gpui::CheckState::Checked;
                                    cx.notify();
                                });
                            }),
                        )
                        .child(div().pl(px(28.)).child(privacy_link())),
                );
                buttons = buttons.child(
                    theme
                        .styled_button(
                            "welcome-open",
                            ButtonStyle::Accent,
                            true,
                            cx.listener(move |view, _, window, cx| {
                                view.finish(Some(view.share_diagnostics), window, cx);
                            }),
                        )
                        .label(tr!("open_displayrig")),
                );
            } else {
                buttons = buttons.child(action("welcome-ok", tr!("open_displayrig"), None));
            }
        } else if ask {
            body = body
                .child(heading(tr!("improve")))
                .child(description(tr!("consent_hint")))
                .child(description(tr!("consent_default")))
                .child(privacy_link());
            buttons = buttons
                .child(action("decline-diagnostics", tr!("decline"), Some(false)))
                .child(action("allow-diagnostics", tr!("allow"), Some(true)));
        } else {
            buttons = buttons.child(action("welcome-ok", tr!("open_displayrig"), None));
        }
        div()
            .id("welcome")
            .track_focus(&self.focus)
            .on_action(|_: &super::NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &super::PreviousControl, window, cx| window.focus_prev(cx))
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    view.dismiss(window, cx);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.backdrop)
            .text_color(theme.text)
            .font_family(BODY_FONT)
            .child(
                div().h(px(32.)).flex_shrink_0().child(
                    fluent_gpui::TitleBar::new(tr!("brand"))
                        .theme(theme.navigation_theme())
                        .icon(img(APP_ICON.clone()).size(px(16.)))
                        .custom_caption_glyphs(true),
                ),
            )
            .child(body.child(buttons))
    }
}

#[cfg(all(debug_assertions, feature = "visual-tests"))]
pub(super) async fn capture_fixtures(cx: &mut gpui::AsyncApp) {
    for (onboarding, choice, name) in [
        (true, ThemeChoice::Dark, "Welcome"),
        (false, ThemeChoice::Light, "Consent"),
    ] {
        let presentation = Presentation {
            onboarding,
            ask: true,
            packaged: false,
            preview: true,
        };
        let handle = open_window(choice, presentation, None, false, cx)
            .await
            .unwrap();
        cx.update(|cx| {
            handle
                .update(cx, |_, w, cx| {
                    w.resize(size(px(466.), px(presentation.height())));
                    w.draw(cx).clear(cx);
                })
                .unwrap();
        });
        cx.background_executor()
            .timer(std::time::Duration::from_millis(220))
            .await;
        cx.update(|cx| {
            handle
                .update(cx, |_, w, cx| {
                    super::fluent_integration::capture_fixture(w, cx, name, "regular");
                    super::fluent_integration::capture_portuguese(w, cx, name, "regular");
                    w.remove_window();
                })
                .unwrap()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onboarding_dismiss_sends_open_home_once_and_consent_only_stays_silent() {
        let (tx, rx) = async_channel::unbounded();
        let handled = Cell::new(false);
        let onboarding = Presentation {
            onboarding: true,
            ask: false,
            packaged: false,
            preview: false,
        };
        dismiss_welcome(true, onboarding, 0, &handled, Some(&tx), || {});
        // Second dismissal must be idempotent.
        dismiss_welcome(true, onboarding, 0, &handled, Some(&tx), || {});
        assert!(matches!(rx.try_recv(), Ok(Command::OpenOnboarding)));
        assert!(rx.try_recv().is_err());

        // Consent-only dismissal must never open Home.
        let consent_only = Presentation {
            onboarding: false,
            ask: false,
            packaged: false,
            preview: false,
        };
        let handled_consent = Cell::new(false);
        dismiss_welcome(true, consent_only, 0, &handled_consent, Some(&tx), || {});
        assert!(rx.try_recv().is_err());

        // Preview dismissal must have no side effects.
        let preview = Presentation {
            onboarding: true,
            ask: false,
            packaged: false,
            preview: true,
        };
        let handled_preview = Cell::new(false);
        dismiss_welcome(true, preview, 0, &handled_preview, Some(&tx), || {});
        assert!(rx.try_recv().is_err());
    }
}
