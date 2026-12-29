use crate::app::{BrightnessTarget, DisplayPanel, Theme};
use crate::displays::Display;
use gpui::{Context, Div, ElementId, ScrollDelta, div, prelude::*, px};

impl DisplayPanel {
    pub(in crate::app) fn brightness_control(
        &self,
        display: &Display,
        level: u32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        self.level_control(
            BrightnessTarget::Hardware(display.id.clone()),
            tr!("monitor_brightness", name = display.name),
            level,
            theme,
            cx,
        )
    }

    pub(in crate::app) fn level_control(
        &self,
        id: BrightnessTarget,
        label: String,
        level: u32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let (slider, shown) = self.brightness_slider(id, label, level, theme, cx);
        div()
            .flex()
            .flex_1()
            .items_center()
            .gap_3()
            .child(slider)
            .child(
                theme
                    .muted()
                    .w(px(36.))
                    .text_right()
                    .child(tr!("percentage", value = shown)),
            )
    }

    fn brightness_slider(
        &self,
        id: BrightnessTarget,
        label: String,
        level: u32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> (Div, u32) {
        let shown = self.brightness_level(&id).unwrap_or(level);
        let enabled = !self.busy && !self.switching;
        let weak = cx.entity().downgrade();
        let drag_owner = weak.clone();
        let slider_id = match &id {
            BrightnessTarget::Hardware(monitor) => (ElementId::from(monitor.clone()), "slider"),
            BrightnessTarget::Sdr(monitor) => (ElementId::from(monitor.clone()), "sdr-slider"),
        };
        let preview_owner = weak.clone();
        let preview_id = id.clone();
        let drag_id = id.clone();
        let wheel_id = id.clone();
        let slider = fluent_gpui::Slider::new(slider_id, label)
            .value(shown as f32)
            .keyboard_step(5.)
            .fill_width()
            .enabled(enabled)
            .light_theme(theme.light)
            .with_accent(theme.accent)
            .on_changed(move |value, _, cx| {
                let _ = weak.update(cx, |panel, cx| {
                    panel.brightness(&id, value.round() as u32, cx)
                });
            })
            .on_drag_value(move |value, _, cx| {
                let _ = preview_owner.update(cx, |panel, cx| {
                    panel.preview_brightness(&preview_id, value.round() as u32, cx)
                });
            })
            .on_drag_changed(move |dragging, window, cx| {
                let _ = drag_owner.update(cx, |panel, cx| {
                    let owner = (window.window_handle().window_id(), drag_id.clone());
                    if dragging {
                        panel.brightness_drag = Some(owner);
                    } else if panel.brightness_drag.as_ref() == Some(&owner) {
                        panel.brightness_drag = None;
                        panel.commit_brightness(&drag_id, cx);
                    }
                });
            });
        let track = div().min_w_0().flex_1().child(slider).when(enabled, |el| {
            el.on_scroll(cx.listener(move |panel, event: &gpui::ScrollEvent, _, cx| {
                let steps = match event.delta {
                    ScrollDelta::Lines(delta) if delta.y != 0. => delta.y.signum() as i32 * 5,
                    ScrollDelta::Pixels(delta) if delta.y != px(0.) => {
                        let pixels = delta.y.as_f32();
                        pixels.signum() as i32 * (pixels.abs() / 8.).round().max(1.) as i32
                    }
                    _ => return,
                };
                cx.stop_propagation();
                panel.step_brightness(&wheel_id, steps, cx);
            }))
        });
        (track, shown)
    }
}
