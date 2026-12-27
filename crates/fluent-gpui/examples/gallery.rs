use std::time::{Duration, Instant};

use fluent_gpui::{
    Button, ButtonTheme, ButtonVariant, ComboBoxTheme, MaterialTokens, NavigationFrame,
    NavigationPaneState, NavigationTheme, NavigationView, NavigationViewEntry, NavigationViewItem,
    NavigationViewItemHeader, NavigationViewItemSeparator, NavigationViewItemSeparatorOrientation,
    PaneDisplayMode, ScrollViewer, SettingsCard, SettingsContentAlignment, SettingsExpander,
    SystemMaterial, TextBox, TitleBar, ToggleSwitch, bind_text_box_keys,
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

#[path = "gallery/demos.rs"]
mod demos;
#[path = "gallery/home.rs"]
mod home;
#[path = "gallery/search.rs"]
mod search;
#[path = "gallery/settings_page.rs"]
mod settings_page;
#[path = "gallery/winui_gallery.rs"]
mod winui_gallery;

use catalog::{CATEGORIES, Page};

struct Gallery {
    page: Page,
    home: home::Home,
    settings: settings_page::Settings,
    demo_samples: demos::DemoState,
    search: search::SearchState,
    search_box: gpui::Entity<TextBox>,
    search_scroll: gpui::ScrollHandle,
    _search_changes: gpui::Subscription,
    _search_shortcut: gpui::Subscription,
    previous_page: Option<Page>,
    history: Vec<Page>,
    expanded_categories: std::collections::HashSet<usize>,
    gear_started: Option<Instant>,
    pane: NavigationPaneState,
    light: bool,
    material: SystemMaterial,
    surface: fluent_gpui::MaterialSurface,
    gallery_toggle: bool,
    scroll_choice: usize,
    scroll_group_open: bool,
    scroll_compact: bool,
    scroll_top: bool,
    header_expanded: bool,
}

impl Gallery {
    fn new(window: &Window, cx: &mut Context<Self>) -> Self {
        let settings = settings_page::Settings::load();
        let light = settings.light(window);
        let weak_gallery = cx.entity().downgrade();
        let search_box = cx.new(|cx| {
            TextBox::new("", cx)
                .placeholder(winui_gallery::SEARCH_PLACEHOLDER)
                .query_button(move |_, cx| {
                    weak_gallery
                        .update(cx, |view: &mut Gallery, cx| {
                            search::submit(view, None, cx);
                        })
                        .ok();
                })
        });
        let search_changes = cx.observe(&search_box, |view: &mut Gallery, field, cx| {
            if view.search.text_changed(field.read(cx).text()) {
                cx.notify();
            }
        });
        let target_window = window.window_handle();
        let shortcut_box = search_box.downgrade();
        let search_shortcut = cx.intercept_keystrokes(move |event, window, cx| {
            let keys = &event.keystroke;
            if window.window_handle() == target_window
                && keys.key == "f"
                && keys.modifiers.control
                && !keys.modifiers.alt
                && !keys.modifiers.shift
                && let Some(field) = shortcut_box.upgrade()
            {
                search::focus(&field, window, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
        });
        Gallery {
            search: Default::default(),
            search_box,
            search_scroll: Default::default(),
            _search_changes: search_changes,
            _search_shortcut: search_shortcut,
            page: Page::Home,
            home: home::Home::load(),
            settings,
            demo_samples: demos::DemoState::new(cx),
            previous_page: None,
            history: Vec::new(),
            expanded_categories: Default::default(),
            gear_started: None,
            pane: NavigationPaneState::default(),
            light,
            material: SystemMaterial::Solid,
            surface: fluent_gpui::MaterialSurface::Solid(MaterialTokens::for_theme(light).base),
            gallery_toggle: false,
            scroll_choice: 0,
            scroll_group_open: true,
            scroll_compact: false,
            scroll_top: false,
            header_expanded: true,
        }
    }

    fn navigate(&mut self, page: Page, cx: &mut Context<Self>) {
        if page == Page::Settings && !cx.reduce_motion() {
            self.gear_started = Some(Instant::now());
        }
        if self.page != page {
            self.settings.play_invoke();
            self.history.push(self.page);
            self.previous_page = Some(self.page);
            self.page = page;
            if let Some(index) = CATEGORIES
                .iter()
                .position(|group| group.items.contains(&page))
            {
                self.expanded_categories.insert(index);
            }
            if page == Page::Home {
                self.home.enter();
            } else {
                self.home.visit(page);
            }
        }
        cx.notify();
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let light = self.settings.light(window);
        if light != self.light {
            self.light = light;
            self.surface = self.material.apply_surface(window, light);
        }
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
        let selection_accent = text_selection_accent();
        self.search_box.update(cx, |field, cx| {
            field.set_theme(self.light, text_accent, selection_accent, cx);
        });
        self.demo_samples
            .sync_text_theme(self.light, text_accent, selection_accent, cx);
        let home_animation = self.home.progress(cx.reduce_motion());
        if self.page == Page::Home && home_animation.2 {
            window.request_animation_frame();
        }
        let narrow_home = size.width < px(641.);
        let home_surface = if self.light {
            NavigationTheme::light().content
        } else {
            NavigationTheme::dark().content
        };
        let make_page = |page: Page| {
            if page == Page::Home {
                return home::render(self, narrow_home, home_surface, home_animation, cx);
            }
            if page == Page::All || page.category_index().is_some() {
                return home::catalog_view(page, self.light, narrow_home, cx);
            }
            if page == Page::Settings {
                return settings_page::render(self, cx);
            }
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
                    div().flex_none().flex().items_center().justify_between()
                        .child(div().text_size(px(32.))
                            .font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                        .children(home::favorite_button(self, page, cx)),
                )
                .child(div().flex_none().opacity(0.78).child(page.description()))
                .when_some(if let Page::Reference(index) = page { Some(index) } else { None }, |el, index| {
                    el.child("This sample is part of the upstream WinUI Gallery and has not been ported to Fluent GPUI.")
                        .child(home::reference(self, index))
                })
                .when(page == Page::SearchResults, |el| {
                    let matches = catalog::search(&self.search.submitted);
                    let label = format!("Search results for “{}”", self.search.submitted);
                    let el = el.child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(label));
                    if matches.is_empty() {
                        el.child("No results found.")
                    } else {
                        catalog(el, matches)
                    }
                })
                .children(demos::render(page, self, cx))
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
                .when(page == Page::Materials, |el| {
                    let tokens = MaterialTokens::for_theme(self.light);
                    let material = self.material;
                    el.child(
                        div().flex().flex_wrap().gap(px(8.)).children(
                            [
                                (SystemMaterial::Solid, "Solid"),
                                (SystemMaterial::Mica, "Mica"),
                                (SystemMaterial::MicaAlt, "Mica Alt"),
                                (SystemMaterial::DesktopAcrylic, "Desktop Acrylic (Base)"),
                                (SystemMaterial::DesktopAcrylicThin, "Desktop Acrylic (Thin)"),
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
                                            view.surface = kind.apply_surface(window, view.light);
                                            cx.notify();
                                        },
                                    ))
                            }),
                        ),
                    )
                    .child(match self.surface {
                        fluent_gpui::MaterialSurface::DwmAcrylic { .. } => "Desktop Acrylic via DWM with a GPUI tint and grain",
                        fluent_gpui::MaterialSurface::Mica => "Native Windows backdrop is active",
                        fluent_gpui::MaterialSurface::Solid(_) if self.material == SystemMaterial::Solid => "Solid background",
                        fluent_gpui::MaterialSurface::Solid(_) => "The Windows backdrop is unavailable. Using a solid fallback.",
                    })
                    .child(
                        div()
                            .rounded(px(8.))
                            .px(px(14.))
                            .py(px(10.))
                            .bg(tokens.combo.fallback)
                            .child("Inline control overlays use a separate fallback surface"),
                    )
                })
                .into_any_element()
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
                if page == Page::Home {
                    view.home.enter();
                } else {
                    view.home.visit(page);
                }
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
            theme.pane = if self.surface.is_native() {
                gpui::rgba(0)
            } else {
                self.material.fallback(tokens)
            };
            theme.content = if self.surface.is_native() {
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
            .selected(Some(match self.page {
                Page::Reference(index) => home::reference_section(index)
                    .map(Page::Category)
                    .unwrap_or(self.page),
                page => page,
            }))
            .display_mode(self.settings.pane_mode())
            .pane_open(Some(self.pane.is_open()))
            .theme(theme)
            .fluent_item_colors(self.light)
            .on_pane_toggle(move |open, window, cx| set_pane_open(&open, window, cx))
            .on_item_invoked(move |page, window, cx| on_item(&page, window, cx));
        let titlebar_search = search::render(self, theme, window, cx);
        div()
            .id("fluent-gallery")
            .bg(self.surface.background())
            .children(self.surface.grain())
            .size_full()
            .flex()
            .flex_col()
            .child(
                TitleBar::new("Fluent GPUI Gallery")
                    .content_with_drag_space(
                        px(winui_gallery::SEARCH_MAX_WIDTH),
                        px(32.),
                        titlebar_search,
                    )
                    .custom_caption_glyphs(true)
                    .is_back_button_visible(!self.history.is_empty())
                    .is_pane_toggle_button_visible(!self.settings.top())
                    .on_back_requested(move |window, cx| on_back(&(), window, cx))
                    .on_pane_toggle_requested(move |window, cx| on_pane(&(), window, cx))
                    .icon(home::brand_mark())
                    .theme(theme),
            )
            .child(div().flex_1().min_h_0().min_w_0().child(nav))
    }
}

