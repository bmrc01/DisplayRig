//! Key combinations, actions and saved bindings.
mod native;
pub(crate) use native::{Hotkeys, Recorder};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyNameTextW, MAPVK_VK_TO_VSC_EX, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, MapVirtualKeyW,
};

const DEFAULT_MODIFIERS: u32 = MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0;
pub(crate) const MIN_STEP: i32 = 1;
pub(crate) const MAX_STEP: i32 = 20;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(crate) struct Chord {
    modifiers: u32,
    key: u32,
}

impl Chord {
    const fn default_key(key: u32) -> Self {
        Self {
            modifiers: DEFAULT_MODIFIERS,
            key,
        }
    }

    pub(crate) const fn space() -> Self {
        Self {
            modifiers: 0,
            key: 0x20,
        }
    }

    pub(crate) fn is_modifier_only(self) -> bool {
        self.key == 0
    }

    pub(crate) fn has_altgr_conflict(self) -> bool {
        self.key != 0
            && self.modifiers & (MOD_CONTROL.0 | MOD_ALT.0 | MOD_WIN.0) == MOD_CONTROL.0 | MOD_ALT.0
    }

    fn validate(self) -> Result<()> {
        ensure!(
            self.modifiers != 0 && self.modifiers & !(DEFAULT_MODIFIERS | MOD_WIN.0) == 0,
            "Hold Windows, Ctrl, Alt, or Shift and press another key."
        );
        ensure!(
            matches!(self.key,
                0x08 | 0x09 | 0x0d | 0x1b | 0x20..=0x28 | 0x2d..=0x2e |
                0x30..=0x39 | 0x41..=0x5a | 0x60..=0x6f | 0x70..=0x7a |
                0x7c..=0x87 | 0xba..=0xc0 | 0xdb..=0xdf | 0xe2),
            "This key is unavailable for shortcuts. Choose another key."
        );
        Ok(())
    }

    pub fn modifiers_held(self) -> bool {
        native::modifier_state() & self.modifiers == self.modifiers
    }

    pub(crate) fn trigger_key_label(self) -> Option<String> {
        (self.key != 0).then(|| self.key_label())
    }

    pub(crate) fn key_labels(self) -> impl Iterator<Item = String> {
        let key = (self.key != 0).then(|| self.key_label());
        [
            (MOD_WIN, "Win"),
            (MOD_CONTROL, "Ctrl"),
            (MOD_ALT, "Alt"),
            (MOD_SHIFT, "Shift"),
        ]
        .into_iter()
        .filter(move |(modifier, _)| self.modifiers & modifier.0 != 0)
        .map(|(_, label)| label.to_owned())
        .chain(key)
    }

    fn key_label(self) -> String {
        match self.key {
            0x25 => "←",
            0x26 => "↑",
            0x27 => "→",
            0x28 => "↓",
            0x30..=0x39 | 0x41..=0x5a => return (self.key as u8 as char).to_string(),
            0x60..=0x69 => return format!("Numpad {}", self.key - 0x60),
            0x70..=0x87 => return format!("F{}", self.key - 0x6f),
            key => {
                let mut name = [0; 64];
                // SAFETY: The key is a value and the output buffer is valid for the call.
                let length = unsafe {
                    let scan = MapVirtualKeyW(key, MAPVK_VK_TO_VSC_EX);
                    let extended = i32::from(scan & 0xff00 != 0) << 24;
                    GetKeyNameTextW(extended | ((scan & 0xff) as i32) << 16, &mut name)
                };
                if length > 0 {
                    return String::from_utf16_lossy(&name[..length as usize]);
                }
                return format!("Key {key:#x}");
            }
        }
        .to_owned()
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.key_labels().collect::<Vec<_>>().join("+"))
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Action {
    Decrease,
    Increase,
    ProfilePicker,
    Profile(String),
}

impl Action {
    pub fn label(&self) -> &str {
        match self {
            Self::Decrease => "Decrease brightness",
            Self::Increase => "Increase brightness",
            Self::ProfilePicker => "Open profile picker",
            Self::Profile(name) => name,
        }
    }

