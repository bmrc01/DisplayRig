//! Home layout and interactions based on Microsoft WinUI Gallery v3.0.4.
use std::{cell::RefCell, collections::HashMap, path::PathBuf, sync::Arc, time::Instant};

use gpui::{
    AnyElement, Context, Div, FontWeight, Image, ImageFormat, IntoElement, ObjectFit, Role,
    ScrollHandle, div, img, linear_color_stop, linear_gradient, prelude::*, px, rgb, rgba, svg,
};

use super::{Gallery, Page, catalog, microsoft_icon};

struct ResourceTile {
    title: &'static str,
    description: &'static str,
    url: &'static str,
    icon: TileIcon,
}

enum TileIcon {
    Png(&'static [u8]),
    ThemePng(&'static [u8], &'static [u8]),
    Svg(&'static [u8]),
    Glyph(&'static str),
}

pub(super) struct Sample {
    id: &'static str,
    pub(super) title: &'static str,
    pub(super) description: &'static str,
    section: &'static str,
    art: &'static [u8],
    reference: &'static str,
    featured: bool,
    experimental: bool,
}

#[path = "winui_home.rs"]
mod data;
use data::*;

/// Read the dependency used to build this Gallery, not the version of fluent-gpui.
fn gpui_label() -> &'static str {
    static LABEL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    LABEL.get_or_init(|| {
        let version = include_str!("../../Cargo.lock")
            .split("[[package]]")
            .find(|entry| entry.lines().any(|line| line == "name = \"gpui-pre\""))
            .and_then(|entry| {
                entry.lines().find_map(|line| {
                    line.strip_prefix("version = \"")
                        .and_then(|value| value.strip_suffix('"'))
                })
            })
            .expect("Gallery lockfile includes gpui-pre");
        format!("GPUI {version}")
    })
}

pub(super) fn brand_mark() -> impl IntoElement {
    color_svg(include_bytes!("../assets/fluent-gpui-mark.svg")).size(px(16.))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Filter {
    #[default]
    Recent,
    Favorites,
}

#[derive(Default)]
pub(super) struct Home {
    filter: Filter,
    recent: Vec<Page>,
    favorites: Vec<Page>,
    hero_scroll: ScrollHandle,
    recent_scroll: ScrollHandle,
    transition: Option<Instant>,
    file: Option<PathBuf>,
}

const RECENT_LIMIT: usize = 7;

impl Home {
    #[cfg(all(windows, feature = "visual-fixture"))]
    pub(super) fn documentation_preview() -> Self {
        Self {
            recent: vec![Page::NavigationView, Page::Slider, Page::InfoBar],
            ..Self::default()
        }
    }

    pub(super) fn load() -> Self {
        let file = if cfg!(test) {
            None
        } else {
            std::env::var_os("LOCALAPPDATA").map(|profile| {
                PathBuf::from(profile)
                    .join("FluentGpuiGallery")
                    .join("home-state-v1")
            })
        };
        let (recent, favorites) = file
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map(|text| Self::decode(&text))
            .unwrap_or_default();
        Self {
            file,
            recent,
            favorites,
            ..Self::default()
        }
    }

    fn decode(text: &str) -> (Vec<Page>, Vec<Page>) {
        fn pages(line: &str) -> Vec<Page> {
            let mut items = Vec::new();
            for value in line.split('\t') {
                if let Some(page) = page_for_key(value) {
                    if !items.contains(&page) {
                        items.push(page);
                    }
                }
            }
            items
        }
        let mut lines = text.lines();
        let mut recent = pages(lines.next().unwrap_or_default());
        recent.truncate(RECENT_LIMIT);
        (recent, pages(lines.next().unwrap_or_default()))
    }

    fn encode(&self) -> String {
        let ids = |items: &[Page]| {
            items
                .iter()
                .filter_map(|&page| key(page))
                .collect::<Vec<_>>()
                .join("\t")
        };
        format!("{}\n{}\n", ids(&self.recent), ids(&self.favorites))
    }

    fn persist(&self) {
        let Some(file) = self.file.as_ref() else {
            return;
        };
        let Some(parent) = file.parent() else { return };
        // Keep the last usable copy if a temporary write fails.
        let temp = file.with_extension(format!("tmp-{}", std::process::id()));
        if std::fs::create_dir_all(parent).is_ok() && std::fs::write(&temp, self.encode()).is_ok() {
            let _ = std::fs::rename(temp, file);
        }
    }

    pub(super) fn visit(&mut self, page: Page) {
        if key(page).is_none() || self.recent.first() == Some(&page) {
            return;
        }
        self.recent.retain(|&old| old != page);
        self.recent.insert(0, page);
        self.recent.truncate(RECENT_LIMIT);
        self.persist();
    }

    fn toggle_favorite(&mut self, page: Page) {
        if key(page).is_none() {
            return;
        }
        if let Some(index) = self.favorites.iter().position(|&old| old == page) {
            self.favorites.remove(index);
        } else {
            self.favorites.push(page);
        }
        self.persist();
    }

    pub(super) fn has_recents(&self) -> bool {
        !self.recent.is_empty()
    }

    pub(super) fn has_favorites(&self) -> bool {
        !self.favorites.is_empty()
    }

    pub(super) fn clear_recents(&mut self) {
        self.recent.clear();
        self.persist();
    }

    pub(super) fn clear_favorites(&mut self) {
        self.favorites.clear();
        self.persist();
    }

    pub(super) fn enter(&mut self) {
        self.filter = Filter::Recent;
        self.transition = None;
        self.hero_scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.recent_scroll.set_offset(gpui::point(px(0.), px(0.)));
    }

    pub(super) fn progress(&mut self, reduced_motion: bool) -> (f32, f32, bool) {
        if let Some(started) = self.transition {
            let ms = started.elapsed().as_secs_f32() * 1000.;
            if ms < 400. && !reduced_motion {
                let offset = 24. * (1. - ms / 400.).powi(3);
                let opacity = 1. - (1. - (ms / 200.).min(1.)).powi(3);
                return (offset, opacity, true);
            }
            self.transition = None;
        }
        (0., 1., false)
    }
}

pub(super) fn details(index: usize) -> &'static Sample {
    &SAMPLES[index]
}

pub(super) fn reference_section(index: usize) -> Option<usize> {
    catalog::CATEGORIES
        .iter()
        .position(|category| category.title == details(index).section)
}

fn key(page: Page) -> Option<&'static str> {
    match page {
        Page::Reference(index) => Some(details(index).id),
        _ if catalog::all_controls().contains(&page) => {
            Some(sample_for(page).map_or(page.title(), |item| item.id))
        }
        _ => None,
    }
}

fn page_for_key(id: &str) -> Option<Page> {
    if let Some(index) = SAMPLES.iter().position(|sample| sample.id == id) {
        Some(page_for_sample(index))
    } else {
        catalog::all_controls()
            .into_iter()
            .find(|page| page.title() == id)
    }
}

fn page_for_sample(index: usize) -> Page {
    catalog::all_controls()
        .into_iter()
        .find(|page| page.title() == details(index).title)
        .unwrap_or(Page::Reference(index))
}

fn sample_for(page: Page) -> Option<&'static Sample> {
    match page {
        Page::Reference(index) => Some(details(index)),
        _ => SAMPLES.iter().find(|sample| sample.title == page.title()),
    }
}

