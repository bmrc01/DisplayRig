//! Profile draft, save flow and editor page.
mod arrangement;
mod display_settings;

use std::collections::BTreeMap;

use crate::app::theme::{ButtonStyle, Theme, page_title};
use crate::app::{DisplayPanel, ShortcutAction, ShortcutTarget};
use crate::displays::{self, Display, VideoMode};
use crate::profiles::arrangement::{Draft, Rect, snap};
use crate::profiles::{DesktopMode, DisplaySettings, Layout, Orientation, Profiles, RefreshRate};
use crate::shortcuts::Chord;
use anyhow::{Result, ensure};
use gpui::{Context, Div, Window, div, prelude::*, px};

pub(in crate::app) struct Editor {
    initial: (String, Layout),
    draft: Draft,
    // An explicit clear is staged as Some(None).
    shortcut_change: Option<Option<Chord>>,
    modes: BTreeMap<String, Vec<VideoMode>>,
    drop_target: Option<Rect>,
}

#[derive(Clone, Copy)]
enum Change {
    Orientation(Orientation),
    Resolution(u32, u32),
    Scale(Option<u32>),
    Hdr(Option<bool>),
    Refresh(Option<(RefreshRate, bool)>),
}

pub(in crate::app) fn format_refresh_rate(rate: RefreshRate) -> String {
    let hz = rate.hz();
    let centihertz = (hz * 100.0).round() as u64;
    if centihertz.is_multiple_of(100) {
        tr!("frequency", rate = centihertz / 100)
    } else {
        tr!("frequency", rate = crate::i18n::decimal(hz))
    }
}

fn nominal_matches(nominal: RefreshRate, precise: RefreshRate) -> bool {
    let (n, p) = (nominal.hz(), precise.hz());
    // GDI truncates fractional timings to their integer floor (e.g. 59.94 -> 59, 165.153 -> 165).
    (p - n).abs() < 0.05 || p.floor() == n
}

fn current_profile_layout() -> Result<Layout> {
    let mut layout = displays::current_layout()?;
    for settings in layout.values_mut() {
        settings.hdr_enabled = None;
    }
    Ok(layout)
}

impl Editor {
    pub(in crate::app) fn dirty(&self, profiles: Option<&Profiles>) -> bool {
        self.initial.0 != self.draft.name
            || self.initial.1 != self.draft.layout
            || self
                .shortcut_change
                .is_some_and(|change| change != self.saved_shortcut(profiles))
    }

    pub(in crate::app) fn shortcut_action(&self) -> ShortcutAction {
        ShortcutAction::Profile(self.draft.original_name.clone().unwrap_or_default())
    }

    fn saved_shortcut(&self, profiles: Option<&Profiles>) -> Option<Chord> {
        let name = self.draft.original_name.as_ref()?;
        profiles?.shortcuts.profiles.get(name).copied()
    }

    fn new(
        mut draft: Draft,
        mut modes: BTreeMap<String, Vec<VideoMode>>,
        displays: &[Display],
        profiles: &Profiles,
    ) -> Self {
        let mut remembered = Layout::new();
        for display in displays.iter().filter(|display| display.active) {
            let settings = display.settings;
            if let Some(mode) = settings.mode {
                remembered.insert(display.id.clone(), settings);
                if let Some(rate) = settings.refresh_rate {
                    modes
                        .entry(display.id.clone())
                        .or_default()
                        .push(VideoMode {
                            width: mode.width,
                            height: mode.height,
                            rate,
                            nominal: settings.nominal_refresh_rate,
                        });
                }
            }
        }
        // Saved layouts can seed an inactive display, but don't advertise capabilities.
        for layout in profiles.entries.values() {
            for (id, settings) in layout {
                if settings.mode.is_some() {
                    remembered.entry(id.clone()).or_insert(*settings);
                }
            }
        }

        let mut next_x = draft
            .rectangles()
            .values()
            .map(|rect| rect.right())
            .max()
            .unwrap_or(0);
        for (id, settings) in &mut draft.layout {
            if settings.mode.is_none()
                && let Some(mut seed) = default_settings(id, &remembered, &modes)
            {
                let mode = seed.mode.as_mut().unwrap();
                (mode.x, mode.y) = (next_x, 0);
                settings.mode = seed.mode;
                settings.orientation = settings.orientation.or(seed.orientation);
                if settings.refresh_rate.is_none() {
                    settings.refresh_rate = seed.refresh_rate;
                    settings.nominal_refresh_rate = seed.nominal_refresh_rate;
                }
                next_x += settings.resolution().map_or(0, |(width, _)| width as i32);
            }
        }
        for display in displays {
            if !draft.layout.contains_key(&display.id)
                && let Some(seed) = default_settings(&display.id, &remembered, &modes)
            {
                draft.disabled.insert(
                    display.id.clone(),
                    DisplaySettings {
                        hdr_enabled: None,
                        ..seed
                    },
                );
            }
        }
        draft.selected = draft
            .primary()
            .or_else(|| draft.layout.keys().next().map(String::as_str))
            .map(str::to_owned);
        Self {
            initial: (draft.name.clone(), draft.layout.clone()),
            draft,
            shortcut_change: None,
            modes,
            drop_target: None,
        }
    }