fn main() {
    #[cfg(all(windows, feature = "visual-fixture"))]
    if let Some((page, output)) = snapshot_request() {
        return capture_page(page, output);
    }
    gpui_platform::application().run(|cx: &mut App| {
        bind_text_box_keys(cx);
        let bounds = Bounds::centered(None, size(px(1050.), px(620.)), cx);
        cx.spawn(async move |cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitleBar::window_options("Fluent GPUI Gallery")),
                    window_min_size: Some(size(px(420.), px(300.))),
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title("Fluent GPUI Gallery");
                    cx.new(|cx| Gallery::new(window, cx))
                },
            )
            .await
            .expect("open gallery");
            cx.update(|cx| cx.activate(true));
        })
        .detach();
    });
}

/// Off-screen parity fixture. It does not update history or preferences.
#[cfg(all(windows, feature = "visual-fixture"))]
fn snapshot_request() -> Option<(Page, std::path::PathBuf)> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--snapshot")) {
        return None;
    }
    let page = match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
        Some("home") => Page::Home,
        Some("basic-input") => Page::Category(0),
        Some("settings") => Page::Settings,
        Some("navigation") => Page::NavigationView,
        _ => panic!("expected home, basic-input, settings, or navigation"),
    };
    Some((page, args.next().expect("snapshot output filename").into()))
}

