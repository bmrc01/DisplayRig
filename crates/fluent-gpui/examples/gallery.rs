use std::time::{Duration, Instant};

use fluent_gpui::{
    Button, ButtonTheme, ButtonVariant, ComboBox, ComboBoxItem, ComboBoxTheme, NavigationFrame,
    NavigationTheme, NavigationView, NavigationViewEntry, NavigationViewItem, PaneDisplayMode,
    TitleBar,
};
use fluent_gpui::{CheckBox, CheckState, ScrollViewer};
use fluent_gpui::{
    ContentDialog, DialogAction, Expander, FluentTooltip, InfoBar, InfoSeverity, ListView,
    MenuFlyout, MenuFlyoutItem, ProgressBar, SettingsCard, SettingsContentAlignment,
    SettingsExpander, Slider, ToggleSwitch, RadioButtons,
};
use fluent_gpui::{
    MaterialTokens, NavigationPaneState, SystemMaterial, TextBox, bind_text_box_keys,
};
use fluent_gpui::{
    NavigationViewItemHeader, NavigationViewItemSeparator, NavigationViewItemSeparatorOrientation,
};
use gpui::{
    App, Bounds, Context, Div, Font, FontFallbacks, Transformation, Window, WindowBounds,
    WindowOptions, div, font, prelude::*, px, radians, size, svg,
};

fn combo_box_theme(light: bool) -> ComboBoxTheme {
    let theme = if light {
        ComboBoxTheme::light()
    } else {
        ComboBoxTheme::dark()
    };
    #[cfg(target_os = "windows")]
    {
        use std::sync::OnceLock;
        use windows::UI::ViewManagement::{UIColorType, UISettings};
        static ACCENTS: OnceLock<(Option<gpui::Rgba>, Option<gpui::Rgba>)> = OnceLock::new();
        let accents = ACCENTS.get_or_init(|| {
            let settings = UISettings::new().ok();
            let color = |kind| {
                settings
                    .as_ref()
                    .and_then(|settings| settings.GetColorValue(kind).ok())
                    .map(|value| gpui::rgb(u32::from_be_bytes([0, value.R, value.G, value.B])))
            };
            (
                color(UIColorType::AccentDark1),
                color(UIColorType::AccentLight2),
            )
        });
        if let Some(accent) = if light { accents.0 } else { accents.1 } {
            return theme.with_accent(accent);
        }
    }
    theme
}

fn text_selection_accent() -> gpui::Rgba {
    #[cfg(windows)]
    {
        use std::sync::OnceLock;
        use windows::UI::ViewManagement::{UIColorType, UISettings};
        static ACCENT: OnceLock<Option<gpui::Rgba>> = OnceLock::new();
        if let Some(color) = *ACCENT.get_or_init(|| {
            let color = UISettings::new()
                .ok()?
                .GetColorValue(UIColorType::Accent)
                .ok()?;
            Some(gpui::rgb(u32::from_be_bytes([
                0, color.R, color.G, color.B,
            ])))
        }) {
            return color;
        }
    }
    gpui::rgb(0x0078d4)
}

fn microsoft_icon(glyph: &'static str) -> Div {
    let icon_font = Font {
        fallbacks: Some(FontFallbacks::from_fonts(vec!["Segoe MDL2 Assets".into()])),
        ..font("Segoe Fluent Icons")
    };
    div()
        .font(icon_font)
        .text_size(px(16.))
        .w(px(20.))
        .flex()
        .justify_center()
        .items_center()
        .child(glyph)
}

fn settings_icon(angle: f32, theme: NavigationTheme) -> impl IntoElement {
    svg()
        .data(include_bytes!("assets/fluent-settings-16.svg"))
        .size(px(16.))
        .text_color(theme.text)
        .with_transformation(Transformation::rotate(radians(angle.to_radians())))
}

// WinUI's PressedToNormal and PressedToPointerOver play the ~650 ms
// segment from -20 to 360 degrees with cubic-bezier(0,0,0,1).
fn settings_angle(progress: f32) -> f32 {
    if progress >= 1. {
        return 0.;
    }
    let t = progress.clamp(0., 1.).cbrt();
    -20. + 380. * (3. * t * t - 2. * t * t * t)
}

#[path = "gallery/catalog.rs"]
mod catalog;

use catalog::{CATEGORIES, Page};

