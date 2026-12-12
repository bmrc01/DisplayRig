use super::{Gallery, Page, catalog, winui_gallery};
use fluent_gpui::{NavigationTheme, TextBox};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, Focusable, KeyDownEvent, MouseButton, Window,
    deferred, div, prelude::*, px,
};

#[derive(Default)]
pub(super) struct SearchState {
    input: String,
    pub(super) submitted: String,
    selected: Option<usize>,
    dismissed: bool,
}

impl SearchState {
    pub(super) fn text_changed(&mut self, value: &str) -> bool {
        if self.input == value {
            return false;
        }
        self.input = value.to_owned();
        self.selected = None;
        self.dismissed = false;
        true
    }
}

pub(super) fn focus(field: &Entity<TextBox>, window: &mut Window, cx: &mut App) {
    field.read(cx).focus_handle(cx).focus(window, cx);
}

fn reveal_page(value: &mut Gallery, page: Page, cx: &mut Context<Gallery>) {
    if let Some(index) = catalog::CATEGORIES
        .iter()
        .position(|section| section.items.contains(&page))
    {
        value.expanded_categories.insert(index);
    }
    value.navigate(page, cx);
}

pub(super) fn submit(gallery: &mut Gallery, chosen: Option<Page>, cx: &mut Context<Gallery>) {
    gallery.search.dismissed = true;
    gallery.search.selected = None;
    if let Some(page) = chosen {
        reveal_page(gallery, page, cx);
    } else if !gallery.search.input.trim().is_empty() {
        gallery.search.submitted = gallery.search.input.trim().to_owned();
        gallery.navigate(Page::SearchResults, cx);
    }
    cx.notify();
}

pub(super) fn render(
    gallery: &Gallery,
    theme: NavigationTheme,
    window: &Window,
    cx: &mut Context<Gallery>,
) -> AnyElement {
    let has_focus = gallery
        .search_box
        .read(cx)
        .focus_handle(cx)
        .is_focused(window);
    let choices = catalog::search(&gallery.search.input);
    let count = choices.len();
    let selected = gallery.search.selected;
    let show = has_focus && !gallery.search.dismissed && !gallery.search.input.trim().is_empty();
    let fill = if gallery.light {
        gpui::rgb(0xf9f9f9)
    } else {
        gpui::rgb(0x2c2c2c)
    };
    let hover = gpui::rgba(if gallery.light {
        0x00000009
    } else {
        0xffffff0f
    });
    let border = gpui::rgba(if gallery.light {
        0x00000019
    } else {
        0xffffff19
    });
    div()
        .id("gallery-search")
        .debug_selector(|| "gallery-search-field".to_owned())
        .relative()
        .w_full()
        .min_w_0()
        .max_w(px(winui_gallery::SEARCH_MAX_WIDTH))
        .on_key_down(
            cx.listener(move |gallery, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "down" | "up" if count != 0 => {
                        let down = event.keystroke.key == "down";
                        let start = if down { 0 } else { count - 1 };
                        let next = gallery.search.selected.map_or(start, |selected| {
                            if down {
                                (selected + 1) % count
                            } else {
                                (selected + count - 1) % count
                            }
                        });
                        gallery.search.dismissed = false;
                        gallery.search.selected = Some(next);
                        gallery.search_scroll.scroll_to_item(next);
                        cx.notify();
                    }
                    "enter" => {
                        let chosen = (!gallery.search.dismissed)
                            .then_some(gallery.search.selected)
                            .flatten()
                            .and_then(|index| {
                                catalog::search(&gallery.search.input).get(index).copied()
                            });
                        submit(gallery, chosen, cx);
                    }
                    "escape" if show => {
                        gallery.search.dismissed = true;
                        gallery.search.selected = None;
                        cx.notify();
                    }
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
            }),
        )
        .child(gallery.search_box.clone())
        .when(show, |el| {
            el.child(deferred(
                div()
                    .id("gallery-search-suggestions")
                    .debug_selector(|| "gallery-search-popup".to_owned())
                    .absolute()
                    .top(px(32.))
                    .left_0()
                    .right_0()
                    .occlude()
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .track_scroll(&gallery.search_scroll)
                    .p(px(4.))
                    .bg(fill)
                    .text_color(theme.text)
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border)
                    .shadow_lg()
                    .when(count == 0, |list| {
                        list.child(div().px(px(8.)).py(px(6.)).child("No results found"))
                    })
                    .children(choices.into_iter().enumerate().map(|(index, page)| {
                        div()
                            .id(index)
                            .debug_selector(move || format!("gallery-search-result-{index}"))
                            .h(px(32.))
                            .min_w_0()
                            .flex()
                            .items_center()
                            .px(px(8.))
                            .rounded(px(4.))
                            .when(selected == Some(index), |row| row.bg(hover))
                            .hover(move |row| row.bg(hover))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |gallery, _: &ClickEvent, _, cx| {
                                submit(gallery, Some(page), cx)
                            }))
                            .child(div().truncate().child(page.title()))
                    })),
            ))
        })
        .into_any_element()
}