    fn select(&mut self, id: &str) {
        self.draft.selected = Some(id.to_owned());
    }

    fn enable(&mut self, id: &str, position: Option<Rect>) {
        let Some(mut settings) = self.draft.disabled.remove(id) else {
            return;
        };
        if let Some(mode) = settings.mode.as_mut() {
            let rect = position.or_else(|| {
                let others: Vec<_> = self.draft.rectangles().into_values().collect();
                let anchor = self
                    .draft
                    .primary()
                    .and_then(|id| self.draft.layout.get(id))
                    .and_then(|settings| Rect::from_settings(*settings));
                let (x, y) = anchor.map_or((0, 0), |rect| (rect.right(), rect.y));
                let mut next = Rect::from_settings(DisplaySettings {
                    mode: Some(*mode),
                    ..settings
                })?;
                (next.x, next.y) = (x, y);
                snap(next, &others, 12)
            });
            if let Some(rect) = rect {
                (mode.x, mode.y) = (rect.x, rect.y);
            }
        }
        self.draft.layout.insert(id.to_owned(), settings);
        self.draft.repair();
        self.select(id);
    }

    fn disable(&mut self, id: &str) -> Result<()> {
        ensure!(self.draft.layout.len() > 1, tr!("keep_one"));
        if let Some(settings) = self.draft.layout.remove(id) {
            self.draft.disabled.insert(id.to_owned(), settings);
            self.draft.repair();
        }
        self.draft.selected = self
            .draft
            .primary()
            .or_else(|| self.draft.layout.keys().next().map(String::as_str))
            .map(str::to_owned);
        Ok(())
    }

    fn change(&mut self, id: &str, change: Change) {
        let Some(settings) = self.draft.layout.get_mut(id) else {
            return;
        };
        let mut repair = true;
        match change {
            Change::Orientation(orientation) => settings.orientation = Some(orientation),
            Change::Resolution(width, height) => {
                if let Some(mode) = settings.mode.as_mut() {
                    (mode.width, mode.height) = (width, height);
                    let supports_rate = self.modes.get(id).is_some_and(|modes| {
                        modes.iter().any(|choice| {
                            (choice.width, choice.height) == (width, height)
                                && settings.refresh_rate.is_some_and(|rate| {
                                    match (choice.nominal, settings.nominal_refresh_rate) {
                                        (true, false) => nominal_matches(choice.rate, rate),
                                        (false, true) => nominal_matches(rate, choice.rate),
                                        _ => (choice.rate.hz() - rate.hz()).abs() < 0.001,
                                    }
                                })
                        })
                    });
                    if !supports_rate {
                        settings.refresh_rate = None;
                        settings.nominal_refresh_rate = false;
                    }
                }
            }
            Change::Hdr(enabled) => {
                settings.hdr_enabled = enabled;
                repair = false;
            }
            Change::Scale(percent) => {
                settings.scale_percent = percent;
                if let Some(mode) = settings.mode {
                    // Mirrored displays share a Windows desktop source and its DPI.
                    for settings in self.draft.layout.values_mut() {
                        if settings.mode == Some(mode) {
                            settings.scale_percent = percent;
                        }
                    }
                }
                repair = false;
            }
            Change::Refresh(refresh) => {
                settings.refresh_rate = refresh.map(|(rate, _)| rate);
                settings.nominal_refresh_rate = refresh.is_some_and(|(_, nominal)| nominal);
                repair = false;
            }
        }
        if repair {
            self.draft.repair();
        }
    }
}