#[cfg(all(windows, feature = "visual-fixture"))]
fn capture_page(page: Page, output: std::path::PathBuf) {
    gpui_platform::application().run(move |cx: &mut App| {
        let screen = cx.displays()[0].visible_bounds();
        let ws = if page == Page::Home {
            size(px(1360.), px(850.))
        } else {
            size(px(936.), px(780.))
        };
        let bounds = Bounds {
            origin: gpui::point(screen.origin.x - ws.width - px(40.), screen.origin.y),
            size: ws,
        };
        cx.spawn(async move |cx| {
            let handle = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: Some(TitleBar::window_options("Fluent GPUI Gallery")),
                        focus: false,
                        ..Default::default()
                    },
                    move |window, cx| {
                        cx.new(|cx| {
                            let mut gallery = Gallery::new(window, cx);
                            gallery.page = page;
                            if page == Page::Home {
                                gallery.settings = settings_page::Settings::default();
                                gallery.home = home::Home::documentation_preview();
                            }
                            gallery
                        })
                    },
                )
                .await
                .expect("open Gallery snapshot");
            cx.update_window(*handle, |_, window, _| window.resize(ws))
                .expect("size Gallery snapshot");
            // Allow the native client size and the decoded sample icons to settle.
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            cx.update(|cx| {
                cx.update_window(*handle, |_, window, _| {
                    window.on_next_frame(move |window, cx| {
                        window
                            .render_to_image()
                            .expect("read Gallery frame")
                            .save(output)
                            .expect("save Gallery frame");
                        cx.quit();
                    });
                    window.refresh();
                })
                .expect("capture Gallery window");
            });
        })
        .detach();
    });
}

#[cfg(all(test, feature = "visual-fixture"))]
mod tests {
    use super::*;

