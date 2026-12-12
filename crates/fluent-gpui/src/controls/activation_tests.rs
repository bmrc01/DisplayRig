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
