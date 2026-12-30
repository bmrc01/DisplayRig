//! Exercise the public controls using GPUI's in-memory test platform.
use crate::{Button, ButtonVariant, CheckBox, CheckState};
use gpui::{
    Context, FocusHandle, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, TestAppContext,
    VisualTestContext, Window, div, point, prelude::*, px,
};

struct Sample {
    variant: ButtonVariant,
    focus: FocusHandle,
    enabled: bool,
    clicks: u32,
    state: CheckState,
}

impl Render for Sample {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let changed = cx.listener(|sample, state: &CheckState, _, cx| {
            sample.state = *state;
            cx.notify();
        });
        div()
            .flex()
            .flex_col()
            .items_start()
            .child(
                Button::new("button", "Apply")
                    .variant(self.variant)
                    .focus(&self.focus)
                    .enabled(self.enabled)
                    .on_click(cx.listener(|sample, _, _, cx| {
                        sample.clicks += 1;
                        cx.notify();
                    })),
            )
            .child(
                CheckBox::new("check", "Select")
                    .three_state(true)
                    .state(self.state)
                    .enabled(self.enabled)
                    .on_state_changed(move |state, w, cx| changed(&state, w, cx)),
            )
    }
}

fn press(cx: &mut VisualTestContext, key: &str) {
    let os = cx.update(|_, cx| cx.platform_info().os);
    let keystroke = Keystroke::parse_with_os(key, os).unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
}