fn default_settings(
    id: &str,
    remembered: &Layout,
    modes: &BTreeMap<String, Vec<VideoMode>>,
) -> Option<DisplaySettings> {
    remembered.get(id).copied().or_else(|| {
        let preferred = modes.get(id)?.first()?;
        Some(DisplaySettings {
            orientation: Some(Orientation::Landscape),
            mode: Some(DesktopMode {
                width: preferred.width,
                height: preferred.height,
                x: 0,
                y: 0,
            }),
            refresh_rate: Some(preferred.rate),
            nominal_refresh_rate: preferred.nominal,
            ..Default::default()
        })
    })
}

impl DisplayPanel {
    pub(super) fn editor_is_primary(editor: &Editor, id: &str) -> bool {
        editor
            .draft
            .layout
            .get(id)
            .is_some_and(|settings| settings.mode.is_some_and(DesktopMode::is_primary))
    }

    pub(super) fn editor_can_make_primary(editor: &Editor, id: &str) -> bool {
        editor
            .draft
            .layout
            .get(id)
            .is_some_and(|settings| settings.mode.is_some_and(|mode| !mode.is_primary()))
    }

    pub(super) fn editor_can_disable(editor: &Editor, id: &str) -> bool {
        editor.draft.layout.contains_key(id) && editor.draft.layout.len() > 1
    }

    pub(super) fn editor_make_primary(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.busy || self.switching {
            return;
        }
        if let Some(editor) = &mut self.editor
            && Self::editor_can_make_primary(editor, id)
        {
            editor.draft.make_primary(id);
            self.status.clear();
            cx.notify();
        }
    }

    pub(super) fn editor_disable_display(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.busy || self.switching {
            return;
        }
        if let Some(editor) = &mut self.editor
            && Self::editor_can_disable(editor, id)
        {
            match editor.disable(id) {
                Ok(()) => self.status.clear(),
                Err(error) => self.report_error(error),
            }
            cx.notify();
        }
    }

    pub(in crate::app) fn is_editing_profile(&self, name: &str) -> bool {
        self.editor
            .as_ref()
            .and_then(|editor| editor.draft.original_name.as_deref())
            == Some(name)
    }

    pub(in crate::app) fn stage_profile_shortcut(&mut self, chord: Option<Chord>) -> Result<()> {
        if let Some(editor) = &mut self.editor {
            if let Some(chord) = chord
                && let Some(profiles) = &self.profiles
            {
                profiles
                    .shortcuts
                    .validate_binding(&editor.shortcut_action(), chord)?;
            }
            let saved = editor.saved_shortcut(self.profiles.as_ref());
            editor.shortcut_change = (chord != saved).then_some(chord);
        }
        Ok(())
    }

    #[cfg(debug_assertions)]
    pub(in crate::app) fn open_store_editor(
        &mut self,
        name: &str,
        modes: BTreeMap<String, Vec<VideoMode>>,
        cx: &mut Context<Self>,
    ) {
        assert!(self.preview_mock);
        let layout = self
            .profiles
            .as_ref()
            .and_then(|profiles| profiles.entries.get(name))
            .cloned()
            .or_else(|| self.active.clone())
            .expect("store fixture layout");
        self.editor = Some(Editor::new(
            Draft {
                name: name.to_owned(),
                original_name: Some(name.to_owned()),
                layout,
                ..Default::default()
            },
            modes,
            &self.displays,
            self.profiles.as_ref().expect("store fixture profiles"),
        ));
        cx.notify();
    }

    #[cfg(any(test, debug_assertions))]
    pub(in crate::app) fn benchmark_open_editor(&mut self, cx: &mut Context<Self>) {
        assert!(self.preview_mock);
        self.editor = Some(Editor::new(
            Draft {
                layout: self.active.clone().expect("fixture layout"),
                ..Default::default()
            },
            BTreeMap::new(),
            &self.displays,
            self.profiles.as_ref().expect("fixture profiles"),
        ));
        cx.notify();
    }