    fn repeats(&self) -> bool {
        matches!(self, Self::Decrease | Self::Increase)
    }
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub(crate) struct ShortcutSettings {
    decrease: Option<Chord>,
    increase: Option<Chord>,
    #[serde(rename = "picker", alias = "profile_picker")]
    profile_picker: Option<Chord>,
    pub profiles: BTreeMap<String, Chord>,
    pub brightness_step: i32,
}

impl Default for ShortcutSettings {
    fn default() -> Self {
        Self {
            decrease: Some(Chord::default_key(0x28)),
            increase: Some(Chord::default_key(0x26)),
            profile_picker: Some(Chord::default_key(u32::from(b'P'))),
            profiles: BTreeMap::new(),
            brightness_step: 5,
        }
    }
}

impl ShortcutSettings {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn step(&self) -> i32 {
        self.brightness_step.clamp(MIN_STEP, MAX_STEP)
    }

    pub fn chord(&self, action: &Action) -> Option<Chord> {
        match action {
            Action::Decrease => self.decrease,
            Action::Increase => self.increase,
            Action::ProfilePicker => self.profile_picker,
            Action::Profile(name) => self.profiles.get(name).copied(),
        }
    }

    pub fn bindings(&self) -> impl Iterator<Item = (Action, Chord)> + '_ {
        [Action::Decrease, Action::Increase, Action::ProfilePicker]
            .into_iter()
            .filter_map(|action| self.chord(&action).map(|chord| (action, chord)))
            .chain(
                self.profiles
                    .iter()
                    .map(|(name, &chord)| (Action::Profile(name.clone()), chord)),
            )
    }

    pub fn validate_binding(&self, action: &Action, chord: Chord) -> Result<()> {
        chord.validate()?;
        if let Some((other, _)) = self
            .bindings()
            .find(|(other, existing)| other != action && *existing == chord)
        {
            anyhow::bail!("{chord} is already assigned to {}.", other.label());
        }
        Ok(())
    }

    pub fn set(&mut self, action: &Action, chord: Option<Chord>) -> Result<()> {
        if let Some(chord) = chord {
            self.validate_binding(action, chord)?;
        }
        match action {
            Action::Decrease => self.decrease = chord,
            Action::Increase => self.increase = chord,
            Action::ProfilePicker => self.profile_picker = chord,
            Action::Profile(name) => match chord {
                Some(chord) => {
                    self.profiles.insert(name.clone(), chord);
                }
                None => {
                    self.profiles.remove(name);
                }
            },
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_picker_keeps_the_saved_shortcut_key() -> Result<()> {
        let settings: ShortcutSettings = serde_json::from_str(r#"{"picker":null}"#)?;
        assert_eq!(settings.chord(&Action::ProfilePicker), None);
        let saved = serde_json::to_value(settings)?;
        assert_eq!(saved.get("picker"), Some(&serde_json::Value::Null));
        Ok(())
    }

    #[test]
    fn disabled_defaults_and_custom_brightness_step_survive_reload() -> Result<()> {
        let mut settings = ShortcutSettings::default();
        settings.set(&Action::Increase, None)?;
        settings.brightness_step = 12;
        let restored: ShortcutSettings = serde_json::from_str(&serde_json::to_string(&settings)?)?;
        assert_eq!(restored.chord(&Action::Increase), None);
        assert_eq!(
            restored.chord(&Action::Decrease),
            settings.chord(&Action::Decrease)
        );
        assert_eq!(restored.step(), 12);
        Ok(())
    }

    #[test]
    fn duplicate_and_invalid_chords_leave_the_previous_binding_intact() -> Result<()> {
        let mut settings = ShortcutSettings::default();
        let action = Action::Profile("Desk".into());
        let custom = Chord {
            modifiers: MOD_CONTROL.0,
            key: u32::from(b'D'),
        };
        settings.set(&action, Some(custom))?;
        assert!(
            settings
                .set(&action, settings.chord(&Action::ProfilePicker))
                .is_err()
        );
        assert!(
            settings
                .set(
                    &action,
                    Some(Chord {
                        modifiers: 0,
                        ..custom
                    })
                )
                .is_err()
        );
        assert_eq!(settings.chord(&action), Some(custom));
        Ok(())
    }
}
