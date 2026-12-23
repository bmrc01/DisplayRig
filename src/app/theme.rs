use std::cell::RefCell;
use std::fs::{self, File};
use std::io::BufReader;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use gpui::{
    App, ClickEvent, Div, ElementId, Font, FontFallbacks, FontWeight, Rgba, SharedString, Window,
    WindowAppearance, WindowBackgroundAppearance, div, font, prelude::*, px, rgb, rgba,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DWM_SYSTEMBACKDROP_TYPE, DWMSBT_MAINWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DwmGetWindowAttribute,
};

pub(crate) const BODY_FONT: &str = "Segoe UI Variable Text";
pub(crate) const WINDOW_BACKDROP: WindowBackgroundAppearance =
    WindowBackgroundAppearance::MicaBackdrop;

pub(crate) const ICON_BRIGHTNESS: &str = "\u{e706}";
pub(crate) const ICON_HDR: &str = "\u{e7a1}";
pub(crate) const ICON_THEME: &str = "\u{e790}";
pub(crate) const ICON_DISPLAY: &str = "\u{e7f4}";
pub(crate) const ICON_PROFILES: &str = "\u{e8fd}";
pub(crate) const ICON_CHECK: &str = "\u{e73e}";
pub(crate) const ICON_SETTINGS: &str = "\u{e713}";