pub(super) fn catalog_pages(section: Option<usize>) -> Vec<Page> {
    let category = section.map(|index| &catalog::CATEGORIES[index]);
    let mut pages: Vec<Page> = SAMPLES
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            !item.section.is_empty() && category.is_none_or(|group| item.section == group.title)
        })
        .map(|(index, _)| page_for_sample(index))
        .collect();
    let local = category.map_or_else(catalog::all_controls, |group| group.items.to_vec());
    for item in local {
        if !pages.contains(&item) {
            pages.push(item);
        }
    }
    pages.sort_by_key(|page| page.title().to_ascii_lowercase());
    pages
}

/// WinUI Gallery's SectionPage: a stationary title and a separate scrolling grid.
pub(super) fn catalog_view(
    page: Page,
    light: bool,
    narrow: bool,
    cx: &Context<Gallery>,
) -> AnyElement {
    let label = page.title();
    let entries = catalog_pages(page.category_index());
    div()
        .id("catalog-grid-page")
        .size_full()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .flex_none()
                .ml(px(if narrow { 24. } else { 36. }))
                .mr(px(16.))
                .mt(px(24.))
                .mb(px(24.))
                .text_size(px(28.))
                .line_height(px(36.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label),
        )
        .child(
            div().flex_1().min_h_0().child(CatalogGrid {
                label,
                light,
                narrow,
                cards: entries
                    .into_iter()
                    .map(|page| card(page, light, narrow, cx))
                    .collect(),
            }),
        )
        .into_any_element()
}