    #[cfg(test)]
    pub(in crate::app) fn benchmark_open_profile_name(&mut self, cx: &mut Context<Self>) {
        assert!(self.preview_mock);
        self.ask_name(true, cx);
    }

    pub(in crate::app) fn open_editor(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        let layout = if let Some(name) = &name {
            self.profiles
                .as_ref()
                .and_then(|profiles| profiles.entries.get(name))
                .cloned()
        } else {
            self.active.clone()
        };
        let Some(layout) = layout else { return };
        self.dismiss_transient_overlays();
        self.work(
            tr!("reading_modes"),
            move || {
                Ok((
                    displays::editor_modes()?,
                    if name.is_none() {
                        current_profile_layout()?
                    } else {
                        layout
                    },
                    name,
                ))
            },
            |panel, (modes, layout, name), _| {
                if let Some(profiles) = &panel.profiles {
                    panel.shortcut_edit_error = None;
                    panel.editor = Some(Editor::new(
                        Draft {
                            name: name.clone().unwrap_or_default(),
                            original_name: name,
                            layout,
                            ..Default::default()
                        },
                        modes,
                        &panel.displays,
                        profiles,
                    ));
                }
            },
            cx,
        );
    }

    fn ask_name(&mut self, save: bool, cx: &mut Context<Self>) {
        let Some(value) = self.editor.as_ref().map(|editor| editor.draft.name.clone()) else {
            return;
        };
        if self.profile_name.is_none() {
            self.dismiss_transient_overlays();
            let field = cx.new(|cx| {
                fluent_gpui::TextBox::new(value, cx)
                    .header(tr!("profile_name"))
                    .placeholder(tr!("name_placeholder"))
            });
            cx.observe(&field, |_, _, cx| cx.notify()).detach();
            self.profile_name = Some((field, save));
            cx.notify();
        }
    }