static ICON_FONT: LazyLock<Font> = LazyLock::new(|| Font {
    fallbacks: Some(FontFallbacks::from_fonts(vec!["Segoe MDL2 Assets".into()])),
    ..font("Segoe Fluent Icons")
});

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ThemeChoice {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemeChoice {
    pub(super) const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::System];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::System => "Use system setting",
        }
    }

    pub(super) fn load() -> Self {
        crate::data_dir()
            .ok()
            .and_then(|dir| File::open(dir.join("theme.json")).ok())
            .and_then(|file| serde_json::from_reader(BufReader::new(file)).ok())
            .unwrap_or_default()
    }

    pub(super) fn save(self) -> Result<()> {
        let dir = crate::data_dir()?;
        let result = || -> Result<()> {
            fs::create_dir_all(&dir)?;
            let mut file = NamedTempFile::new_in(&dir)?;
            serde_json::to_writer(file.as_file_mut(), &self)?;
            file.as_file().sync_all()?;
            file.persist(dir.join("theme.json"))?;
            Ok(())
        };
        result().context("Could not save the theme preference")
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Theme {
    pub light: bool,
    pub backdrop: Rgba,
    pub(super) content_layer: Rgba,
    pub(super) nav_selected: Rgba,
    pub text: Rgba,
    pub secondary: Rgba,
    pub stroke: Rgba,
    pub surface: Rgba,
    pub inset: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub selection: Rgba,
    pub track: Rgba,
    pub error: Rgba,
    pub(super) hover: Rgba,
}

pub(crate) use fluent_gpui::ButtonVariant as ButtonStyle;

impl Theme {
    pub(crate) fn for_window(window: &Window, choice: ThemeChoice) -> Self {
        let system_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let dark = match choice {
            ThemeChoice::Light => false,
            ThemeChoice::Dark => true,
            ThemeChoice::System => system_dark,
        };
        // DWM uses the Windows app theme for Mica.
        let backdrop = if dark == system_dark && has_mica_backdrop(window) {
            rgba(0)
        } else {
            fluent_gpui::SystemMaterial::Mica
                .fallback(fluent_gpui::MaterialTokens::for_theme(!dark))
        };
        let accent = cached_system_accent(dark);
        if dark {
            let accent = accent.unwrap_or_else(|| rgb(0x60cdff));
            Self {
                light: !dark,
                backdrop,
                content_layer: rgba(0xffffff08),
                nav_selected: rgba(0xffffff12),
                text: rgb(0xffffff),
                secondary: rgb(0xc8c8c8),
                stroke: rgba(0xffffff16),
                surface: rgba(0xffffff0e),
                inset: rgb(0x262626),
                accent,
                on_accent: rgb(0x111111),
                selection: accent.alpha(0.18),
                track: rgb(0x999999),
                error: rgb(0xffb4aa),
                hover: rgba(0xffffff20),
            }
        } else {
            let accent = accent.unwrap_or_else(|| rgb(0x005fb8));
            Self {
                light: !dark,
                backdrop,
                content_layer: rgba(0xffffff52),
                nav_selected: rgba(0x0000000b),
                text: rgb(0x1b1b1b),
                secondary: rgb(0x505050),
                stroke: rgba(0x00000018),
                surface: rgba(0xffffff8c),
                inset: rgb(0xebebeb),
                accent,
                on_accent: rgb(0xffffff),
                selection: accent.alpha(0.13),
                track: rgb(0x858585),
                error: rgb(0xa4262c),
                hover: rgba(0xffffff70),
            }
        }
    }

    pub(crate) fn card(self) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_2()
            .rounded(px(4.))
            .border_1()
            .border_color(self.stroke)
            .bg(self.surface)
            .p(px(16.))
    }

    pub(super) fn control_row(
        self,
        leading: impl IntoElement,
        title: impl Into<SharedString>,
        description: Option<SharedString>,
    ) -> fluent_gpui::SettingsCard {
        let title = title.into();
        let card = fluent_gpui::SettingsCard::new(title.clone(), title)
            .header_icon(leading)
            .light_theme(self.light);
        if let Some(description) = description {
            card.description(description)
        } else {
            card
        }
    }

    pub(super) fn control_card(self, row: fluent_gpui::SettingsCard) -> Div {
        div().flex_shrink_0().w_full().child(row)
    }

    pub(crate) fn muted(self) -> Div {
        div()
            .font_family("Segoe UI Variable Small")
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(self.secondary)
    }

    pub(crate) fn button(
        self,
        id: impl Into<ElementId>,
        label: &str,
        enabled: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> fluent_gpui::Button {
        self.styled_button(id, ButtonStyle::Standard, enabled, on_click)
            .label(label.to_owned())
    }

    pub(crate) fn styled_button(
        self,
        id: impl Into<ElementId>,
        style: ButtonStyle,
        enabled: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> fluent_gpui::Button {
        fluent_gpui::Button::new(id, "")
            .variant(style)
            .theme(self.button_theme())
            .enabled(enabled)
            .on_click(on_click)
    }

    pub(super) fn button_theme(self) -> fluent_gpui::ButtonTheme {
        (if self.light {
            fluent_gpui::ButtonTheme::light()
        } else {
            fluent_gpui::ButtonTheme::dark()
        })
        .with_accent(self.accent)
    }

    pub(super) fn navigation_theme(self) -> fluent_gpui::NavigationTheme {
        fluent_gpui::NavigationTheme {
            // Preserve the theme RGB for Fluent's light/dark detection and overlay pane.
            pane: fluent_gpui::MaterialTokens::for_theme(self.light)
                .base
                .alpha(self.backdrop.a),
            content: self.content_layer,
            content_border: self.stroke,
            text: self.text,
            hover: self.hover,
            selected: self.nav_selected,
            accent: self.accent,
        }
    }
}

fn cached_system_accent(dark: bool) -> Option<Rgba> {
    const ACCENT_TTL: Duration = Duration::from_secs(2);
    thread_local! {
        static CACHE: RefCell<Option<(bool, Instant, Option<Rgba>)>> = const { RefCell::new(None) };
    }
    let now = Instant::now();
    CACHE.with(|cache| {
        if let Some((cached_dark, at, color)) = *cache.borrow()
            && cached_dark == dark
            && now.saturating_duration_since(at) < ACCENT_TTL
        {
            return color;
        }
        // Drop the WinRT object while the Windows UI thread still owns its
        // COM apartment; a TLS destructor can run after GPUI shuts it down.
        let which = if dark {
            UIColorType::AccentLight2
        } else {
            UIColorType::AccentDark1
        };
        let color = UISettings::new()
            .and_then(|settings| settings.GetColorValue(which))
            .ok()
            .map(|color| rgb(u32::from_be_bytes([0, color.R, color.G, color.B])));
        *cache.borrow_mut() = Some((dark, now, color));
        color
    })
}

fn has_mica_backdrop(window: &Window) -> bool {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return false;
    };
    let hwnd = HWND(handle.hwnd.get() as *mut _);
    let mut backdrop = DWM_SYSTEMBACKDROP_TYPE::default();
    // SAFETY: The window is live and the destination matches the DWM attribute type.
    let result = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&mut backdrop as *mut DWM_SYSTEMBACKDROP_TYPE).cast(),
            size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        )
    };
    result.is_ok() && backdrop == DWMSBT_MAINWINDOW
}

pub(crate) fn icon(glyph: &'static str, size: f32) -> Div {
    div()
        .flex_shrink_0()
        .font(ICON_FONT.clone())
        .text_size(px(size))
        .line_height(px(size))
        .child(glyph)
}

pub(crate) fn in_use_badge(theme: Theme, font_size: f32) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .gap_1()
        .items_center()
        .text_size(px(font_size))
        .line_height(px(font_size + 4.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.accent)
        .child(icon(ICON_CHECK, font_size.min(14.)))
        .child("In use")
}

pub(crate) fn page_title(title: &str) -> Div {
    div()
        .font_family("Segoe UI Variable Display")
        .text_size(px(28.))
        .line_height(px(36.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.to_owned())
}

pub(super) fn page(title: &str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(page_title(title).mb_2())
}

pub(super) fn section_title(title: &str) -> Div {
    div()
        .font_family("Segoe UI Variable Display")
        .text_size(px(20.))
        .line_height(px(28.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.to_owned())
}