#[derive(IntoElement)]
struct CatalogGrid {
    label: &'static str,
    light: bool,
    narrow: bool,
    cards: Vec<gpui::Stateful<Div>>,
}

impl gpui::RenderOnce for CatalogGrid {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let count = self.cards.len();
        let state = window.use_keyed_state(
            gpui::SharedString::from(format!("catalog-grid-focus-{}", self.label)),
            cx,
            |_, cx| {
                let items = (0..count)
                    .map(|_| cx.focus_handle().tab_stop(true))
                    .collect::<Vec<_>>();
                (items, ScrollHandle::new())
            },
        );
        let (items, scroll) = state.read(cx).clone();
        let key_items = items.clone();
        let key_scroll = scroll.clone();
        let padding = if self.narrow { 16. } else { 36. };
        let narrow = self.narrow;
        let row_height = if narrow { 120. } else { SAMPLE_HEIGHT };
        fluent_gpui::ScrollViewer::new(
            format!("catalog-grid-{}", self.label),
            div()
                .id("section-card-grid")
                .debug_selector(|| "section-card-grid".into())
                .w_full()
                .flex()
                .flex_wrap()
                .gap(px(12.))
                .px(px(padding))
                .pb(px(36.))
                .on_key_down(move |event, window, cx| {
                    if event.keystroke.modifiers.control || event.keystroke.modifiers.alt {
                        return;
                    }
                    let Some(focus) = key_items.iter().position(|item| item.is_focused(window))
                    else {
                        return;
                    };
                    let viewport = key_scroll.bounds().size;
                    let columns = if narrow {
                        1
                    } else {
                        (((f32::from(viewport.width) - 2. * padding + 12.) / (SAMPLE_WIDTH + 12.))
                            as usize)
                            .max(1)
                    };
                    let next = match event.keystroke.key.as_str() {
                        "left" if !focus.is_multiple_of(columns) => focus.checked_sub(1),
                        "right" if !(focus + 1).is_multiple_of(columns) => Some(focus + 1),
                        "up" => focus.checked_sub(columns),
                        "down" => focus.checked_add(columns),
                        "home" => Some(0),
                        "end" => Some(key_items.len().saturating_sub(1)),
                        "left" | "right" => None,
                        _ => return,
                    };
                    window.prevent_default();
                    cx.stop_propagation();
                    if let Some(next) = next.filter(|next| *next < key_items.len()) {
                        key_items[next].focus(window, cx);
                        let row_top = (next / columns) as f32 * (row_height + 12.);
                        let y = -f32::from(key_scroll.offset().y);
                        let new_y =
                            row_top.min(y.max(row_top + row_height - f32::from(viewport.height)));
                        let limit = f32::from(key_scroll.max_offset().y).max(0.);
                        key_scroll.set_offset(gpui::point(px(0.), px(-new_y.clamp(0., limit))));
                        window.refresh();
                    }
                })
                .children(
                    self.cards
                        .into_iter()
                        .zip(items)
                        .map(|(card, focus)| card.track_focus(&focus)),
                ),
        )
        .scroll_handle(&scroll)
        .label("Controls in this section")
        .light_theme(self.light)
    }
}

thread_local! {
    static IMAGES: RefCell<HashMap<usize, Arc<Image>>> = RefCell::new(HashMap::new());
    static BRAND_ART: RefCell<HashMap<usize, Arc<gpui::RenderImage>>> = RefCell::new(HashMap::new());
}

fn color_svg(bytes: &'static [u8]) -> gpui::Img {
    // GPUI's Svg element is a tinted mask. Decode as an image to preserve the
    // vector artwork's own colors; cache both illustrations across frames.
    let image = BRAND_ART.with_borrow_mut(|images| {
        images
            .entry(bytes.as_ptr() as usize)
            .or_insert_with(|| {
                Image::from_bytes(ImageFormat::Svg, bytes.to_vec())
                    .to_image_data(gpui::SvgRenderer::new(Arc::new(())))
                    .expect("embedded Fluent GPUI SVG is valid")
            })
            .clone()
    });
    img(image)
}

fn art(bytes: &'static [u8]) -> gpui::Img {
    let image = IMAGES.with_borrow_mut(|images| {
        images
            .entry(bytes.as_ptr() as usize)
            .or_insert_with(|| Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec())))
            .clone()
    });
    img(image)
}