    pub(in crate::app) fn profile_name_dialog(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<fluent_gpui::ContentDialog> {
        use gpui::Focusable;
        let (field, save) = self.profile_name.as_ref()?;
        let save = *save;
        let text = field.read(cx).text().trim();
        let valid = !text.is_empty() && text.encode_utf16().count() <= 80;
        let too_long = text.encode_utf16().count() > 80;
        let focus = field.read(cx).focus_handle(cx);
        let owner = cx.entity().downgrade();
        let content = div().w(px(320.)).child(field.clone()).when(too_long, |el| {
            el.child(
                theme
                    .muted()
                    .mt_2()
                    .text_color(theme.error)
                    .child(tr!("name_limit")),
            )
        });
        Some(
            fluent_gpui::ContentDialog::new(
                ("profile-name", field.entity_id()),
                tr!("name_profile"),
                content,
                move |action, _, cx| {
                    let _ = owner.update(cx, |panel, cx| {
                        let Some((field, _)) = panel.profile_name.take() else {
                            return;
                        };
                        if action == fluent_gpui::DialogAction::Primary {
                            let name = field.read(cx).text().trim().to_owned();
                            if !name.is_empty()
                                && name.encode_utf16().count() <= 80
                                && let Some(editor) = &mut panel.editor
                            {
                                editor.draft.name = name;
                                if save {
                                    panel.save_editor(cx);
                                }
                            }
                        }
                        cx.notify();
                    });
                },
            )
            .labels(tr!("ok"), tr!("cancel"))
            .primary_enabled(valid)
            .default_button(fluent_gpui::DialogAction::Primary)
            .initial_focus(&focus)
            .button_theme(theme.button_theme())
            .light_theme(theme.light),
        )
    }

    fn save_editor(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.switching || self.shortcut_capture.is_some() {
            return;
        }
        let Some(editor) = &self.editor else { return };
        if editor.draft.name.is_empty() {
            self.ask_name(true, cx);
            return;
        }
        let name = editor.draft.name.clone();
        let original = editor.draft.original_name.clone();
        let layout = editor.draft.layout.clone();
        let shortcut_change = editor.shortcut_change;
        self.save_profile(name, original, move || Ok(layout), shortcut_change, cx);
    }

    pub(super) fn save_current_profile(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.switching || self.editor.is_some() {
            return;
        }
        self.save_profile(
            tr!("current_layout_name").into(),
            None,
            current_profile_layout,
            None,
            cx,
        );
    }

    fn save_profile(
        &mut self,
        name: String,
        original: Option<String>,
        layout: impl FnOnce() -> Result<Layout> + Send + 'static,
        shortcut_change: Option<Option<Chord>>,
        cx: &mut Context<Self>,
    ) {
        let shortcut_to_register = shortcut_change.flatten();
        // Keep the registered owner until the profile rename is saved.
        let registration_action =
            ShortcutAction::Profile(original.clone().unwrap_or_else(|| name.clone()));
        let message = tr!("saved", name = name);
        let saved_name = name.clone();
        let is_new = original.is_none();
        self.work(
            tr!("saving_profile"),
            move || {
                let layout = layout()?;
                let display_count = layout.len();
                let mut profiles = Profiles::load()?;
                let was_empty = profiles.entries.is_empty();
                if let Some(original) = original {
                    ensure!(
                        profiles.entries.contains_key(&original),
                        tr!("profile_not_found")
                    );
                    profiles.rename(&original, name.clone())?;
                } else {
                    ensure!(!profiles.entries.contains_key(&name), tr!("name_taken"));
                }
                if let Some(chord) = shortcut_change {
                    profiles
                        .shortcuts
                        .set(&ShortcutAction::Profile(name.clone()), chord)?;
                }
                if !profiles.order.is_empty() && !profiles.order.contains(&name) {
                    profiles.order.push(name.clone());
                }
                profiles.entries.insert(name, layout);
                if shortcut_to_register.is_none() {
                    profiles.save()?;
                }
                Ok((profiles, display_count, was_empty))
            },
            move |panel, (profiles, display_count, was_empty), cx| {
                if let Some(chord) = shortcut_to_register
                    && let Err(error) =
                        panel.save_with_shortcut(&profiles, &registration_action, chord)
                {
                    panel.report_error(error);
                    return;
                }
                crate::analytics::capture(
                    "profile_saved",
                    [
                        ("is_new", is_new.into()),
                        ("display_count", display_count.into()),
                        ("shortcut_changed", shortcut_change.is_some().into()),
                    ],
                );
                panel.profiles = Some(profiles);
                panel.sync_shortcuts();
                panel.editor = None;
                panel.status = message;
                if is_new && was_empty {
                    panel.show_first_profile_tip(saved_name, cx);
                }
            },
            cx,
        );
    }

    pub(in crate::app) fn editor_page(
        &self,
        editor: &Editor,
        content_width: f32,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let can_edit = !self.busy && !self.switching && self.shortcut_capture.is_none();
        let chord = editor
            .shortcut_change
            .unwrap_or_else(|| editor.saved_shortcut(self.profiles.as_ref()));
        let title = if editor.draft.name.is_empty() {
            tr!("new_profile")
        } else {
            &editor.draft.name
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .max_w_full()
                            .child(page_title(title).truncate())
                            .when(editor.dirty(self.profiles.as_ref()), |el| {
                                el.child(theme.muted().child(tr!("unsaved")))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(theme.button(
                                "editor-name",
                                if editor.draft.name.is_empty() {
                                    tr!("name_profile")
                                } else {
                                    tr!("rename")
                                },
                                can_edit,
                                cx.listener(|panel, _, _, cx| panel.ask_name(false, cx)),
                            ))
                            .child(theme.button(
                                "editor-cancel",
                                tr!("cancel"),
                                can_edit,
                                cx.listener(|panel, _, _, cx| {
                                    panel.cancel_editor(crate::app::DiscardAction::Cancel, cx);
                                }),
                            ))
                            .child(
                                theme
                                    .styled_button(
                                        "editor-save",
                                        ButtonStyle::Accent,
                                        can_edit && !editor.draft.layout.is_empty(),
                                        cx.listener(|panel, _, _, cx| panel.save_editor(cx)),
                                    )
                                    .label(tr!("save")),
                            ),
                    ),
            )
            .child(self.shortcut_row(ShortcutTarget::Profile, chord, theme, cx))
            .child(self.arrangement(editor, content_width, theme, cx))
            .child(self.disabled_displays(editor, theme, cx))
            .children(
                editor
                    .draft
                    .selected
                    .as_deref()
                    .map(|id| self.display_settings(editor, id, theme, window, cx)),
            )
    }

    fn display_name(&self, id: &str) -> String {
        self.displays
            .iter()
            .find(|display| display.id == id)
            .map_or_else(
                || {
                    id.split('#')
                        .nth(1)
                        .filter(|name| !name.is_empty())
                        .map_or_else(
                            || tr!("missing_display").into(),
                            |name| name.to_ascii_uppercase(),
                        )
                },
                |display| display.name.clone(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(x: i32) -> DisplaySettings {
        DisplaySettings {
            mode: Some(DesktopMode {
                width: 1920,
                height: 1080,
                x,
                y: 0,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn disabling_primary_moves_primary_to_another_active_display() -> Result<()> {
        let mut editor = Editor::new(
            Draft {
                layout: Layout::from([("main".into(), screen(0)), ("side".into(), screen(1920))]),
                disabled: Layout::from([("off".into(), screen(0))]),
                ..Default::default()
            },
            BTreeMap::new(),
            &[],
            &Profiles::default(),
        );

        editor.disable("main")?;

        assert!(!editor.draft.layout.contains_key("main"));
        assert!(editor.draft.disabled.contains_key("main"));
        assert!(editor.draft.disabled.contains_key("off"));
        assert_eq!(editor.draft.primary(), Some("side"));
        assert_eq!(editor.draft.selected.as_deref(), Some("side"));
        assert_eq!(editor.draft.layout["side"].mode.unwrap().x, 0);

        // Re-enabling the former primary must keep the new primary intact.
        editor.enable("main", None);
        assert_eq!(editor.draft.primary(), Some("side"));
        assert_eq!(editor.draft.layout["main"].mode.unwrap().x, 1920);
        Ok(())
    }

    #[test]
    fn disabling_middle_primary_promotes_active_display_and_closes_gap() -> Result<()> {
        let mut editor = Editor::new(
            Draft {
                layout: Layout::from([
                    ("left".into(), screen(-1920)),
                    ("main".into(), screen(0)),
                    ("right".into(), screen(1920)),
                ]),
                ..Default::default()
            },
            BTreeMap::new(),
            &[],
            &Profiles::default(),
        );

        editor.disable("main")?;

        assert_eq!(editor.draft.primary(), Some("left"));
        assert_eq!(editor.draft.selected.as_deref(), Some("left"));
        assert_eq!(editor.draft.layout["left"].mode.unwrap().x, 0);
        assert_eq!(editor.draft.layout["right"].mode.unwrap().x, 1920);
        Ok(())
    }

    #[test]
    fn cannot_disable_the_last_active_display() {
        let mut editor = Editor::new(
            Draft {
                layout: Layout::from([("main".into(), screen(0))]),
                ..Default::default()
            },
            BTreeMap::new(),
            &[],
            &Profiles::default(),
        );

        assert!(editor.disable("main").is_err());
        assert_eq!(editor.draft.primary(), Some("main"));
    }

    #[test]
    fn shared_editor_predicates_match_primary_and_last_display_rules() {
        let multi = Editor::new(
            Draft {
                layout: Layout::from([("main".into(), screen(0)), ("side".into(), screen(1920))]),
                ..Default::default()
            },
            BTreeMap::new(),
            &[],
            &Profiles::default(),
        );
        assert!(DisplayPanel::editor_is_primary(&multi, "main"));
        assert!(!DisplayPanel::editor_can_make_primary(&multi, "main"));
        assert!(DisplayPanel::editor_can_disable(&multi, "main"));

        assert!(!DisplayPanel::editor_is_primary(&multi, "side"));
        assert!(DisplayPanel::editor_can_make_primary(&multi, "side"));
        assert!(DisplayPanel::editor_can_disable(&multi, "side"));

        let single = Editor::new(
            Draft {
                layout: Layout::from([("main".into(), screen(0))]),
                ..Default::default()
            },
            BTreeMap::new(),
            &[],
            &Profiles::default(),
        );
        assert!(!DisplayPanel::editor_can_disable(&single, "main"));
    }
}