#[test]
fn keyboard_and_pointer_activate_once_and_respect_disabled_state() {
    let mut app = TestAppContext::single();
    let (sample, cx) = app.add_window_view(|_, cx| Sample {
        variant: ButtonVariant::Standard,
        focus: cx.focus_handle(),
        enabled: true,
        clicks: 0,
        state: CheckState::Unchecked,
    });
    let button = point(px(10.), px(15.));
    let check = point(px(10.), px(48.));
    for (index, variant) in [
        ButtonVariant::Standard,
        ButtonVariant::Accent,
        ButtonVariant::Subtle,
    ]
    .into_iter()
    .enumerate()
    {
        sample.update_in(cx, |s, w, cx| {
            s.variant = variant;
            w.focus(&s.focus, cx);
            cx.notify();
        });
        cx.update(|w, cx| w.draw(cx).clear(cx));
        press(cx, "enter");
        press(cx, "space");
        cx.simulate_click(button, Modifiers::none());
        assert_eq!(
            sample.read_with(cx, |s, _| s.clicks),
            (index as u32 + 1) * 3
        );
    }
    cx.simulate_click(check, Modifiers::none());
    assert_eq!(sample.read_with(cx, |s, _| s.state), CheckState::Checked);
    press(cx, "space");
    assert_eq!(
        sample.read_with(cx, |s, _| s.state),
        CheckState::Indeterminate
    );
    press(cx, "enter");
    assert_eq!(sample.read_with(cx, |s, _| s.state), CheckState::Unchecked);
    sample.update(cx, |s, cx| {
        s.enabled = false;
        cx.notify();
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.simulate_click(button, Modifiers::none());
    cx.simulate_click(check, Modifiers::none());
    press(cx, "space");
    assert_eq!(
        sample.read_with(cx, |s, _| (s.clicks, s.state)),
        (9, CheckState::Unchecked)
    );
}

struct MenuSample {
    invoked: Vec<usize>,
    dropdown_invoked: Vec<usize>,
}

impl Render for MenuSample {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let on_menu = cx.listener(|sample, id: &usize, _, cx| {
            sample.invoked.push(*id);
            cx.notify();
        });
        let on_dropdown = cx.listener(|sample, id: &usize, _, cx| {
            sample.dropdown_invoked.push(*id);
            cx.notify();
        });
        div()
            .size_full()
            .p(px(160.))
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(
                crate::MenuFlyout::new(
                    "test-menu",
                    "Options",
                    [
                        crate::MenuFlyoutItem::new(10, "First"),
                        crate::MenuFlyoutItem::Separator,
                        crate::MenuFlyoutItem::toggle(11, "Toggle", true),
                        crate::MenuFlyoutItem::new(12, "Disabled").disabled(),
                        crate::MenuFlyoutItem::radio(13, "Radio", true),
                        crate::MenuFlyoutItem::sub_menu(
                            "Profiles",
                            [
                                crate::MenuFlyoutItem::radio(14, "Desk", true),
                                crate::MenuFlyoutItem::radio(15, "Couch", false),
                            ],
                        ),
                    ],
                    move |id, w, cx| on_menu(&id, w, cx),
                )
                .native_acrylic(false),
            )
            .child(
                crate::DropDownButton::new(
                    "test-dropdown",
                    "Email",
                    [
                        crate::MenuFlyoutItem::new(20, "Send"),
                        crate::MenuFlyoutItem::new(21, "Reply"),
                    ],
                    move |id, w, cx| on_dropdown(&id, w, cx),
                )
                .native_acrylic(false),
            )
    }
}

#[test]
fn menu_flyout_and_dropdown_button_open_navigate_and_invoke_commands() {
    let mut app = TestAppContext::single();
    app.update(|cx| cx.set_reduce_motion(true));
    let (sample, cx) = app.add_window_view(|_, _| MenuSample {
        invoked: Vec::new(),
        dropdown_invoked: Vec::new(),
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));

    // Click the standalone MenuFlyout trigger button, navigate with keyboard, invoke Toggle (11).
    let menu_btn = point(px(176.), px(176.));
    cx.simulate_click(menu_btn, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    press(cx, "down");
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(sample.read_with(cx, |s, _| s.invoked.clone()), vec![11]);

    // Click the DropDownButton, navigate down to Reply (21), and invoke.
    let dropdown_btn = point(px(176.), px(232.));
    cx.simulate_click(dropdown_btn, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    press(cx, "down");
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(
        sample.read_with(cx, |s, _| s.dropdown_invoked.clone()),
        vec![21]
    );

    // Reopen DropDownButton and dismiss with Escape without invoking.
    cx.simulate_click(dropdown_btn, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    press(cx, "escape");
    assert_eq!(
        sample.read_with(cx, |s, _| s.dropdown_invoked.clone()),
        vec![21]
    );

    // Reopen MenuFlyout, navigate to cascading "Profiles" submenu, enter with Right,
    // step down to "Couch" (15), back out with Left, re-enter with Enter, and invoke 15.
    cx.simulate_click(menu_btn, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    press(cx, "end"); // "Profiles" submenu
    press(cx, "right"); // opens submenu on "Desk" (14)
    press(cx, "down"); // moves to "Couch" (15)
    press(cx, "left"); // closes submenu, stays on "Profiles"
    press(cx, "enter"); // reopens submenu on "Desk" (14)
    press(cx, "down"); // moves to "Couch" (15)
    press(cx, "enter"); // invokes 15 and closes cascade
    assert_eq!(sample.read_with(cx, |s, _| s.invoked.clone()), vec![11, 15]);
}

struct OverlaySample {
    anchor: crate::FlyoutAnchor,
    anchor_mounted: bool,
    link_focus: FocusHandle,
    flyout_focus: FocusHandle,
    link_clicks: u32,
    link_enabled: bool,
    flyout_open: bool,
    tip_open: bool,
    tip_preserve_focus: bool,
    dismisses: Vec<crate::DismissReason>,
    tip_actions: u32,
}

impl Render for OverlaySample {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let owner_flyout = cx.entity().downgrade();
        let owner_tip = cx.entity().downgrade();
        let owner_action = cx.entity().downgrade();
        div()
            .size_full()
            .p(px(80.))
            .flex()
            .flex_col()
            .items_start()
            .gap_4()
            .when(self.anchor_mounted, |el| {
                el.child(
                    div()
                        .relative()
                        .child(
                            crate::HyperlinkButton::new("sample-link", "Learn more")
                                .focus(&self.link_focus)
                                .enabled(self.link_enabled)
                                .on_click(cx.listener(|sample, _, _, cx| {
                                    sample.link_clicks += 1;
                                    cx.notify();
                                })),
                        )
                        .child(self.anchor.measure()),
                )
            })
            .child(
                crate::Flyout::new(
                    "sample-flyout",
                    div().child(
                        Button::new("flyout-inner", "Cancel").focus(&self.flyout_focus),
                    ),
                )
                .anchor(&self.anchor)
                .open(self.flyout_open)
                .initial_focus(&self.flyout_focus)
                .on_dismiss(move |reason, _, cx| {
                    let _ = owner_flyout.update(cx, |sample, cx| {
                        sample.flyout_open = false;
                        sample.dismisses.push(reason);
                        cx.notify();
                    });
                }),
            )
            .child(
                crate::TeachingTip::new("sample-tip")
                    .target(&self.anchor)
                    .title("Profile saved")
                    .subtitle("Right-click the tray icon.")
                    .open(self.tip_open)
                    .light_dismiss(true)
                    .preserve_focus(self.tip_preserve_focus)
                    .action_button("Next", move |_, _, cx| {
                        let _ = owner_action.update(cx, |sample, cx| {
                            sample.tip_actions += 1;
                            cx.notify();
                        });
                    })
                    .on_dismiss(move |reason, _, cx| {
                        let _ = owner_tip.update(cx, |sample, cx| {
                            sample.tip_open = false;
                            sample.dismisses.push(reason);
                            cx.notify();
                        });
                    }),
            )
    }
}

#[test]
fn hyperlink_button_flyout_and_teaching_tip_handle_keyboard_focus_and_dismissal() {
    let mut app = TestAppContext::single();
    app.update(|cx| cx.set_reduce_motion(true));
    let (sample, cx) = app.add_window_view(|_, cx| OverlaySample {
        anchor: crate::FlyoutAnchor::new(),
        anchor_mounted: true,
        link_focus: cx.focus_handle(),
        flyout_focus: cx.focus_handle(),
        link_clicks: 0,
        link_enabled: true,
        flyout_open: false,
        tip_open: false,
        tip_preserve_focus: true,
        dismisses: Vec::new(),
        tip_actions: 0,
    });
    sample.update_in(cx, |s, w, cx| {
        w.focus(&s.link_focus, cx);
        cx.notify();
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));

    // HyperlinkButton activates once each for Enter, Space, and pointer click.
    press(cx, "enter");
    press(cx, "space");
    let link_pos = cx.update(|w, cx| {
        let bounds = sample
            .read(cx)
            .anchor
            .bounds_in(w)
            .expect("anchor measured");
        bounds.center()
    });
    cx.simulate_click(link_pos, Modifiers::none());
    assert_eq!(sample.read_with(cx, |s, _| s.link_clicks), 3);

    // Disabled HyperlinkButton ignores input.
    sample.update(cx, |s, cx| {
        s.link_enabled = false;
        cx.notify();
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.simulate_click(link_pos, Modifiers::none());
    assert_eq!(sample.read_with(cx, |s, _| s.link_clicks), 3);

    // Re-enable link, focus it, open Flyout: focuses inner control and restores focus on Escape.
    sample.update_in(cx, |s, w, cx| {
        s.link_enabled = true;
        w.focus(&s.link_focus, cx);
        s.flyout_open = true;
        cx.notify();
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(cx.update(|w, cx| sample.read(cx).flyout_focus.is_focused(w)));

    press(cx, "escape");
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.run_until_parked();
    assert!(!sample.read_with(cx, |s, _| s.flyout_open));
    assert_eq!(
        sample.read_with(cx, |s, _| s.dismisses.clone()),
        vec![crate::DismissReason::Escape]
    );
    assert!(cx.update(|w, cx| sample.read(cx).link_focus.is_focused(w)));

    // Open Flyout again and click outside: light-dismisses cleanly.
    sample.update(cx, |s, cx| {
        s.flyout_open = true;
        cx.notify();
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.simulate_click(point(px(10.), px(10.)), Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.run_until_parked();
    assert!(!sample.read_with(cx, |s, _| s.flyout_open));
    assert_eq!(
        sample.read_with(cx, |s, _| s.dismisses.last().copied()),
        Some(crate::DismissReason::LightDismiss)
    );

    // Automatic TeachingTip with preserve_focus keeps focus on the page link.
    sample.update_in(cx, |s, w, cx| {
        w.focus(&s.link_focus, cx);
        s.tip_preserve_focus = true;
        s.tip_open = true;
        cx.notify();
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(cx.update(|w, cx| sample.read(cx).link_focus.is_focused(w)));

    // Clicking outside light-dismisses the TeachingTip.
    cx.simulate_click(point(px(10.), px(10.)), Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.run_until_parked();
    assert!(!sample.read_with(cx, |s, _| s.tip_open));
    assert_eq!(
        sample.read_with(cx, |s, _| s.dismisses.last().copied()),
        Some(crate::DismissReason::LightDismiss)
    );

    // Unmounting the Flyout's anchor emits TargetLost and dismisses the Flyout.
    sample.update(cx, |s, cx| {
        s.flyout_open = true;
        cx.notify();
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.run_until_parked();
    sample.update(cx, |s, cx| {
        s.anchor_mounted = false;
        cx.notify();
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.run_until_parked();
    assert!(!sample.read_with(cx, |s, _| s.flyout_open));
    assert_eq!(
        sample.read_with(cx, |s, _| s.dismisses.last().copied()),
        Some(crate::DismissReason::TargetLost)
    );
}
