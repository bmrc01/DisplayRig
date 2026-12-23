//! Profile persistence, compatibility with older files, and layout editing.
pub(crate) mod arrangement;
mod layout;
pub(crate) use layout::{
    DesktopMode, DisplaySettings, Layout, Orientation, RefreshRate, layout_matches,
    topology_matches,
};

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::shortcuts::ShortcutSettings;

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profiles {
    #[serde(deserialize_with = "read_entries")]
    pub entries: BTreeMap<String, Layout>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    #[serde(default, skip_serializing_if = "ShortcutSettings::is_default")]
    pub shortcuts: ShortcutSettings,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedDisplay {
    Detailed(DisplaySettings),
    Orientation(Option<Orientation>),
}

fn read_entries<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, Layout>, D::Error> {
    let entries = BTreeMap::<String, BTreeMap<String, SavedDisplay>>::deserialize(deserializer)?;
    Ok(entries
        .into_iter()
        .map(|(name, displays)| {
            (
                name,
                displays
                    .into_iter()
                    .map(|(id, saved)| {
                        let settings = match saved {
                            SavedDisplay::Detailed(settings) => settings,
                            SavedDisplay::Orientation(orientation) => DisplaySettings {
                                orientation,
                                ..Default::default()
                            },
                        };
                        (id, settings)
                    })
                    .collect(),
            )
        })
        .collect())
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ProfileFile {
    Named(Profiles),
    Legacy {
        slots: [Option<BTreeSet<String>>; 3],
    },
}

impl Profiles {
    pub fn ordered(&self) -> Vec<(&String, &Layout)> {
        let mut remaining: BTreeMap<_, _> = self.entries.iter().collect();
        let mut result: Vec<_> = self
            .order
            .iter()
            .filter_map(|name| remaining.remove_entry(name))
            .collect();
        result.extend(remaining);
        result
    }

    pub fn move_by(&mut self, name: &str, delta: isize) -> Result<()> {
        let mut names: Vec<_> = self.ordered().into_iter().map(|(n, _)| n.clone()).collect();
        let index = names
            .iter()
            .position(|n| n == name)
            .context("Profile not found.")?;
        let target = index.saturating_add_signed(delta).min(names.len() - 1);
        names.swap(index, target);
        self.order = names;
        Ok(())
    }

    pub fn delete(&mut self, name: &str) -> Result<()> {
        self.entries.remove(name).context("Profile not found.")?;
        self.shortcuts.profiles.remove(name);
        self.order.retain(|n| n != name);
        Ok(())
    }

    pub fn add_copy(&mut self, name: &str, layout: Layout) -> Result<()> {
        let name = name.trim();
        ensure!(
            !name.is_empty()
                && name.encode_utf16().count() <= 80
                && !name.chars().any(char::is_control),
            "Invalid profile name."
        );
        ensure!(!layout.is_empty(), "Empty profile.");
        let mut candidate = name.to_string();
        for i in 2.. {
            if !self.entries.contains_key(&candidate) {
                break;
            }
            let suffix = format!(" ({i})");
            let mut base = name.to_string();
            while base.encode_utf16().count() + suffix.len() > 80 {
                base.pop();
            }
            candidate = format!("{base}{suffix}");
        }
        if self.order.is_empty() {
            self.order = self.entries.keys().cloned().collect();
        }
        self.entries.insert(candidate.clone(), layout);
        self.order.push(candidate);
        Ok(())
    }

    pub fn export(&self, path: &Path) -> Result<()> {
        let live = profile_path()?;
        ensure!(
            path != live
                && (!path.try_exists()?
                    || !live.try_exists()?
                    || fs::canonicalize(path)? != fs::canonicalize(&live)?),
            "Choose a different file from the live profile store."
        );
        Self {
            entries: self.entries.clone(),
            order: self.order.clone(),
            ..Self::default()
        }
        .write(path)
    }

    pub fn import(&mut self, path: &Path) -> Result<usize> {
        let file = File::open(path)?;
        ensure!(
            file.metadata()?.len() <= 4_194_304,
            "Profile file is too large."
        );
        let source: Self =
            serde_json::from_reader(BufReader::new(file)).context("Invalid profile file")?;
        ensure!(!source.entries.is_empty(), "No profiles to import.");
        // Stage the whole import before exposing any of it, including to callers
        // that may retain this value after an invalid entry.
        let mut staged = Self {
            entries: self.entries.clone(),
            order: self
                .ordered()
                .into_iter()
                .map(|(name, _)| name.clone())
                .collect(),
            ..Self::default()
        };
        for (name, layout) in source.ordered() {
            ensure!(
                layout.iter().all(|(id, settings)| !id.trim().is_empty()
                    && settings.mode.is_none_or(|m| (1..=65535).contains(&m.width)
                        && (1..=65535).contains(&m.height)
                        && m.x.unsigned_abs() <= 1_000_000
                        && m.y.unsigned_abs() <= 1_000_000)
                    && settings
                        .refresh_rate
                        .is_none_or(|r| r.denominator != 0 && r.numerator != 0)),
                "Invalid display settings in {name}."
            );
            staged.add_copy(name, layout.clone())?;
        }
        self.entries = staged.entries;
        self.order = staged.order;
        Ok(source.entries.len())
    }

    pub fn rename(&mut self, old: &str, new: String) -> Result<()> {
        if old == new {
            return Ok(());
        }
        ensure!(
            !self.entries.contains_key(&new),
            "A profile with that name already exists."
        );
        let layout = self
            .entries
            .remove(old)
            .context("The profile could not be found.")?;
        if let Some(shortcut) = self.shortcuts.profiles.remove(old) {
            self.shortcuts.profiles.insert(new.clone(), shortcut);
        }
        for name in &mut self.order {
            if name == old {
                *name = new.clone();
            }
        }
        self.entries.insert(new, layout);
        Ok(())
    }

    pub fn load() -> Result<Self> {
        let path = profile_path()?;
        match File::open(&path) {
            Ok(file) => {
                let profiles = serde_json::from_reader(BufReader::new(file))
                    .with_context(|| format!("Could not read {}", path.display()))?;
                Ok(match profiles {
                    ProfileFile::Named(profiles) => profiles,
                    ProfileFile::Legacy { slots } => Self {
                        entries: slots
                            .into_iter()
                            .enumerate()
                            .filter_map(|(index, slot)| {
                                slot.map(|ids| {
                                    (format!("Profile {}", index + 1), legacy_layout(ids))
                                })
                            })
                            .collect(),
                        shortcuts: ShortcutSettings::default(),
                        order: Vec::new(),
                    },
                })
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).with_context(|| format!("Could not open {}", path.display())),
        }
    }

    pub fn save(&self) -> Result<()> {
        ensure!(
            self.entries.values().all(|layout| !layout.is_empty()),
            "Keep at least one display enabled in each profile."
        );
        let path = profile_path()?;
        self.write(&path)
            .with_context(|| format!("Could not save {}", path.display()))
    }

    fn write(&self, path: &Path) -> Result<()> {
        let folder = path.parent().context("Missing profile folder")?;
        fs::create_dir_all(folder)?;
        let mut temp = NamedTempFile::new_in(folder)?;
        serde_json::to_writer_pretty(&mut temp, self)?;
        temp.write_all(b"\n")?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        Ok(())
    }
}

fn legacy_layout(ids: BTreeSet<String>) -> Layout {
    ids.into_iter()
        .map(|id| (id, DisplaySettings::default()))
        .collect()
}

fn profile_path() -> Result<PathBuf> {
    Ok(crate::data_dir()?.join("profiles.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_is_optional_and_independent_of_display_routing() -> Result<()> {
        let legacy: Layout = serde_json::from_str(r#"{"monitor":{}}"#)?;
        let mut on = legacy.clone();
        on.get_mut("monitor").unwrap().hdr_enabled = Some(true);
        let mut off = legacy.clone();
        off.get_mut("monitor").unwrap().hdr_enabled = Some(false);
        assert!(topology_matches(&on, &off));
        assert!(!layout_matches(&on, &off));
        assert!(!layout_matches(&off, &legacy));
        assert!(layout_matches(&legacy, &on));
        assert!(layout_matches(&legacy, &off));
        assert!(!serde_json::to_string(&legacy)?.contains("hdr_enabled"));
        for profile in [on, off] {
            let reopened: Layout = serde_json::from_str(&serde_json::to_string(&profile)?)?;
            assert_eq!(profile, reopened);
        }
        Ok(())
    }

    #[test]
    fn a_saved_scale_matches_only_the_same_percentage() -> Result<()> {
        let layout = |scale_percent| {
            Layout::from([(
                "monitor".into(),
                DisplaySettings {
                    scale_percent,
                    ..Default::default()
                },
            )])
        };
        let expected = layout(Some(125));
        let saved = serde_json::to_string(&expected)?;
        let reopened: Layout = serde_json::from_str(&saved)?;
        assert_eq!(reopened, expected);
        assert!(layout_matches(&reopened, &layout(Some(125))));
        assert!(!layout_matches(&reopened, &layout(Some(150))));
        assert!(!layout_matches(&reopened, &layout(None)));
        assert!(topology_matches(&reopened, &layout(Some(150))));
        assert!(layout_matches(&layout(None), &reopened));
        Ok(())
    }

    #[test]
    fn active_profile_requires_the_saved_resolution_rate_and_primary() {
        let mode = DesktopMode {
            width: 2560,
            height: 1440,
            x: 0,
            y: 0,
        };
        let refresh_rate = RefreshRate {
            numerator: 144_000,
            denominator: 1_000,
        };
        let display = DisplaySettings {
            orientation: Some(Orientation::Landscape),
            mode: Some(mode),
            refresh_rate: Some(refresh_rate),
            ..Default::default()
        };
        let layout = |settings| Layout::from([("monitor".into(), settings)]);
        let expected = layout(display);
        assert!(layout_matches(
            &expected,
            &layout(DisplaySettings {
                refresh_rate: Some(RefreshRate {
                    numerator: 144,
                    denominator: 1
                }),
                ..display
            })
        ));
        for different in [
            DisplaySettings {
                mode: Some(DesktopMode {
                    width: 1920,
                    ..mode
                }),
                ..display
            },
            DisplaySettings {
                mode: Some(DesktopMode { x: -2560, ..mode }),
                ..display
            },
            DisplaySettings {
                refresh_rate: Some(RefreshRate {
                    numerator: 60,
                    denominator: 1,
                }),
                ..display
            },
        ] {
            assert!(!layout_matches(&expected, &layout(different)));
        }
    }

    #[test]
    fn preserves_orientations_when_replacing_the_other_profile() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("profiles.json");
        let mut profiles = Profiles::default();
        let mesa = Layout::from([(
            "monitor".into(),
            DisplaySettings {
                orientation: Some(Orientation::Portrait),
                mode: Some(DesktopMode {
                    width: 1080,
                    height: 1920,
                    x: 0,
                    y: 0,
                }),
                refresh_rate: Some(RefreshRate {
                    numerator: 60_000,
                    denominator: 1001,
                }),
                ..Default::default()
            },
        )]);
        profiles.entries.insert("Desk".into(), mesa.clone());
        profiles.write(&path)?;
        profiles.entries.insert(
            "Television".into(),
            Layout::from([("tv".into(), DisplaySettings::default())]),
        );
        profiles.write(&path)?;
        let reopened: Profiles = serde_json::from_reader(File::open(&path)?)?;
        assert_eq!(reopened.entries.get("Desk"), Some(&mesa));
        assert_eq!(reopened.entries, profiles.entries);
        Ok(())
    }

    #[test]
    fn reads_legacy_slots_without_inventing_orientations() -> Result<()> {
        let decoded = serde_json::from_str(r#"{"slots":[["aoc"],["tv"],null]}"#)?;
        let ProfileFile::Legacy {
            slots: [Some(mesa), Some(tv), None],
        } = decoded
        else {
            panic!("expected legacy slots");
        };
        assert_eq!(
            legacy_layout(mesa),
            Layout::from([("aoc".into(), DisplaySettings::default())])
        );
        assert_eq!(
            legacy_layout(tv),
            Layout::from([("tv".into(), DisplaySettings::default())])
        );
        Ok(())
    }

    #[test]
    fn reads_orientation_only_named_profiles() -> Result<()> {
        let profiles: Profiles =
            serde_json::from_str(r#"{"entries":{"Desk":{"aoc":"portrait","other":null}}}"#)?;
        assert!(profiles.shortcuts.is_default());
        assert_eq!(
            profiles.entries["Desk"]["aoc"].orientation,
            Some(Orientation::Portrait)
        );
        assert_eq!(
            profiles.entries["Desk"]["other"],
            DisplaySettings::default()
        );
        Ok(())
    }

    #[test]
    fn transfer_preserves_order_and_keeps_shortcuts_local() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("layouts.json");
        let mut profiles = Profiles::default();
        let layout = Layout::from([("monitor".into(), DisplaySettings::default())]);
        profiles.add_copy("A", layout.clone())?;
        profiles.add_copy("Z", layout.clone())?;
        profiles.move_by("Z", -1)?;
        profiles.rename("Z", "X".into())?;
        let chord = profiles
            .shortcuts
            .chord(&crate::shortcuts::Action::ProfilePicker)
            .unwrap();
        profiles.shortcuts.profiles.insert("X".into(), chord);
        profiles.export(&file)?;
        let mut imported = Profiles::default();
        assert_eq!(imported.import(&file)?, 2);
        assert_eq!(imported.order, ["X", "A"]);
        assert!(imported.shortcuts.profiles.is_empty());
        profiles.import(&file)?;
        assert_eq!(profiles.order, ["X", "A", "X (2)", "A (2)"]);
        assert_eq!(profiles.entries["X (2)"], layout);
        assert_eq!(profiles.shortcuts.profiles.len(), 1);
        profiles.delete("X")?;
        assert!(profiles.shortcuts.profiles.is_empty());
        assert_eq!(profiles.order, ["A", "X (2)", "A (2)"]);
        Ok(())
    }

    #[test]
    fn invalid_import_never_leaves_partial_changes() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("layouts.json");
        fs::write(&file, r#"{"entries":{"A":{"monitor":null},"Z":{}}}"#)?;
        let mut profiles = Profiles::default();
        assert!(profiles.import(&file).is_err());
        assert!(profiles.entries.is_empty() && profiles.order.is_empty());
        Ok(())
    }

    #[test]
    fn copy_suffix_respects_utf16_limit_and_stale_order_is_ignored() -> Result<()> {
        let name = "🎮".repeat(40);
        let mut profiles = Profiles::default();
        let layout = Layout::from([("display".into(), Default::default())]);
        profiles.add_copy(&name, layout.clone())?;
        profiles.add_copy(&name, layout)?;
        profiles.order = vec!["unknown".into(), name.clone(), name.clone()];
        assert_eq!(profiles.ordered().len(), 2);
        assert!(
            profiles
                .entries
                .keys()
                .all(|n| n.encode_utf16().count() <= 80)
        );
        Ok(())
    }

    #[test]
    fn rename_preserves_the_layout_and_refuses_to_replace_another_profile() -> Result<()> {
        let original = Layout::from([(
            "display".into(),
            DisplaySettings {
                orientation: Some(Orientation::PortraitFlipped),
                ..Default::default()
            },
        )]);
        let mut profiles = Profiles {
            entries: BTreeMap::from([
                ("Desk".into(), original.clone()),
                (
                    "Projector".into(),
                    Layout::from([("projector".into(), DisplaySettings::default())]),
                ),
            ]),
            ..Profiles::default()
        };
        let shortcut = profiles
            .shortcuts
            .chord(&crate::shortcuts::Action::ProfilePicker)
            .unwrap();
        profiles
            .shortcuts
            .set(&crate::shortcuts::Action::ProfilePicker, None)?;
        profiles.shortcuts.set(
            &crate::shortcuts::Action::Profile("Desk".into()),
            Some(shortcut),
        )?;
        assert!(profiles.rename("Desk", "Projector".into()).is_err());
        assert_eq!(profiles.entries.get("Desk"), Some(&original));
        profiles.rename("Desk", "Work".into())?;
        assert_eq!(profiles.entries.get("Work"), Some(&original));
        assert!(!profiles.entries.contains_key("Desk"));
        assert_eq!(profiles.shortcuts.profiles.get("Work"), Some(&shortcut));
        assert!(!profiles.shortcuts.profiles.contains_key("Desk"));
        Ok(())
    }
}