struct Gallery {
    page: Page,
    previous_page: Option<Page>,
    history: Vec<Page>,
    expanded_categories: std::collections::HashSet<usize>,
    gear_started: Option<Instant>,
    pane: NavigationPaneState,
    light: bool,
    material: SystemMaterial,
    native_material: bool,
    button_clicks: u32,
    two_state: CheckState,
    tri_state: CheckState,
    disable_checks: bool,
    disable_buttons: bool,
    radio_choice: usize,
    gallery_toggle: bool,
    gallery_value: f32,
    gallery_expanded: bool,
    gallery_dialog: bool,
    selected_collection: usize,
    text_boxes: [gpui::Entity<TextBox>; 3],
    demo_command: gpui::SharedString,
    zoom_step: u8,
    scroll_choice: usize,
    scroll_group_open: bool,
    scroll_compact: bool,
    scroll_top: bool,
    header_expanded: bool,
}

impl Gallery {
    fn navigate(&mut self, page: Page, cx: &mut Context<Self>) {
        if page == Page::Settings && !cx.reduce_motion() {
            self.gear_started = Some(Instant::now());
        }
        if self.page != page {
            self.history.push(self.page);
            self.previous_page = Some(self.page);
            self.page = page;
        }
        cx.notify();
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        self.pane
            .update_size(f32::from(size.width), f32::from(size.height));
        let mut gear_angle = 0.;
        if let Some(started) = self.gear_started {
            let progress =
                started.elapsed().as_secs_f32() / Duration::from_millis(650).as_secs_f32();
            if progress < 1. && !cx.reduce_motion() {
                gear_angle = settings_angle(progress);
                window.request_animation_frame();
            } else {
                self.gear_started = None;
            }
        }
        let button_theme = if self.light {
            ButtonTheme::light()
        } else {
            ButtonTheme::dark()
        };
        let button_theme = button_theme.with_accent(combo_box_theme(self.light).accent);
        let text_accent = combo_box_theme(self.light).accent;
        for field in &self.text_boxes {
            field.update(cx, |field, cx| {
                field.set_theme(self.light, text_accent, text_selection_accent(), cx)
            });
        }
        let make_page = |page: Page| {
            let title = page.title();
            let card_focus = if self.light {
                gpui::rgb(0x202020)
            } else {
                gpui::rgb(0xffffff)
            };
            let card_fill = gpui::rgba(if self.light { 0xffffffb3 } else { 0xffffff0f });
            let card_hover = gpui::rgba(if self.light { 0xffffffe6 } else { 0xffffff16 });
            let card_stroke = gpui::rgba(if self.light { 0x00000014 } else { 0xffffff16 });
            let catalog = |el: gpui::Stateful<Div>, items: Vec<Page>| {
                el.child(div().flex().flex_none().flex_col().gap(px(4.)).children(
                    items.into_iter().map(|target| {
                        div()
                            .id(gpui::SharedString::from(format!(
                                "catalog-{}",
                                target.title()
                            )))
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .min_h(px(58.))
                            .px(px(14.))
                            .py(px(6.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(card_stroke)
                            .bg(card_fill)
                            .hover(move |el| el.bg(card_hover))
                            .focusable()
                            .tab_stop(true)
                            .focus_visible(move |el| el.border_color(card_focus))
                            .on_click(cx.listener(move |view, _: &gpui::ClickEvent, _, cx| {
                                view.navigate(target, cx)
                            }))
                            .child(microsoft_icon(target.icon()))
                            .child(
                                div().flex_1().min_w_0().child(target.title()).child(
                                    div()
                                        .text_size(px(12.))
                                        .opacity(0.72)
                                        .child(target.description()),
                                ),
                            )
                            .child(microsoft_icon("\u{e76c}"))
                    }),
                ))
            };
            div()
                .id(gpui::SharedString::from(format!("gallery-content-{title}")))
                .relative()
                .size_full()
                .when(page != Page::ContentDialog, |el| el.overflow_y_scroll())
                .px(px(36.))
                .pt(px(24.))
                .pb(px(36.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(32.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(div().flex_none().opacity(0.78).child(page.description()))
                .when(page == Page::Home, |el| {
                    el.child(
                        Button::new("browse-all-controls", "Browse all controls")
                            .theme(button_theme)
                            .on_click(cx.listener(|view, _: &gpui::ClickEvent, _, cx| {
                                view.navigate(Page::All, cx)
                            })),
                    )
                })
                .when(page == Page::All, |el| catalog(el, catalog::all_controls()))
                .when_some(page.category_index(), |el, index| {
                    catalog(el, CATEGORIES[index].items.to_vec())
                })
                .when(page == Page::NavigationView, |el| {
                    el.child(
                        div()
                            .mt(px(12.))
                            .text_size(px(18.))
                            .child("NavigationViewItemSeparator"),
                    )
                    .child(
                        div()
                            .w(px(240.))
                            .child("Side pane")
                            .child(NavigationViewItemSeparator::new().light_theme(self.light))
                            .child("Second group"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child("Top navigation")
                            .child(
                                NavigationViewItemSeparator::new()
                                    .light_theme(self.light)
                                    .orientation(NavigationViewItemSeparatorOrientation::Vertical),
                            )
                            .child("Second group"),
                    )
                })
                .when(page == Page::NavigationView, |el| {
                    el.child(
                        Button::new("toggle-header", "Toggle navigation header")
                            .theme(button_theme)
                            .on_click(cx.listener(|view, _: &gpui::ClickEvent, _, cx| {
                                view.header_expanded = !view.header_expanded;
                                cx.notify();
                            })),
                    )
                    .child(
                        NavigationViewItemHeader::new("examples-header", "Controls")
                            .expanded(self.header_expanded)
                            .light_theme(self.light),
                    )
                })
                .when(page == Page::ScrollViewer, |el| {
                    let border = gpui::rgba(if self.light { 0x00000020 } else { 0xffffff20 });
                    let row_bg = gpui::rgba(if self.light { 0x00000006 } else { 0xffffff08 });
                    el.child(
                        div()
                            .flex_none()
                            .border_1()
                            .border_color(border)
                            .rounded(px(8.))
                            .child(
                                ScrollViewer::new(
                                    "long-scroll-sample",
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.))
                                        .p(px(12.))
                                        .pr(px(20.))
                                        .children((1..=28).map(|i| {
                                            div()
                                                .px(px(12.))
                                                .py(px(9.))
                                                .rounded(px(4.))
                                                .bg(row_bg)
                                                .child(format!("Row {i:02}"))
                                        })),
                                )
                                .label("Scrollable sample rows")
                                .height(px(244.))
                                .light_theme(self.light),
                            ),
                    )
                    .child("Focus the viewport for Up, Down, Page Up, Page Down, Home, or End.")
                    .child(
                        div()
                            .flex_none()
                            .border_1()
                            .border_color(border)
                            .rounded(px(8.))
                            .child(
                                ScrollViewer::new(
                                    "short-scroll-sample",
                                    div().p(px(12.)).child("Short content has no scrollbar."),
                                )
                                .label("Sample without overflow")
                                .height(px(56.))
                                .light_theme(self.light),
                            ),
                    )
                })
                .when(page == Page::ScrollView, |el| {
                    let theme = if self.light {
                        NavigationTheme::light()
                    } else {
                        NavigationTheme::dark()
                    };
                    let select = cx.listener(|view, selected: &usize, _, cx| {
                        view.scroll_choice = *selected;
                        cx.notify();
                    });
                    el.child(
                        div().h(px(280.)).w_full().child(
                            NavigationView::new(
                                "scrolling-demo",
                                div()
                                    .p(px(16.))
                                    .child(format!("Selected entry: {}", self.scroll_choice + 1)),
                            )
                            .theme(theme)
                            .display_mode(if self.scroll_top {
                                PaneDisplayMode::Top
                            } else if self.scroll_compact {
                                PaneDisplayMode::LeftCompact
                            } else {
                                PaneDisplayMode::Left
                            })
                            .is_pane_toggle_button_visible(false)
                            .fluent_item_colors(self.light)
                            .menu_items(if self.scroll_top {
                                (0..12)
                                    .map(|i| {
                                        NavigationViewItem::new(i, format!("Section {}", i + 1))
                                    })
                                    .collect::<Vec<_>>()
                            } else {
                                vec![
                                    NavigationViewItem::new(30, "Menu group")
                                        .icon(microsoft_icon("\u{e8b7}"))
                                        .children((0..20).map(|i| {
                                            NavigationViewItem::new(i, format!("Menu {}", i + 1))
                                        }))
                                        .expanded(self.scroll_group_open),
                                ]
                            })
                            .on_item_expansion_changed({
                                let toggle = cx.listener(|view, expanded: &bool, _, cx| {
                                    view.scroll_group_open = *expanded;
                                    cx.notify();
                                });
                                move |_, expanded, window, cx| toggle(&expanded, window, cx)
                            })
                            .footer_menu_items(
                                (20..if self.scroll_top { 21 } else { 30 }).map(|i| {
                                    NavigationViewItem::new(i, format!("Footer {}", i - 19))
                                }),
                            )
                            .selected(Some(self.scroll_choice))
                            .on_item_invoked(move |item, window, cx| select(&item, window, cx)),
                        ),
                    )
                })
                .when(page == Page::ScrollView, |el| {
                    el.child(
                        Button::new(
                            "toggle-compact-demo",
                            if self.scroll_compact {
                                "Use expanded pane"
                            } else {
                                "Use compact pane"
                            },
                        )
                        .theme(button_theme)
                        .on_click(cx.listener(
                            |view, _: &gpui::ClickEvent, _, cx| {
                                view.scroll_compact = !view.scroll_compact;
                                cx.notify();
                            },
                        )),
                    )
                })
                .when(page == Page::ScrollView, |el| {
                    el.child(
                        Button::new(
                            "toggle-top-demo",
                            if self.scroll_top {
                                "Use side navigation"
                            } else {
                                "Use top navigation"
                            },
                        )
                        .theme(button_theme)
                        .on_click(cx.listener(
                            |view, _: &gpui::ClickEvent, _, cx| {
                                view.scroll_top = !view.scroll_top;
                                view.scroll_choice = 0;
                                cx.notify();
                            },
                        )),
                    )
                })
                .when(page == Page::CheckBox, |el| {
                    let accent = combo_box_theme(self.light).accent;
                    let changed = cx.listener(|view, state: &CheckState, _, cx| {
                        view.tri_state = *state;
                        cx.notify();
                    });
                    let binary = cx.listener(|view, state: &CheckState, _, cx| {
                        view.two_state = *state;
                        cx.notify();
                    });
                    let disable = cx.listener(|view, value: &bool, _, cx| {
                        view.disable_checks = *value;
                        cx.notify();
                    });
                    el.child(
                        CheckBox::new("two-state-checkbox", "Two states")
                            .state(self.two_state)
                            .enabled(!self.disable_checks)
                            .light_theme(self.light)
                            .with_accent(accent)
                            .on_state_changed(move |state, w, cx| binary(&state, w, cx)),
                    )
                    .child(
                        CheckBox::new("tri-state-checkbox", "Cycle all three states")
                            .three_state(true)
                            .state(self.tri_state)
                            .enabled(!self.disable_checks)
                            .light_theme(self.light)
                            .with_accent(accent)
                            .on_state_changed(move |state, window, cx| changed(&state, window, cx)),
                    )
                    .child(format!("Current state: {:?}", self.tri_state))
                    .child(
                        ToggleSwitch::new("disable-checks", "Disable checkboxes")
                            .light_theme(self.light)
                            .with_accent(accent)
                            .on(self.disable_checks)
                            .on_changed(move |value, w, cx| disable(&value, w, cx)),
                    )
                })
                .when(page == Page::RadioButton, |el| {
                    let changed = cx.listener(|view, index: &usize, _, cx| { view.radio_choice = *index; cx.notify(); });
                    el.child(div().text_size(px(14.)).text_color(if self.light { gpui::rgb(0x000000) } else { gpui::rgb(0xffffff) }).child("Options:"))
                    .child(RadioButtons::new("view-radio-group", "Options", ["Option 1", "Option 2", "Option 3"])
                        .selected(self.radio_choice).light_theme(self.light).with_accent(text_accent)
                        .on_selection_changed(move |index, window, cx| changed(&index, window, cx)))
                })
                .when(page == Page::ToggleSwitch, |el| {
                    let accent = combo_box_theme(self.light).accent;
                    let light = self.light;
                    let on_toggle = cx.listener(|view, value: &bool, _, cx| {
                        view.gallery_toggle = *value;
                        cx.notify();
                    });
                    el.child(
                        ToggleSwitch::new("demo-switch", "Show previews")
                            .on(self.gallery_toggle)
                            .light_theme(light)
                            .with_accent(accent)
                            .on_changed(move |value, window, cx| on_toggle(&value, window, cx)),
                    )
                    .child(
                        ToggleSwitch::new("demo-switch-disabled", "Disabled")
                            .on(true)
                            .enabled(false)
                            .light_theme(light)
                            .with_accent(accent),
                    )
                })
                .when(page == Page::Slider, |el| {
                    let accent = combo_box_theme(self.light).accent;
                    let light = self.light;
                    let on_slider = cx.listener(|view, value: &f32, _, cx| {
                        view.gallery_value = *value;
                        cx.notify();
                    });
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .child(
                                Slider::new("demo-slider", "Example value")
                                    .range(0., 100., 5.)
                                    .value(self.gallery_value)
                                    .light_theme(light)
                                    .with_accent(accent)
                                    .on_changed(move |value, window, cx| {
                                        on_slider(&value, window, cx)
                                    }),
                            )
                            .child(format!("{:.0}%", self.gallery_value)),
                    )
                })
                .when(page == Page::Expander, |el| {
                    let light = self.light;
                    let on_expand = cx.listener(|view, expanded: &bool, _, cx| {
                        view.gallery_expanded = *expanded;
                        cx.notify();
                    });
                    el.child(
                        Expander::new(
                            "demo-expander",
                            "Advanced view options",
                            div().child("Choose how items appear in the list."),
                        )
                        .expanded(self.gallery_expanded)
                        .light_theme(light)
                        .on_changed(move |expanded, window, cx| on_expand(&expanded, window, cx)),
                    )
                })
                .when(page == Page::SettingsCard, |el| {
                    let light = self.light;
                    let changed = cx.listener(|view, on: &bool, _, cx| {
                        view.gallery_toggle = *on;
                        cx.notify();
                    });
                    let open = cx.listener(|view, _: &gpui::ClickEvent, _, cx| {
                        view.navigate(Page::SettingsExpander, cx);
                    });
                    el.child(div().flex().flex_col().gap(px(4.))
                        .child(SettingsCard::new("wct-card-action", "Show previews")
                            .description("Show a preview beside each item.")
                            .header_icon(microsoft_icon("\u{e7e8}"))
                            .light_theme(light)
                            .content(ToggleSwitch::new("wct-card-switch", "Show previews")
                                .state_labels("Off", "On").light_theme(light).on(self.gallery_toggle)
                                .on_changed(move |on,w,cx| changed(&on,w,cx))))
                        .child(SettingsCard::new("wct-card-click", "Advanced view options")
                            .description("A card with an action on the entire row.")
                            .header_icon(microsoft_icon("\u{e7f4}")).light_theme(light)
                            .action_tooltip("Open view options")
                            .on_click(open))
                        .child(SettingsCard::new("wct-card-disabled", "Disabled navigation")
                            .header_icon(microsoft_icon("\u{e713}")).light_theme(light)
                            .enabled(false).on_click(|_,_,_| {}))
                        .child(SettingsCard::new("wct-card-left", "")
                            .content_alignment(SettingsContentAlignment::Left).light_theme(light)
                            .content("Left-aligned content without a header or icon.")))
                })
                .when(page == Page::SettingsExpander, |el| {
                    let light = self.light;
                    let changed = cx.listener(|view, on: &bool, _, cx| {
                        view.gallery_toggle = *on;
                        cx.notify();
                    });
                    el.child(SettingsExpander::new("wct-expander", "View settings")
                        .description("The header is a settings row. The child rows have their own padding and separator.")
                        .header_icon(microsoft_icon("\u{e7f4}"))
                        .light_theme(light)
                        .content("Advanced")
                        .item(SettingsCard::new("wct-item-toggle", "Remember layout")
                            .content(ToggleSwitch::new("wct-item-switch", "Remember layout")
                                .state_labels("Off", "On").light_theme(light).on(self.gallery_toggle)
                                .on_changed(move |on,w,cx| changed(&on,w,cx))))
                        .item(SettingsCard::new("wct-item-end", "Last used")
                            .content("Favorites")))
                })
                .when(page == Page::ToolTip, |el| {
                    let light = self.light;
                    el.child(
                        div()
                            .id("tooltip-preview")
                            .child("Hover for a tooltip")
                            .tooltip(move |_, cx| {
                                cx.new(|_| {
                                    FluentTooltip::new(
                                        "A tooltip gives a short hint about a control.",
                                        light,
                                    )
                                })
                                .into()
                            }),
                    )
                })
                .when(page == Page::ProgressBar, |el| {
                    let accent = combo_box_theme(self.light).accent;
                    let light = self.light;
                    el.child(
                        ProgressBar::new(
                            "demo-progress",
                            "Example progress",
                            self.gallery_value,
                        )
                        .light_theme(light)
                        .with_accent(accent),
                    )
                })
                .when(page == Page::InfoBar, |el| {
                    let accent = combo_box_theme(self.light).accent;
                    let light = self.light;
                    el.child(
                        InfoBar::new(
                            "demo-info",
                            "Collection",
                            "The example collection is ready.",
                        )
                        .severity(InfoSeverity::Success)
                        .light_theme(light)
                        .with_accent(accent),
                    )
                })
                .when(page == Page::ContentDialog, |el| {
                    let accent = combo_box_theme(self.light).accent;
                    let light = self.light;
                    el.child(
                        Button::new("show-demo-dialog", "Open shortcut dialog")
                            .theme(button_theme)
                            .on_click(cx.listener(|view, _: &gpui::ClickEvent, _, cx| {
                                view.gallery_dialog = true;
                                cx.notify();
                            })),
                    )
                    .when(self.gallery_dialog, |el| {
                        let dismiss = cx.listener(|view, _: &DialogAction, _, cx| {
                            view.gallery_dialog = false;
                            cx.notify();
                        });
                        #[derive(IntoElement)]
                        struct ShortcutOption {
                            light: bool,
                            accent: gpui::Rgba,
                        }
                        impl RenderOnce for ShortcutOption {
                            fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
                                let checked =
                                    window.use_keyed_state("sample-option", cx, |_, _| {
                                        CheckState::Unchecked
                                    });
                                CheckBox::new("sample-checkbox", "Enable this shortcut")
                                    .light_theme(self.light)
                                    .with_accent(self.accent)
                                    .state(*checked.read(cx))
                                    .on_state_changed(move |next, _, cx| {
                                        checked.update(cx, |value, cx| {
                                            *value = next;
                                            cx.notify();
                                        });
                                    })
                            }
                        }
                        el.child(
                            ContentDialog::new(
                                "shortcuts-dialog-demo",
                                "Save activation shortcut?",
                                div()
                                    .flex()
                                    .flex_col()
                                    .child("Preview only. No keyboard shortcuts will change.")
                                    .child(ShortcutOption { light, accent }),
                                move |action, window, cx| dismiss(&action, window, cx),
                            )
                            .labels("Save", "Cancel")
                            .secondary_label("Don't Save")
                            .default_button(DialogAction::Primary)
                            .button_theme(button_theme)
                            .light_theme(light),
                        )
                    })
                })
                .when(page == Page::Materials, |el| {
                    let tokens = MaterialTokens::for_theme(self.light);
                    let material = self.material;
                    el.child(
                        div().flex().flex_wrap().gap(px(8.)).children(
                            [
                                (SystemMaterial::Solid, "Solid"),
                                (SystemMaterial::Mica, "Mica"),
                                (SystemMaterial::MicaAlt, "Mica Alt"),
                                (SystemMaterial::DesktopAcrylic, "Desktop Acrylic"),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, (kind, label))| {
                                Button::new(("gallery-material", i), label)
                                    .theme(button_theme)
                                    .variant(if material == kind {
                                        ButtonVariant::Accent
                                    } else {
                                        ButtonVariant::Standard
                                    })
                                    .on_click(cx.listener(
                                        move |view, _: &gpui::ClickEvent, window, cx| {
                                            view.material = kind;
                                            view.native_material = kind.apply(window, view.light);
                                            cx.notify();
                                        },
                                    ))
                            }),
                        ),
                    )
                    .child(if self.native_material {
                        "Windows compositor backdrop active"
                    } else {
                        "Opaque surface (solid or system fallback)"
                    })
                    .child(
                        div()
                            .rounded(px(8.))
                            .px(px(14.))
                            .py(px(10.))
                            .bg(tokens.combo.fallback)
                            .child("In-app Acrylic: opaque fallback in this GPUI renderer"),
                    )
                })
                .when(page == Page::ListView, |el| {
                    el.child({
                        let apply = cx.listener(|view, id: &usize, _, cx| {
                            view.selected_collection = *id;
                            cx.notify();
                        });
                        ListView::new(
                            "sample-collections",
                            "Collections",
                            [
                                MenuFlyoutItem::new(0, "Favorites"),
                                MenuFlyoutItem::new(1, "Reading"),
                                MenuFlyoutItem::new(2, "Unavailable collection").disabled(),
                                MenuFlyoutItem::new(3, "Travel"),
                                MenuFlyoutItem::new(4, "Ideas"),
                            ],
                            move |id, w, cx| apply(&id, w, cx),
                        )
                        .selected(Some(self.selected_collection))
                        .theme(self.light, combo_box_theme(self.light).accent)
                    })
                })
                .when(page == Page::MenuFlyout, |el| {
                    el.child({
                        let command = cx.listener(|view, id: &usize, _, cx| {
                            view.demo_command = match id {
                                0 => "Edit collection",
                                1 => "Duplicate collection",
                                _ => "Delete collection",
                            }
                            .into();
                            cx.notify();
                        });
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                MenuFlyout::new(
                                    "sample-menu",
                                    "Collection actions",
                                    [
                                        MenuFlyoutItem::new(0, "Edit collection"),
                                        MenuFlyoutItem::new(1, "Duplicate collection"),
                                        MenuFlyoutItem::Separator,
                                        MenuFlyoutItem::new(2, "Delete collection").disabled(),
                                    ],
                                    move |id, w, cx| command(&id, w, cx),
                                )
                                .light_theme(self.light)
                                .native_acrylic(true),
                            )
                            .child(self.demo_command.clone())
                    })
                    .child(
                        MenuFlyout::new(
                            "sample-item-context",
                            "Item actions",
                            [
                                MenuFlyoutItem::new(0, "Add to favorites"),
                                MenuFlyoutItem::new(1, "Copy item"),
                                MenuFlyoutItem::Separator,
                                MenuFlyoutItem::new(2, "Remove item").disabled(),
                            ],
                            {
                                let run = cx.listener(|view, id: &usize, _, cx| {
                                    view.demo_command =
                                        if *id == 0 { "Add to favorites" } else { "Copy item" }.into();
                                    cx.notify();
                                });
                                move |id, w, cx| run(&id, w, cx)
                            },
                        )
                        .command_icon(0, '\u{e735}')
                        .command_icon(1, '\u{e8c8}')
                        .command_icon(2, '\u{e74d}')
                        .context_trigger(
                            div()
                                .border_1()
                                .rounded(px(4.))
                                .p(px(12.))
                                .child("Sample item: right-click or press Shift+F10"),
                        )
                        .light_theme(self.light)
                        .native_acrylic(true),
                    )
                })
                .when(page == Page::TextBox, |el| {
                    el.children(
                        self.text_boxes
                            .iter()
                            .cloned()
                            .map(|field| div().w(px(360.)).max_w_full().child(field)),
                    )
                })
                .when(page == Page::ComboBox, |el| {
                    let theme = combo_box_theme(self.light);
                    el.child(
                        ComboBox::new("zoom-step", "Zoom step")
                            .items(
                                [1_u8, 5, 10, 15, 20]
                                    .map(|step| ComboBoxItem::new(step, format!("{step}%"))),
                            )
                            .selected(Some(self.zoom_step))
                            .theme(theme)
                            .on_selection_changed({
                                let on_select = cx.listener(|view, step: &u8, _, cx| {
                                    view.zoom_step = *step;
                                    cx.notify();
                                });
                                move |step, window, cx| on_select(&step, window, cx)
                            }),
                    )
                    .child(format!("Selected: {}%", self.zoom_step))
                    .child(
                        ComboBox::new("disabled-combobox", "Disabled")
                            .items([ComboBoxItem::new(5_u8, "5%")])
                            .selected(Some(5))
                            .enabled(false)
                            .theme(theme),
                    )
                })
                .when(page == Page::Button, |el| {
                    let disable = cx.listener(|view, value: &bool, _, cx| {
                        view.disable_buttons = *value;
                        cx.notify();
                    });
                    let examples = [
                        ("default-button", "Standard", ButtonVariant::Standard),
                        ("accent-button", "Accent", ButtonVariant::Accent),
                        ("subtle-button", "Subtle", ButtonVariant::Subtle),
                    ];
                    el.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(12.))
                            .mt(px(8.))
                            .children(examples.map(|(id, label, variant)| {
                                Button::new(id, label)
                                    .theme(button_theme)
                                    .variant(variant)
                                    .enabled(!self.disable_buttons)
                                    .on_click(cx.listener(|view, _: &gpui::ClickEvent, _, cx| {
                                        view.button_clicks = view.button_clicks.saturating_add(1);
                                        cx.notify();
                                    }))
                            })),
                    )
                    .child(
                        ToggleSwitch::new("disable-buttons", "Disable buttons")
                            .light_theme(self.light)
                            .with_accent(combo_box_theme(self.light).accent)
                            .on(self.disable_buttons)
                            .on_changed(move |value, w, cx| disable(&value, w, cx)),
                    )
                    .child(format!("Activations: {}", self.button_clicks))
                })
                .when(page == Page::TitleBar, |el| {
                    el.child(
                        TitleBar::new("Sample title bar")
                            .subtitle("Preview")
                            .is_back_button_visible(true)
                            .is_pane_toggle_button_visible(true),
                    )
                })
                .when(page == Page::Settings, |el| {
                    el.child(
                        div()
                            .id("theme")
                            .cursor_pointer()
                            .child("Toggle light / dark")
                            .on_click(cx.listener(|view, _: &gpui::ClickEvent, window, cx| {
                                view.light = !view.light;
                                view.native_material = view.material.apply(window, view.light);
                                cx.notify();
                            })),
                    )
                })
        };
        let current = NavigationFrame::new("gallery-frame", self.page, make_page(self.page));
        let content = if let Some(previous) = self.previous_page {
            current.outgoing_content(make_page(previous))
        } else {
            current
        };
        let on_item = cx.listener(|view, page: &Page, _, cx| view.navigate(*page, cx));
        let on_expand = cx.listener(|view, change: &(Page, bool), _, cx| {
            if let (Page::Category(index), expanded) = *change {
                if expanded {
                    view.expanded_categories.insert(index);
                } else {
                    view.expanded_categories.remove(&index);
                }
                cx.notify();
            }
        });
        let on_back = cx.listener(|view, _: &(), _, cx| {
            if let Some(page) = view.history.pop() {
                view.previous_page = Some(view.page);
                view.page = page;
                cx.notify();
            }
        });
        let on_pane = cx.listener(|view, _: &(), _, cx| {
            view.pane.toggle();
            cx.notify();
        });
        let mut theme = if self.light {
            NavigationTheme::light()
        } else {
            NavigationTheme::dark()
        };
        if self.material != SystemMaterial::Solid {
            let tokens = MaterialTokens::for_theme(self.light);
            theme.pane = if self.native_material {
                gpui::rgba(0)
            } else {
                self.material.fallback(tokens)
            };
            theme.content = if self.native_material {
                tokens.layer
            } else {
                gpui::rgba(if self.light { 0xffffffff } else { 0x282828ff })
            };
        }
        let set_pane_open = cx.listener(|view, open: &bool, _, cx| {
            if !open {
                view.pane.dismiss();
            }
            cx.notify();
        });
        let nav = NavigationView::new("gallery-navigation", content)
            .menu_entries(
                [
                    NavigationViewItem::new(Page::Home, Page::Home.title())
                        .icon(microsoft_icon(Page::Home.icon()))
                        .into(),
                    NavigationViewItem::new(Page::Materials, Page::Materials.title())
                        .icon(microsoft_icon(Page::Materials.icon()))
                        .into(),
                    NavigationViewEntry::Separator,
                    NavigationViewEntry::header("controls", "Controls"),
                    NavigationViewItem::new(Page::All, Page::All.title())
                        .icon(microsoft_icon(Page::All.icon()))
                        .into(),
                ]
                .into_iter()
                .chain(CATEGORIES.iter().enumerate().map(|(index, group)| {
                    NavigationViewItem::new(Page::Category(index), group.title)
                        .icon(microsoft_icon(group.icon))
                        .expanded(self.expanded_categories.contains(&index))
                        .children(
                            group
                                .items
                                .iter()
                                .map(|&page| NavigationViewItem::new(page, page.title())),
                        )
                        .into()
                })),
            )
            .on_item_expansion_changed(move |page, expanded, window, cx| {
                on_expand(&(page, expanded), window, cx)
            })
            .footer_menu_items([NavigationViewItem::new(Page::Settings, "Settings")
                .icon(settings_icon(gear_angle, theme))])
            .is_pane_toggle_button_visible(false)
            .selected(Some(self.page))
            .display_mode(PaneDisplayMode::Auto)
            .pane_open(Some(self.pane.is_open()))
            .theme(theme)
            .fluent_item_colors(self.light)
            .on_pane_toggle(move |open, window, cx| set_pane_open(&open, window, cx))
            .on_item_invoked(move |page, window, cx| on_item(&page, window, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                TitleBar::new("Fluent GPUI")
                    .custom_caption_glyphs(!self.native_material)
                    .subtitle("Gallery")
                    .is_back_button_visible(true)
                    .is_back_button_enabled(!self.history.is_empty())
                    .is_pane_toggle_button_visible(true)
                    .on_back_requested(move |window, cx| on_back(&(), window, cx))
                    .on_pane_toggle_requested(move |window, cx| on_pane(&(), window, cx))
                    .icon(microsoft_icon("\u{e8a5}"))
                    .theme(theme),
            )
            .child(div().flex_1().min_h_0().min_w_0().child(nav))
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        bind_text_box_keys(cx);
        let bounds = Bounds::centered(None, size(px(1050.), px(620.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitleBar::window_options("Fluent GPUI Gallery")),
                window_min_size: Some(size(px(420.), px(300.))),
                ..Default::default()
            },
            |window, cx| {
                window.set_window_title("Fluent GPUI Gallery");
                cx.new(|cx| Gallery {
                    page: Page::Home,
                    previous_page: None,
                    history: Vec::new(),
                    expanded_categories: Default::default(),
                    gear_started: None,
                    pane: NavigationPaneState::default(),
                    light: false,
                    material: SystemMaterial::Solid,
                    native_material: false,
                    button_clicks: 0,
                    two_state: CheckState::Checked,
                    tri_state: CheckState::Unchecked,
                    disable_checks: false,
                    disable_buttons: false,
                    radio_choice: 0,
                    gallery_toggle: false,
                    gallery_value: 45.,
                    gallery_expanded: false,
                    gallery_dialog: false,
                    selected_collection: 0,
                    text_boxes: [
                        cx.new(|cx| {
                            TextBox::new("", cx)
                                .header("Collection name")
                                .placeholder("For example, Favorites")
                        }),
                        cx.new(|cx| {
                            TextBox::new("Fluent GPUI", cx)
                                .header("Read only")
                                .read_only(true)
                        }),
                        cx.new(|cx| {
                            TextBox::new("Unavailable", cx)
                                .header("Disabled")
                                .enabled(false)
                        }),
                    ],
                    demo_command: "No command invoked".into(),
                    zoom_step: 5,
                    scroll_choice: 0,
                    scroll_group_open: true,
                    scroll_compact: false,
                    scroll_top: false,
                    header_expanded: true,
                })
            },
        )
        .expect("open gallery");
        cx.activate(true);
    });
}