fn secondary(light: bool) -> gpui::Rgba {
    rgba(if light { 0x0000009b } else { 0xffffffc5 })
}

fn glyph(characters: &'static str, size: f32) -> Div {
    microsoft_icon(characters).w(px(size)).text_size(px(size))
}

fn focusable(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    role: Role,
    light: bool,
    action: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .role(role)
        .aria_label(label)
        .focusable()
        .tab_stop(true)
        .focus_visible(move |style| {
            style.border_color(rgb(if light { 0x212121 } else { 0xffffff }))
        })
        .on_click(move |_, window, cx| action(window, cx))
}

fn carousel(
    id: &'static str,
    contents: impl IntoElement,
    content_width: f32,
    handle: &ScrollHandle,
    light: bool,
    cx: &Context<Gallery>,
) -> Div {
    let viewport = f32::from(handle.bounds().size.width);
    let offset = f32::from(-handle.offset().x);
    let button = |forward: bool| {
        let handle = handle.clone();
        let repaint = cx.entity().downgrade();
        focusable(
            if forward { "forward" } else { "back" },
            if forward {
                "Scroll right"
            } else {
                "Scroll left"
            },
            Role::Button,
            light,
            move |_, cx| {
                let end = handle.max_offset().x;
                let delta = handle.bounds().size.width;
                let position = handle.offset().x + if forward { -delta } else { delta };
                handle.set_offset(gpui::point(position.clamp(-end, px(0.)), px(0.)));
                let _ = repaint.update(cx, |_, cx| cx.notify());
            },
        )
        .debug_selector(move || format!("{id}-{}", if forward { "next" } else { "prev" }))
        .absolute()
        .top_1_2()
        .mt(px(-27.))
        .when(forward, |el| el.right(px(8.)))
        .when(!forward, |el| el.left(px(8.)))
        .w(px(16.))
        .h(px(38.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgba(if light { 0x00000013 } else { 0xffffff14 }))
        .bg(rgb(if light { 0xffffff } else { 0x3e3e3e }))
        .hover(move |el| el.bg(rgb(if light { 0xf0f0f0 } else { 0x4a4a4a })))
        .flex()
        .items_center()
        .justify_center()
        .child(glyph(if forward { "\u{edda}" } else { "\u{edd9}" }, 12.))
    };
    div().w_full().child(
        div()
            .id(id)
            .relative()
            .w_full()
            .debug_selector(move || id.into())
            // GPUI moves the strip first, then bubbles through this wrapper.
            // Never let the same wheel input move the outer page, even at an edge.
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("strip")
                    .w_full()
                    .overflow_x_scroll()
                    .track_scroll(handle)
                    .child(
                        div()
                            .flex()
                            .w(px(content_width))
                            .px(px(36.))
                            .gap(px(12.))
                            .children([contents]),
                    ),
            )
            .when(offset > 1., |el| el.child(button(false)))
            .when(
                viewport == 0. || offset + viewport < content_width - 1.,
                |el| el.child(button(true)),
            ),
    )
}

fn tile(index: usize, tile: &ResourceTile, light: bool) -> impl IntoElement {
    let url = tile.url;
    let image: AnyElement = match tile.icon {
        TileIcon::Png(bytes) => art(bytes)
            .max_w(px(80.))
            .h(px(36.))
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
        TileIcon::ThemePng(day, night) => art(if light { day } else { night })
            .h(px(36.))
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
        TileIcon::Svg(bytes) => svg()
            .data(bytes)
            .size(px(36.))
            .text_color(rgb(if light { 0x202020 } else { 0xffffff }))
            .into_any_element(),
        TileIcon::Glyph(icon) => glyph(icon, 24.).mt(px(8.)).into_any_element(),
    };
    focusable(
        ("link", index),
        tile.title,
        Role::Link,
        light,
        move |_, cx| cx.open_url(url),
    )
    .relative()
    .w(px(TILE_WIDTH))
    .h(px(TILE_HEIGHT))
    .flex_none()
    .rounded(px(8.))
    .border_1()
    .border_color(rgba(if light { 0x00000023 } else { 0xffffff18 }))
    .bg(rgba(if light { 0xfafafae8 } else { 0x272727e8 }))
    .hover(move |el| el.bg(rgba(if light { 0xfffffff5 } else { 0x363636eb })))
    .active(move |el| el.bg(rgba(if light { 0xf6f6f6ee } else { 0x242424e8 })))
    .cursor_pointer()
    .p(px(23.))
    .flex()
    .flex_col()
    .child(div().h(px(36.)).child(image))
    .child(
        div()
            .mt(px(16.))
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(tile.title),
    )
    .child(
        div()
            .mt(px(4.))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(secondary(light))
            .child(tile.description),
    )
    .child(
        div()
            .absolute()
            .bottom(px(11.))
            .right(px(11.))
            .text_color(secondary(light))
            .child(glyph("\u{e8a7}", 14.)),
    )
}

