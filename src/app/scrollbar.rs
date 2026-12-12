use super::theme::Theme;
use fluent_gpui::ScrollViewer;
use gpui::{Div, ScrollHandle, Stateful};

/// App-owned scroll handle so each page retains its independent position.
#[derive(Default)]
pub(crate) struct Scrollbar {
    pub(super) scroll: ScrollHandle,
}

impl Scrollbar {
    #[cfg(test)]
    pub(crate) fn max_vertical_offset(&self) -> gpui::Pixels {
        self.scroll.max_offset().y
    }

    pub(crate) fn wrap(&self, content: Stateful<Div>, theme: Theme) -> ScrollViewer {
        // NavigationFrame is a block. Let the viewer resolve its full height against it.
        ScrollViewer::new("scroll-viewer", content)
            .scroll_handle(&self.scroll)
            .light_theme(theme.light)
    }
}