    #[gpui::test]
    fn search_uses_the_rendered_text_box_and_keyboard(gpui_cx: &mut gpui::TestAppContext) {
        gpui_cx.update(bind_text_box_keys);
        let (view, cx) = gpui_cx.add_window_view(|window, cx| Gallery::new(window, cx));
        cx.run_until_parked();

        cx.simulate_keystrokes("ctrl-f");
        assert!(cx.update(|window, cx| {
            let view = view.read(cx);
            gpui::Focusable::focus_handle(view.search_box.read(cx), cx).is_focused(window)
        }));
        cx.simulate_input("radio");
        cx.simulate_keystrokes("down enter");
        assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::RadioButton);
        assert!(cx.update(|_, cx| view.read(cx).expanded_categories.contains(&0)));

        cx.simulate_keystrokes("ctrl-f ctrl-a");
        cx.simulate_input("unknown");
        cx.simulate_keystrokes("enter");
        assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::SearchResults);
        assert_eq!(
            cx.update(|_, cx| view.read(cx).search.submitted.clone()),
            "unknown"
        );

        cx.simulate_keystrokes("ctrl-f ctrl-a");
        cx.simulate_input("toggle");
        cx.run_until_parked();
        let field = cx
            .debug_bounds("gallery-search-field")
            .expect("search field");
        let popup = cx
            .debug_bounds("gallery-search-popup")
            .expect("suggestions");
        assert_eq!(popup.left(), field.left());
        assert_eq!(popup.size.width, field.size.width);
        assert!(popup.top() >= field.bottom());
        let match_row = cx
            .debug_bounds("gallery-search-result-0")
            .expect("result row");
        cx.simulate_click(match_row.center(), gpui::Modifiers::none());
        assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::ToggleSwitch);
    }

    #[gpui::test]
    fn every_registered_demo_renders(gpui_cx: &mut gpui::TestAppContext) {
        let (view, cx) = gpui_cx.add_window_view(|window, cx| Gallery::new(window, cx));
        for page in catalog::all_controls() {
            cx.update(|_, cx| view.update(cx, |view, cx| view.navigate(page, cx)));
            cx.run_until_parked();
            assert_eq!(cx.update(|_, cx| view.read(cx).page), page);
        }
    }

    #[gpui::test]
    fn search_draws_nonoverlapping_drag_targets(gpui_cx: &mut gpui::TestAppContext) {
        let (_, cx) = gpui_cx.add_window_view(|window, cx| Gallery::new(window, cx));
        cx.simulate_resize(gpui::size(px(1260.), px(780.)));
        cx.run_until_parked();
        let search = cx
            .debug_bounds("gallery-search-field")
            .expect("search field");
        let top = cx
            .debug_bounds("title-content-drag-top")
            .expect("top drag region");
        let bottom = cx
            .debug_bounds("title-content-drag-bottom")
            .expect("bottom drag region");
        let left = cx
            .debug_bounds("title-content-drag-left")
            .expect("left drag region");
        let right = cx
            .debug_bounds("title-content-drag-right")
            .expect("right drag region");
        assert!(top.size.height > px(0.) && top.bottom() <= search.top());
        assert!(bottom.size.height > px(0.) && bottom.top() >= search.bottom());
        assert!(left.size.width > px(0.) && left.right() <= search.left());
        assert!(right.size.width > px(0.) && right.left() >= search.right());
    }

    #[gpui::test]
    fn category_cards_wrap_and_open_their_sample(gpui_cx: &mut gpui::TestAppContext) {
        gpui_cx.update(|cx| cx.set_reduce_motion(true));
        let (view, cx) = gpui_cx.add_window_view(|window, cx| Gallery::new(window, cx));
        cx.simulate_resize(gpui::size(px(900.), px(620.)));
        cx.update(|_, cx| view.update(cx, |view, cx| view.navigate(Page::Category(0), cx)));
        cx.run_until_parked();
        let button = cx.debug_bounds("home-card-Button").expect("Button card");
        let checkbox = cx
            .debug_bounds("home-card-CheckBox")
            .expect("CheckBox card");
        let picker = cx
            .debug_bounds("home-card-ColorPicker")
            .expect("reference card");
        assert_eq!(button.size.width, px(300.));
        assert_eq!(button.size.height, px(96.));
        assert_eq!(checkbox.top(), button.top());
        assert_eq!(checkbox.left() - button.right(), px(12.));
        assert!(picker.top() > button.top());
        cx.simulate_click(button.center(), gpui::Modifiers::none());
        assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Button);
    }
}