fn card(page: Page, light: bool, narrow: bool, cx: &Context<Gallery>) -> gpui::Stateful<Div> {
    let sample = sample_for(page);
    let description = sample.map_or_else(|| page.description(), |s| s.description);
    let view = cx.entity().downgrade();
    focusable(
        page.title(),
        page.title(),
        Role::Button,
        light,
        move |_, cx| {
            let _ = view.update(cx, |view, cx| view.navigate(page, cx));
        },
    )
    .debug_selector(move || format!("home-card-{}", page.title()))
    .relative()
    .when(narrow, |el| el.w_full())
    .when(!narrow, |el| el.w(px(SAMPLE_WIDTH)))
    .h(px(if narrow { 120. } else { SAMPLE_HEIGHT }))
    .flex_none()
    .rounded(px(8.))
    .border_1()
    .border_color(rgba(if light { 0x00000013 } else { 0xffffff16 }))
    .bg(rgba(if light { 0xffffffb3 } else { 0xffffff0f }))
    .hover(move |el| el.bg(rgba(if light { 0xffffffdf } else { 0xffffff17 })))
    .active(move |el| el.bg(rgba(if light { 0xffffff8c } else { 0xffffff0a })))
    .flex()
    .gap(px(16.))
    .pt(px(20.))
    .pl(px(16.))
    .pr(px(8.))
    .child(match sample {
        Some(sample) => art(sample.art)
            .size(px(32.))
            .object_fit(ObjectFit::Contain)
            .flex_none()
            .into_any_element(),
        None => glyph(page.icon(), 24.).w(px(32.)).into_any_element(),
    })
    .child(
        div()
            .flex_1()
            .min_w_0()
            .mt(px(-5.))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(page.title()),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(secondary(light))
                    .h(px(if narrow { 64. } else { 48. }))
                    .overflow_hidden()
                    .child(description),
            ),
    )
    .when(sample.is_some_and(|sample| sample.experimental), |el| {
        el.child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(px(24.))
                .rounded_b(px(7.))
                .bg(rgb(if light { 0xfff4ce } else { 0x433519 }))
                .text_color(rgb(if light { 0x5b4a00 } else { 0xfce100 }))
                .text_size(px(12.))
                .flex()
                .justify_center()
                .items_center()
                .child("Experimental"),
        )
    })
}

pub(super) fn favorite_button(
    view: &Gallery,
    page: Page,
    cx: &Context<Gallery>,
) -> Option<AnyElement> {
    key(page)?;
    let checked = view.home.favorites.contains(&page);
    let label = if checked {
        "Remove from favorites"
    } else {
        "Favorite sample"
    };
    let light = view.light;
    let weak = cx.entity().downgrade();
    Some(
        focusable(
            "favorite-sample",
            label,
            Role::Button,
            light,
            move |_, cx| {
                let _ = weak.update(cx, |view, cx| {
                    view.home.toggle_favorite(page);
                    cx.notify();
                });
            },
        )
        .debug_selector(|| "favorite-sample".into())
        .aria_selected(checked)
        .size(px(32.))
        .rounded(px(4.))
        .border_1()
        .bg(rgba(if light { 0xffffffb3 } else { 0xffffff0f }))
        .border_color(rgba(if light { 0x00000017 } else { 0xffffff17 }))
        .hover(move |el| el.bg(rgba(if light { 0xffffffe6 } else { 0xffffff1c })))
        .flex()
        .items_center()
        .justify_center()
        .child(glyph(if checked { "\u{e735}" } else { "\u{e734}" }, 16.))
        .into_any_element(),
    )
}

