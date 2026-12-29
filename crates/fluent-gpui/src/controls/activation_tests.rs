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
