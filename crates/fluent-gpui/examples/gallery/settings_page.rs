//! Port of WinUI Gallery v3.0.4 Pages/SettingsPage.xaml and its code-behind.
//! The page owns Gallery preferences; it never modifies the DisplayRig app.
use std::path::{Path, PathBuf};

use fluent_gpui::{
    Button, ButtonTheme, ButtonVariant, ComboBox, ComboBoxItem, ContentDialog, DialogAction,
    PaneDisplayMode, ScrollViewer, SettingsCard, SettingsContentAlignment, SettingsExpander,
    ToggleSwitch,
};
use gpui::{
    AnyElement, ClipboardItem, Context, Div, FontWeight, IntoElement, Window, WindowAppearance,
    div, prelude::*, px, rgba,
};

use super::{Gallery, combo_box_theme, home, microsoft_icon};

const PAGE_MARGIN: f32 = 36.;
const PAGE_MAX_WIDTH: f32 = 1064.;
const TOP_MARGIN: f32 = 24.;
const CARD_SPACING: f32 = 4.;
const CLONE_COMMAND: &str = "git clone https://github.com/bmrc01/displayrig";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ThemeChoice {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemeChoice {
    fn index(self) -> usize {
        match self {
            Self::Light => 0,
            Self::Dark => 1,
            Self::System => 2,
        }
    }
    fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Light,
            1 => Self::Dark,
            _ => Self::System,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClearList {
    Recent,
    Favorites,
}

#[derive(Default)]
pub(super) struct Settings {
    file: Option<PathBuf>,
    theme: ThemeChoice,
    navigation_top: bool,
    // ElementSoundPlayer settings in WinUI apply to the current process.
    sound: bool,
    confirmation: Option<ClearList>,
}

impl Settings {
    pub(super) fn load() -> Self {
        let file = (!cfg!(test))
            .then(|| std::env::var_os("LOCALAPPDATA"))
            .flatten()
            .map(|p| {
                PathBuf::from(p)
                    .join("FluentGpuiGallery")
                    .join("preferences-v1")
            });
        let mut state = file
            .as_ref()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .map(|text| Self::decode(&text))
            .unwrap_or_default();
        state.file = file;
        state
    }

    fn decode(text: &str) -> Self {
        let mut state = Self::default();
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            match (key, value) {
                ("theme", "light") => state.theme = ThemeChoice::Light,
                ("theme", "dark") => state.theme = ThemeChoice::Dark,
                ("theme", "system") => state.theme = ThemeChoice::System,
                ("navigation", "top") => state.navigation_top = true,
                ("navigation", "left") => state.navigation_top = false,
                _ => {}
            }
        }
        state
    }

    fn encode(&self) -> String {
        let theme = ["light", "dark", "system"][self.theme.index()];
        let navigation = if self.navigation_top { "top" } else { "left" };
        format!("theme={theme}\nnavigation={navigation}\n")
    }

    fn persist(&self) {
        fn save(path: &Path, text: &str) -> std::io::Result<()> {
            let Some(parent) = path.parent() else {
                return Ok(());
            };
            std::fs::create_dir_all(parent)?;
            let temp = path.with_extension(format!("tmp-{}", std::process::id()));
            std::fs::write(&temp, text)?;
            std::fs::rename(temp, path)
        }
        if let Some(path) = self.file.as_ref() {
            let _ = save(path, &self.encode());
        }
    }

    pub(super) fn light(&self, window: &Window) -> bool {
        match self.theme {
            ThemeChoice::Light => true,
            ThemeChoice::Dark => false,
            ThemeChoice::System => matches!(
                window.appearance(),
                WindowAppearance::Light | WindowAppearance::VibrantLight
            ),
        }
    }

    pub(super) fn top(&self) -> bool {
        self.navigation_top
    }

    pub(super) fn pane_mode(&self) -> PaneDisplayMode {
        if self.top() {
            PaneDisplayMode::Top
        } else {
            PaneDisplayMode::Auto
        }
    }

    pub(super) fn play_invoke(&self) {
        if !self.sound {
            return;
        }
        #[cfg(windows)]
        {
            #[link(name = "winmm")]
            unsafe extern "system" {
                fn PlaySoundW(sound: *const u16, module: isize, flags: u32) -> i32;
            }
            const ASYNC: u32 = 0x0001;
            const NODEFAULT: u32 = 0x0002;
            const ALIAS: u32 = 0x0001_0000;
            let name: Vec<u16> = "SystemNotification\0".encode_utf16().collect();
            // SND_ALIAS passes a system sound name (not a file); the call is nonblocking.
            unsafe { PlaySoundW(name.as_ptr(), 0, ASYNC | NODEFAULT | ALIAS) };
        }
    }
}

fn section(text: &'static str) -> Div {
    div()
        .mt(px(30.))
        .ml(px(1.))
        .mb(px(6.))
        .text_size(px(14.))
        .line_height(px(20.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn link(id: &'static str, label: &'static str, url: &'static str, theme: ButtonTheme) -> Button {
    Button::new(id, label)
        .theme(theme)
        .variant(ButtonVariant::Subtle)
        .customize(move |element| element.text_color(theme.accent.background))
        .on_click(move |_, _, cx| cx.open_url(url))
}

pub(super) fn render(view: &Gallery, cx: &Context<Gallery>) -> AnyElement {
    let light = view.light;
    let combo_theme = combo_box_theme(light);
    let button_theme = if light {
        ButtonTheme::light()
    } else {
        ButtonTheme::dark()
    }
    .with_accent(combo_theme.accent);
    let secondary = rgba(if light { 0x0000009e } else { 0xffffffc5 });
    let theme_changed = cx.listener(|view, index: &usize, window, cx| {
        view.settings.theme = ThemeChoice::from_index(*index);
        view.settings.persist();
        view.light = view.settings.light(window);
        view.native_material = view.material.apply(window, view.light);
        cx.notify();
    });
    let location_changed = cx.listener(|view, index: &usize, _window, cx| {
        let top = *index == 1;
        if top != view.settings.top() {
            view.settings.navigation_top = top;
            view.settings.persist();
            cx.notify();
        }
    });
    let sound_changed = cx.listener(|view, on: &bool, _window, cx| {
        view.settings.sound = *on;
        view.settings.play_invoke();
        cx.notify();
    });
    let preferences = div()
        .flex().flex_col().gap(px(CARD_SPACING)).max_w(px(PAGE_MAX_WIDTH)).w_full().mx_auto()
        .pb(px(PAGE_MARGIN))
        .child(section("Appearance & behavior"))
        .child(SettingsCard::new("gallery-settings-theme", "App theme")
            .description("Select which app theme to display").header_icon(microsoft_icon("\u{e790}"))
            .light_theme(light).content(ComboBox::new("gallery-theme-options", "App theme")
                .show_header(false).width(px(172.)).theme(combo_theme)
                .items(["Light", "Dark", "Use system setting"].into_iter().enumerate().map(|(i, s)| ComboBoxItem::new(i, s)))
                .selected(Some(view.settings.theme.index()))
                .on_selection_changed(move |i, window, cx| theme_changed(&i, window, cx))))
        .child(SettingsCard::new("gallery-settings-navigation", "Navigation style")
            .header_icon(microsoft_icon("\u{f594}")).light_theme(light)
            .content(ComboBox::new("gallery-navigation-options", "Navigation style")
                .show_header(false).width(px(SettingsCard::INPUT_MIN_WIDTH)).theme(combo_theme)
                .items(["Left", "Top"].into_iter().enumerate().map(|(i, s)| ComboBoxItem::new(i, s)))
                .selected(Some(usize::from(view.settings.top())))
                .on_selection_changed(move |i, window, cx| location_changed(&i, window, cx))))
        .child(SettingsExpander::new("gallery-settings-sound", "Sound")
            .description("Controls provide audible feedback").header_icon(microsoft_icon("\u{ec4f}"))
            .light_theme(light)
            .content(ToggleSwitch::new("gallery-sound-toggle", "").state_labels("Off","On")
                .light_theme(light).with_accent(combo_theme.accent).on(view.settings.sound)
                .on_changed(move |on, window, cx| sound_changed(&on, window, cx)))
            .item(SettingsCard::new("gallery-settings-spatial", "Enable Spatial Audio")
                .light_theme(light)
                .description_element(div().ml(px(-12.)).child(link(
                    "gallery-sound-help",
                    "Learn more about enabling sounds in your app",
                    "https://learn.microsoft.com/windows/apps/design/style/sound",
                    button_theme,
                )))
                .content(ToggleSwitch::new("gallery-spatial-toggle", "")
                    .state_labels("Off", "On")
                    .light_theme(light)
                    .enabled(false))))
        .child(SettingsCard::new("gallery-settings-samples", "Manage samples")
            .description("Clear your recent or favorite samples").header_icon(microsoft_icon("\u{e8a9}")).light_theme(light)
            .content(div().flex().flex_wrap().gap(px(8.))
                .child(clear_button(ClearList::Recent, view.home.has_recents(), button_theme, cx))
                .child(clear_button(ClearList::Favorites, view.home.has_favorites(), button_theme, cx))))
        .child(section("About"))
        .child(SettingsExpander::new("gallery-settings-about", "Fluent GPUI Gallery")
            .description("A showcase for the Fluent GPUI components.")
            .bitmap_header_icon(home::brand_mark()).light_theme(light)
            .content(div().text_color(secondary).child(env!("CARGO_PKG_VERSION")))
            .item(SettingsCard::new("gallery-settings-clone", "To clone this repository")
                .action_icon(microsoft_icon("\u{e8c8}")).light_theme(light)
                .content(div().font_family("Consolas").text_color(secondary).child(CLONE_COMMAND))
                .on_click(|_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(CLONE_COMMAND.into()))))
            .item(SettingsCard::new("gallery-settings-issues", "File a bug or request new sample")
                .action_icon(microsoft_icon("\u{e8a7}")).light_theme(light)
                .on_click(|_, _, cx| cx.open_url("https://github.com/bmrc01/displayrig/issues/new/choose")))
            .item(SettingsCard::new("gallery-settings-dependencies", "Dependencies & references")
                .light_theme(light).content_alignment(SettingsContentAlignment::Vertical)
                .content(div().flex().flex_col().items_start().ml(px(-12.))
                    .children([
                        ("gallery-link-gpui", "GPUI", "https://gpui.rs/"),
                        ("gallery-link-winui", "WinUI 3", "https://aka.ms/winui"),
                        ("gallery-link-toolkit", "Windows Community Toolkit", "https://aka.ms/toolkit/windows"),
                        ("gallery-link-winui-gallery", "WinUI Gallery", "https://github.com/microsoft/WinUI-Gallery"),
                    ].into_iter().map(|(id, label, url)| link(id, label, url, button_theme)))))
            .item(SettingsCard::new("gallery-settings-license", "THIS CODE AND INFORMATION IS PROVIDED 'AS IS' WITHOUT WARRANTY OF ANY KIND, EITHER EXPRESSED OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE IMPLIED WARRANTIES OF MERCHANTABILITY AND/OR FITNESS FOR A PARTICULAR PURPOSE.")
                .light_theme(light).content_alignment(SettingsContentAlignment::Vertical)
                .content(div().ml(px(-12.)).child(link("gallery-link-license", "Licenses and attribution",
                    "https://github.com/bmrc01/displayrig/tree/main/crates/fluent-gpui", button_theme)))));

    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .w_full()
                .px(px(PAGE_MARGIN))
                .pt(px(TOP_MARGIN))
                .flex_shrink_0()
                .child(
                    div()
                        .w_full()
                        .max_w(px(PAGE_MAX_WIDTH))
                        .mx_auto()
                        .text_size(px(28.))
                        .line_height(px(36.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Settings"),
                ),
        )
        .child(
            div().w_full().flex_1().min_h_0().relative().child(
                ScrollViewer::new(
                    "gallery-settings-scroll",
                    div().w_full().px(px(PAGE_MARGIN)).child(preferences),
                )
                .light_theme(light)
                .label("Settings"),
            ),
        )
        .children(
            view.settings
                .confirmation
                .map(|list| confirmation(list, light, button_theme, cx)),
        )
        .into_any_element()
}

fn clear_button(
    list: ClearList,
    enabled: bool,
    theme: ButtonTheme,
    cx: &Context<Gallery>,
) -> Button {
    let (id, label) = match list {
        ClearList::Recent => ("gallery-clear-recents", "Clear recents"),
        ClearList::Favorites => ("gallery-remove-favorites", "Remove favorites"),
    };
    Button::new(id, label)
        .theme(theme)
        .enabled(enabled)
        .customize(move |el| el.min_w(px(120.)).debug_selector(move || id.into()))
        .on_click(cx.listener(move |view, _: &gpui::ClickEvent, _, cx| {
            view.settings.confirmation = Some(list);
            cx.notify();
        }))
}

fn finish_confirmation(
    settings: &mut Settings,
    home: &mut home::Home,
    list: ClearList,
    action: DialogAction,
) {
    if action == DialogAction::Primary {
        match list {
            ClearList::Recent => home.clear_recents(),
            ClearList::Favorites => home.clear_favorites(),
        }
    }
    settings.confirmation = None;
}

fn confirmation(
    list: ClearList,
    light: bool,
    theme: ButtonTheme,
    cx: &Context<Gallery>,
) -> ContentDialog {
    let (title, label, message) = match list {
        ClearList::Recent => (
            "Clear recently visited samples?",
            "Clear",
            "This will remove all samples from your recent history.",
        ),
        ClearList::Favorites => (
            "Remove all favorites?",
            "Remove",
            "This will unfavorite all your samples.",
        ),
    };
    let action = cx.listener(move |view, action: &DialogAction, _, cx| {
        finish_confirmation(&mut view.settings, &mut view.home, list, *action);
        cx.notify();
    });
    ContentDialog::new(
        "settings-confirm-clear",
        title,
        message,
        move |a, window, cx| action(&a, window, cx),
    )
    .labels(label, "Cancel")
    .default_button(DialogAction::Primary)
    .button_theme(theme)
    .light_theme(light)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_persist_only_theme_and_orientation() {
        let settings = Settings {
            theme: ThemeChoice::Dark,
            navigation_top: true,
            sound: true,
            confirmation: Some(ClearList::Favorites),
            ..Settings::default()
        };
        let parsed = Settings::decode(&settings.encode());
        assert_eq!(parsed.theme, ThemeChoice::Dark);
        assert_eq!(parsed.pane_mode(), PaneDisplayMode::Top);
        assert!(!parsed.sound && parsed.confirmation.is_none());
    }

    #[test]
    fn absent_or_unknown_preferences_keep_system_theme_and_auto_pane() {
        let settings = Settings::decode("theme=sepia\nnavigation=other\n");
        assert_eq!(settings.theme, ThemeChoice::System);
        assert_eq!(settings.pane_mode(), PaneDisplayMode::Auto);
    }

    #[cfg(feature = "visual-fixture")]
    #[gpui::test]
    fn settings_clear_button_opens_confirmation(gpui_cx: &mut gpui::TestAppContext) {
        use super::super::Page;
        gpui_cx.update(|cx| cx.set_reduce_motion(true));
        let (view, cx) = gpui_cx.add_window_view(|window, cx| Gallery::new(window, cx));
        cx.simulate_resize(gpui::size(px(1260.), px(940.)));
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.home.visit(Page::Button);
                view.navigate(Page::Settings, cx);
            });
        });
        cx.run_until_parked();

        let clear = cx
            .debug_bounds("gallery-clear-recents")
            .expect("clear recents button");
        cx.simulate_click(clear.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        assert!(cx.update(|_, cx| {
            let state = view.read(cx);
            state.home.has_recents() && state.settings.confirmation == Some(ClearList::Recent)
        }));
    }

    #[test]
    fn cancelling_keeps_recents_and_accepting_clears_them() {
        use super::super::Page;
        let mut state = Settings::default();
        let mut home = home::Home::default();
        home.visit(Page::Button);
        state.confirmation = Some(ClearList::Recent);
        finish_confirmation(
            &mut state,
            &mut home,
            ClearList::Recent,
            DialogAction::Close,
        );
        assert!(state.confirmation.is_none() && home.has_recents());
        state.confirmation = Some(ClearList::Recent);
        finish_confirmation(
            &mut state,
            &mut home,
            ClearList::Recent,
            DialogAction::Primary,
        );
        assert!(state.confirmation.is_none() && !home.has_recents());
    }
}
