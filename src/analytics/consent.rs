//! Durable consent persistence and independent revocation record.
use std::fs::OpenOptions;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

pub(crate) const CURRENT_NOTICE_VERSION: u32 = 1;
const CONSENT_FILE: &str = "analytics.json";
const PREVIEW_REVOKED_FILE: &str = "analytics.revoked";
const REGISTRY_SUBKEY: &str = r"Software\DisplayRig";
const REGISTRY_REVOKED_VALUE: &str = "AnalyticsRevoked";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Consent {
    pub(crate) id: Uuid,
    #[serde(default)]
    pub(crate) generation: Option<Uuid>,
    /// Read-only migration field from the legacy format; daily activity now
    /// lives in `activity.json` so it can never overwrite consent state.
    #[serde(default, skip_serializing)]
    pub(crate) last_active_day: Option<u64>,
}

impl Consent {
    pub(crate) fn new_grant() -> Self {
        Self {
            id: Uuid::new_v4(),
            generation: Some(Uuid::new_v4()),
            last_active_day: None,
        }
    }

    pub(crate) fn effective_generation(&self) -> Uuid {
        self.generation.unwrap_or(self.id)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Decision {
    pub(crate) unix_seconds: u64,
    pub(crate) app_version: String,
    pub(crate) notice_version: u32,
}

impl Decision {
    pub(crate) fn now() -> Self {
        Self {
            unix_seconds: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            app_version: env!("CARGO_PKG_VERSION").into(),
            notice_version: CURRENT_NOTICE_VERSION,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "choice", rename_all = "snake_case")]
pub(crate) enum Choice {
    NotAsked,
    Granted {
        consent: Consent,
        decision: Option<Decision>,
    },
    Declined {
        decision: Option<Decision>,
    },
}

impl Choice {
    /// Parses `analytics.json` strictly. Tagged objects never fall back to the
    /// legacy untagged format, and nil/malformed UUIDs fail closed to `NotAsked`.
    pub(crate) fn load(bytes: &[u8]) -> Self {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
            return Self::NotAsked;
        };
        match &value {
            serde_json::Value::Null => Self::Declined { decision: None },
            serde_json::Value::Object(map) => {
                if map.contains_key("choice") {
                    match serde_json::from_value::<Choice>(value) {
                        Ok(Self::Granted { consent, decision }) if !consent.id.is_nil() => {
                            Self::Granted { consent, decision }
                        }
                        Ok(Self::Declined { decision }) => Self::Declined { decision },
                        Ok(Self::NotAsked) | Ok(Self::Granted { .. }) | Err(_) => Self::NotAsked,
                    }
                } else if map.contains_key("id")
                    && map
                        .keys()
                        .all(|key| matches!(key.as_str(), "id" | "last_active_day"))
                {
                    match serde_json::from_value::<LegacyConsent>(value) {
                        Ok(legacy) if !legacy.id.is_nil() => Self::Granted {
                            consent: Consent {
                                id: legacy.id,
                                generation: Some(legacy.id),
                                last_active_day: legacy.last_active_day,
                            },
                            decision: None,
                        },
                        _ => Self::NotAsked,
                    }
                } else {
                    Self::NotAsked
                }
            }
            _ => Self::NotAsked,
        }
    }

    pub(crate) fn decided(on: bool) -> Self {
        let decision = Some(Decision::now());
        if on {
            Self::Granted {
                consent: Consent::new_grant(),
                decision,
            }
        } else {
            Self::Declined { decision }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyConsent {
    id: Uuid,
    #[serde(default)]
    last_active_day: Option<u64>,
}

/// Independent revocation marker checked before honoring any on-disk grant.
pub(crate) trait RevocationStore: Send + Sync {
    fn is_revoked(&self) -> Result<bool>;
    fn set_revoked(&self, revoked: bool) -> Result<()>;
}

pub(crate) enum SystemRevocationStore {
    Unpacked,
    Packaged,
    Preview(PathBuf),
}

impl RevocationStore for SystemRevocationStore {
    fn is_revoked(&self) -> Result<bool> {
        match self {
            Self::Packaged => crate::package::analytics_revoked()
                .context("Could not read packaged analytics revocation state"),
            Self::Unpacked => {
                let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
                match hkcu.open_subkey(REGISTRY_SUBKEY) {
                    Ok(key) => match key.get_value::<u32, _>(REGISTRY_REVOKED_VALUE) {
                        Ok(value) => Ok(value != 0),
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
                        Err(err) => Err(err).context("Could not read analytics revocation value"),
                    },
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
                    Err(err) => Err(err).context("Could not open DisplayRig registry key"),
                }
            }
            Self::Preview(dir) => dir
                .join(PREVIEW_REVOKED_FILE)
                .try_exists()
                .context("Could not check preview revocation state"),
        }
    }

    fn set_revoked(&self, revoked: bool) -> Result<()> {
        match self {
            Self::Packaged => crate::package::set_analytics_revoked(revoked)
                .context("Could not save packaged analytics revocation state"),
            Self::Unpacked => {
                let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
                let (key, _) = hkcu
                    .create_subkey(REGISTRY_SUBKEY)
                    .context("Could not open DisplayRig registry key")?;
                key.set_value(REGISTRY_REVOKED_VALUE, &u32::from(revoked))
                    .context("Could not save analytics revocation value")?;
                Ok(())
            }
            Self::Preview(dir) => {
                let path = dir.join(PREVIEW_REVOKED_FILE);
                if revoked {
                    std::fs::create_dir_all(dir)?;
                    OpenOptions::new()
                        .create(true)
                        .write(true)
                        .truncate(true)
                        .open(&path)?;
                } else {
                    match path.try_exists() {
                        Ok(true) => {
                            clear_readonly_if_regular(&path);
                            if let Err(err) = std::fs::remove_file(&path)
                                && err.kind() != std::io::ErrorKind::NotFound
                            {
                                return Err(err)
                                    .context("Could not clear preview revocation state");
                            }
                        }
                        Ok(false) => {}
                        Err(err) => {
                            return Err(err).context("Could not check preview revocation state");
                        }
                    }
                }
                Ok(())
            }
        }
    }
}

pub(crate) fn consent_path(dir: &Path) -> PathBuf {
    dir.join(CONSENT_FILE)
}

/// Loads consent while checking the independent revocation store first.
/// Any error reading the revocation store fails closed to `Declined`.
pub(crate) fn load_effective_choice(dir: &Path, revocation: &dyn RevocationStore) -> Choice {
    match revocation.is_revoked() {
        Ok(true) | Err(_) => {
            // Best-effort reconcile on-disk file if it still shows Granted.
            let path = consent_path(dir);
            if let Ok(bytes) = std::fs::read(&path)
                && matches!(Choice::load(&bytes), Choice::Granted { .. })
            {
                let _ = save_choice(dir, &Choice::Declined { decision: None });
            }
            return Choice::Declined { decision: None };
        }
        Ok(false) => {}
    }

    std::fs::read(consent_path(dir))
        .ok()
        .map(|bytes| Choice::load(&bytes))
        .unwrap_or(Choice::NotAsked)
}

pub(crate) fn save_choice(dir: &Path, choice: &Choice) -> Result<()> {
    write_json_atomic(&consent_path(dir), choice, true)
}

pub(crate) fn write_json_atomic(path: &Path, value: &impl Serialize, sync: bool) -> Result<()> {
    let dir = path
        .parent()
        .context("Missing parent directory for JSON file")?;
    std::fs::create_dir_all(dir)?;
    let write_once = || -> std::result::Result<(), std::io::Error> {
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(file.as_file_mut(), value)
            .map_err(|err| std::io::Error::other(err.to_string()))?;
        if sync {
            file.as_file().sync_all()?;
        }
        file.persist(path).map_err(|err| err.error)?;
        Ok(())
    };

    match write_once() {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            // On Windows, replacing a read-only regular file fails with ACCESS_DENIED.
            // Clear only the read-only bit on an owned regular file (never reparse points).
            if clear_readonly_if_regular(path) {
                write_once().map_err(Into::into)
            } else {
                Err(err.into())
            }
        }
        Err(err) => Err(err.into()),
    }
}

pub(crate) fn is_safe_directory(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    meta.file_type().is_dir()
        && !meta.file_type().is_symlink()
        && (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) == 0
}

pub(crate) fn is_safe_regular_file(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    if !is_safe_directory(parent) {
        return false;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    meta.file_type().is_file()
        && !meta.file_type().is_symlink()
        && (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) == 0
}

pub(crate) fn clear_readonly_if_regular(path: &Path) -> bool {
    if !is_safe_regular_file(path) {
        return false;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    let mut perms = meta.permissions();
    if !perms.readonly() {
        return false;
    }
    // Windows-only crate: clearing the DOS read-only attribute does not change
    // NTFS ACLs or make the file world-writable.
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    std::fs::set_permissions(path, perms).is_ok()
}

pub(crate) fn validate_token(token: &str) -> bool {
    let trimmed = token.trim();
    trimmed.starts_with("phc_")
        && trimmed.len() >= 10
        && trimmed.len() <= 256
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct MockRevocation {
        revoked: AtomicBool,
        fail_read: AtomicBool,
        fail_write: AtomicBool,
    }

    impl MockRevocation {
        fn new() -> Self {
            Self {
                revoked: AtomicBool::new(false),
                fail_read: AtomicBool::new(false),
                fail_write: AtomicBool::new(false),
            }
        }
    }

    impl RevocationStore for MockRevocation {
        fn is_revoked(&self) -> Result<bool> {
            if self.fail_read.load(Ordering::Relaxed) {
                anyhow::bail!("simulated revocation read failure");
            }
            Ok(self.revoked.load(Ordering::Relaxed))
        }

        fn set_revoked(&self, revoked: bool) -> Result<()> {
            if self.fail_write.load(Ordering::Relaxed) {
                anyhow::bail!("simulated revocation write failure");
            }
            self.revoked.store(revoked, Ordering::Relaxed);
            Ok(())
        }
    }

    #[test]
    fn strict_choice_parser_rejects_malformed_and_migrates_legacy() {
        let id = Uuid::new_v4();
        let legacy_json = format!(r#"{{"id":"{id}","last_active_day":42}}"#);
        assert!(matches!(
            Choice::load(legacy_json.as_bytes()),
            Choice::Granted { consent, decision: None }
                if consent.id == id
                    && consent.effective_generation() == id
                    && consent.last_active_day == Some(42)
        ));

        assert!(matches!(
            Choice::load(b"null"),
            Choice::Declined { decision: None }
        ));

        // Tagged object with unknown tag MUST NOT fall back to legacy grant!
        let bad_tagged = format!(r#"{{"choice":"future_tag","id":"{id}"}}"#);
        assert!(matches!(
            Choice::load(bad_tagged.as_bytes()),
            Choice::NotAsked
        ));

        // Nil UUID is rejected.
        let nil_grant = format!(
            r#"{{"choice":"granted","consent":{{"id":"{}","generation":null}},"decision":null}}"#,
            Uuid::nil()
        );
        assert!(matches!(
            Choice::load(nil_grant.as_bytes()),
            Choice::NotAsked
        ));

        for invalid in [b"".as_slice(), b"{}", b"invalid", b"123", b"[]"] {
            assert!(matches!(Choice::load(invalid), Choice::NotAsked));
        }
    }

    #[test]
    fn readonly_analytics_json_is_overwritten_on_opt_out() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let grant = Choice::decided(true);
        save_choice(dir.path(), &grant)?;

        let path = consent_path(dir.path());
        let mut perms = std::fs::metadata(&path)?.permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms)?;

        save_choice(dir.path(), &Choice::decided(false))?;
        let reloaded = Choice::load(&std::fs::read(&path)?);
        assert!(matches!(reloaded, Choice::Declined { .. }));
        Ok(())
    }

    #[test]
    fn independent_revocation_overrides_stale_grant_and_fails_closed() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = MockRevocation::new();
        save_choice(dir.path(), &Choice::decided(true))?;

        store.set_revoked(true)?;
        assert!(matches!(
            load_effective_choice(dir.path(), &store),
            Choice::Declined { .. }
        ));

        store.set_revoked(false)?;
        save_choice(dir.path(), &Choice::decided(true))?;
        store.fail_read.store(true, Ordering::Relaxed);
        assert!(matches!(
            load_effective_choice(dir.path(), &store),
            Choice::Declined { .. }
        ));
        Ok(())
    }

    #[test]
    fn token_validation_accepts_public_project_tokens_only() {
        assert!(validate_token(
            "phc_woxtrPkmWSmWpsXiWL4ANnUqS3NKHmFlVOT1zSmrjeA"
        ));
        assert!(!validate_token("phx_personal_api_key_secret"));
        assert!(!validate_token("short"));
        assert!(!validate_token("phc_bad token with spaces"));
    }
}