pub(super) fn reference(view: &Gallery, index: usize) -> impl IntoElement {
    let sample = details(index);
    fluent_gpui::Button::new("open-winui-reference", "Open the WinUI reference")
        .theme(if view.light {
            fluent_gpui::ButtonTheme::light()
        } else {
            fluent_gpui::ButtonTheme::dark()
        })
        .on_click(move |_, _, cx| cx.open_url(sample.reference))
}

pub(super) fn render(
    view: &Gallery,
    narrow: bool,
    surface: gpui::Rgba,
    animation: (f32, f32, bool),
    cx: &Context<Gallery>,
) -> AnyElement {
    let light = view.light;
    let state = &view.home;
    let accent = super::combo_box_theme(light).accent;
    let section_title = |title: &'static str| {
        div()
            .text_size(px(16.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title)
    };
    let grid = |items: Vec<Page>| {
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .gap(px(12.))
            .children(items.into_iter().map(|page| card(page, light, narrow, cx)))
    };

    let tokens = [
        (Filter::Recent, "Recent", "\u{e823}"),
        (Filter::Favorites, "Favorites", "\u{e734}"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (filter, name, symbol))| {
        let selected = state.filter == filter;
        let weak = cx.entity().downgrade();
        focusable(("filter", i), name, Role::Tab, light, move |_, cx| {
            let _ = weak.update(cx, |view, cx| {
                if view.home.filter != filter {
                    view.home.filter = filter;
                    view.home.transition = (!cx.reduce_motion()).then(Instant::now);
                    cx.notify();
                }
            });
        })
        .debug_selector(move || format!("home-filter-{i}"))
        .aria_selected(selected)
        .h(px(32.))
        .px(px(23.))
        .rounded(px(16.))
        .border_1()
        .border_color(rgba(if light { 0x00000014 } else { 0xffffff17 }))
        .bg(if selected {
            accent
        } else {
            rgba(if light { 0xffffffb3 } else { 0xffffff0f })
        })
        .when(selected, |el| {
            el.text_color(rgb(if light { 0xffffff } else { 0x171717 }))
        })
        .hover(move |el| {
            el.bg(if selected {
                gpui::Rgba { a: 0.9, ..accent }
            } else {
                rgba(if light { 0x00000010 } else { 0xffffff20 })
            })
        })
        .active(move |el| {
            el.bg(if selected {
                gpui::Rgba { a: 0.8, ..accent }
            } else {
                rgba(if light { 0x0000000e } else { 0xffffff10 })
            })
        })
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(14.))
        .child(glyph(symbol, 16.))
        .child(name)
    });

    let content = match state.filter {
        Filter::Recent => div()
            .w_full()
            .flex()
            .flex_col()
            .when(!state.recent.is_empty(), |el| {
                let width = 72. + state.recent.len() as f32 * (SAMPLE_WIDTH + 12.) - 12.;
                el.child(
                    div().px(px(36.)).mb(px(12.)).child(
                        section_title("Recently visited")
                            .debug_selector(|| "home-recent-heading".into()),
                    ),
                )
                .child(carousel(
                    "recent-samples",
                    div().flex().gap(px(12.)).children(
                        state
                            .recent
                            .iter()
                            .map(|&page| card(page, light, false, cx)),
                    ),
                    width,
                    &state.recent_scroll,
                    light,
                    cx,
                ))
                .child(div().h(px(46.)).flex_none())
            })
            .child(
                div()
                    .px(px(36.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(section_title("Recently added or updated"))
                    .child(grid(
                        SAMPLES
                            .iter()
                            .enumerate()
                            .filter(|(_, sample)| sample.featured)
                            .map(|(index, _)| page_for_sample(index))
                            .collect(),
                    )),
            ),
        Filter::Favorites => div()
            .w_full()
            .px(px(36.))
            .when(state.favorites.is_empty(), |el| {
                el.child(
                    div()
                        .debug_selector(|| "home-favorites-empty".into())
                        .py(px(36.))
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .text_center()
                        .child(
                            art(FAVORITES_ART)
                                .size(px(36.))
                                .object_fit(ObjectFit::Contain),
                        )
                        .child(
                            div()
                                .my(px(8.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("No favorites yet"),
                        )
                        .child(div().text_color(secondary(light)).child(
                            "Favorite samples by clicking the star icon on the sample page.",
                        )),
                )
            })
            .when(!state.favorites.is_empty(), |el| {
                el.child(grid(state.favorites.clone()))
            }),
    };

    let clear_surface = gpui::Rgba { a: 0., ..surface };
    div()
        .id("gallery-home")
        .size_full()
        .relative()
        .overflow_y_scroll()
        .debug_selector(|| "gallery-home".into())
        .flex()
        .flex_col()
        .text_size(px(14.))
        .line_height(px(20.))
        .child(
            div()
                .relative()
                .w_full()
                .flex_none()
                .min_h(px(404.))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top_0()
                        .h(px(HERO_HEIGHT))
                        .overflow_hidden()
                        .bg(linear_gradient(
                            115.,
                            linear_color_stop(rgb(if light { 0xf3edfc } else { 0x181229 }), 0.),
                            linear_color_stop(rgb(if light { 0xd8c9f1 } else { 0x34264c }), 1.),
                        ))
                        .child(
                            color_svg(include_bytes!("../assets/fluent-gpui-hero.svg"))
                                .absolute()
                                .right(px(-28.))
                                .top(px(-4.))
                                .w(px(646.))
                                .h(px(388.))
                                .opacity(if narrow { 0.42 } else { 0.92 }),
                        )
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .h(px(100.))
                                .bg(linear_gradient(
                                    180.,
                                    linear_color_stop(clear_surface, 0.),
                                    linear_color_stop(surface, 0.4),
                                )),
                        ),
                )
                .child(
                    div()
                        .relative()
                        .pt(px(HEADER_TOP))
                        .pl(px(HEADER_SIDE))
                        .text_color(rgb(if light { 0x231a39 } else { 0xf7f0ff }))
                        .child(
                            div()
                                .text_size(px(18.))
                                .line_height(px(24.))
                                .child(gpui_label()),
                        )
                        .child(
                            div()
                                .text_size(px(40.))
                                .line_height(px(52.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Fluent GPUI"),
                        ),
                )
                .child(
                    div().relative().mt(px(81.)).child(carousel(
                        "home-resource-links",
                        div().flex().gap(px(12.)).children(
                            RESOURCES
                                .iter()
                                .enumerate()
                                .map(|(i, resource)| tile(i, resource, light)),
                        ),
                        72. + RESOURCES.len() as f32 * (TILE_WIDTH + 12.) - 12.,
                        &state.hero_scroll,
                        light,
                        cx,
                    )),
                ),
        )
        .child(
            div()
                .relative()
                .flex_none()
                .mt(px(FILTER_TOP))
                .mb(px(FILTER_BOTTOM))
                .ml(px(36.))
                .flex()
                .justify_center()
                .gap(px(8.))
                .children(tokens),
        )
        .child(
            div()
                .relative()
                .flex_none()
                .top(px(animation.0))
                .opacity(animation.1)
                .pb(px(36.))
                .child(content),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_is_bounded_and_favorites_keep_insertion_order_on_reload() {
        let mut home = Home::default();
        for page in catalog::all_controls() {
            home.visit(page);
        }
        home.visit(Page::Button);
        home.visit(Page::Button);
        assert_eq!(home.recent.len(), 7);
        assert_eq!(home.recent[0], Page::Button);
        assert_eq!(
            home.recent
                .iter()
                .filter(|&&page| page == Page::Button)
                .count(),
            1
        );
        home.toggle_favorite(Page::TitleBar);
        home.toggle_favorite(Page::Button);
        assert_eq!(
            Home::decode(&home.encode()),
            (home.recent.clone(), vec![Page::TitleBar, Page::Button])
        );
        home.toggle_favorite(Page::TitleBar);
        assert_eq!(home.favorites, vec![Page::Button]);
    }

    #[test]
    fn original_links_and_featured_samples_have_destinations() {
        assert_eq!(RESOURCES.len(), 6);
        assert!(
            RESOURCES
                .iter()
                .all(|tile| tile.url.starts_with("https://"))
        );
        assert_eq!(SAMPLES.iter().filter(|sample| sample.featured).count(), 25);
        let titlebar = SAMPLES
            .iter()
            .position(|sample| sample.title == "TitleBar")
            .unwrap();
        assert_eq!(page_for_sample(titlebar), Page::TitleBar);
    }

    #[cfg(feature = "visual-fixture")]
    #[gpui::test]
    fn home_carousel_consumes_wheel_without_moving_the_page(gpui_cx: &mut gpui::TestAppContext) {
        gpui_cx.update(|cx| cx.set_reduce_motion(true));
        let (view, cx) = gpui_cx.add_window_view(|window, cx| Gallery::new(window, cx));
        cx.simulate_resize(gpui::size(px(960.), px(720.)));
        cx.run_until_parked();

        let carousel = cx
            .debug_bounds("home-resource-links")
            .expect("rendered resource carousel");
        let filter = cx.debug_bounds("home-filter-0").expect("recent filter");
        let over_strip = carousel.center();
        let offset = |view: &Gallery| view.home.hero_scroll.offset().x;
        let end = cx.update(|_, cx| view.read(cx).home.hero_scroll.max_offset().x);
        assert!(end > px(40.), "fixture must overflow horizontally");
        assert_eq!(cx.update(|_, cx| offset(view.read(cx))), px(0.));

        let event = |position, delta| gpui::ScrollEvent {
            position,
            delta,
            modifiers: gpui::Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        };
        let precise =
            |position, x, y| event(position, gpui::ScrollDelta::Pixels(gpui::point(x, y)));
        // A standard mouse wheel reports vertical line deltas.
        cx.simulate_event(event(
            over_strip,
            gpui::ScrollDelta::Lines(gpui::point(0., -1.)),
        ));
        let after_wheel = cx.update(|_, cx| offset(view.read(cx)));
        assert!(after_wheel < px(0.) && after_wheel > -end);
        assert_eq!(cx.debug_bounds("home-filter-0"), Some(filter));

        // A trackpad's horizontal delta must also stay in the carousel.
        cx.simulate_event(precise(over_strip, px(-12.), px(0.)));
        assert_eq!(
            cx.update(|_, cx| offset(view.read(cx))),
            after_wheel - px(12.)
        );
        assert_eq!(cx.debug_bounds("home-filter-0"), Some(filter));

        for (delta, expected) in [(px(-10000.), -end), (px(10000.), px(0.))] {
            cx.simulate_event(precise(over_strip, px(0.), delta));
            assert_eq!(cx.update(|_, cx| offset(view.read(cx))), expected);
            // A second event in the same direction must not chain at the edge.
            cx.simulate_event(precise(over_strip, px(0.), delta));
            assert_eq!(cx.update(|_, cx| offset(view.read(cx))), expected);
            assert_eq!(cx.debug_bounds("home-filter-0"), Some(filter));
        }

        // Ordinary wheel outside the horizontal region still scrolls the page.
        cx.simulate_event(precise(filter.center(), px(0.), px(-48.)));
        assert!(
            cx.debug_bounds("home-filter-0")
                .expect("recent filter")
                .origin
                .y
                < filter.origin.y
        );
        assert_eq!(cx.update(|_, cx| offset(view.read(cx))), px(0.));
    }

    #[cfg(feature = "visual-fixture")]
    #[gpui::test]
    fn home_favorites_and_history_work_via_the_rendered_ui(gpui_cx: &mut gpui::TestAppContext) {
        gpui_cx.update(|cx| cx.set_reduce_motion(true));
        let (view, cx) = gpui_cx.add_window_view(|window, cx| Gallery::new(window, cx));
        cx.simulate_resize(gpui::size(px(1260.), px(780.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("gallery-home").is_some());
        assert!(cx.debug_bounds("home-recent-heading").is_none());
        let favorites = cx.debug_bounds("home-filter-1").expect("favorites tab");
        cx.simulate_click(favorites.center(), gpui::Modifiers::none());
        assert!(cx.debug_bounds("home-favorites-empty").is_some());
        cx.update(|_, cx| view.update(cx, |view, cx| view.navigate(Page::Button, cx)));
        cx.run_until_parked();
        let favorite = cx.debug_bounds("favorite-sample").expect("sample star");
        cx.simulate_click(favorite.center(), gpui::Modifiers::none());
        assert_eq!(
            cx.update(|_, cx| view.read(cx).home.favorites.clone()),
            [Page::Button]
        );

        cx.update(|_, cx| view.update(cx, |view, cx| view.navigate(Page::Home, cx)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("home-recent-heading").is_some());
        let favorites = cx.debug_bounds("home-filter-1").expect("favorites tab");
        cx.simulate_click(favorites.center(), gpui::Modifiers::none());
        let card = cx
            .debug_bounds("home-card-Button")
            .expect("favorite sample card");
        cx.simulate_click(card.center(), gpui::Modifiers::none());
        assert_eq!(cx.update(|_, cx| view.read(cx).page), Page::Button);
    }
}
