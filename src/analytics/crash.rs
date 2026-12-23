//! Panic-safe, bounded local crash journal with deferred next-launch replay.
//!
//! The panic hook performs no networking, no blocking locks, no RNG calls,
//! no `.unwrap()`, and never reads panic message payloads or raw local paths.
//! At most `MAX_CRASH_FILES` pre-allocated UUID slots can be written per session.
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::consent::{clear_readonly_if_regular, is_safe_directory, is_safe_regular_file};
use super::diagnostics::{sanitize_source_path, sanitize_version};
use super::transport::{CaptureEvent, format_rfc3339_millis};

const CRASH_DIR: &str = "crashes";
pub(crate) const MAX_CRASH_FILES: usize = 8;
pub(crate) const MAX_CRASH_BYTES: usize = 2048;
pub(crate) const MAX_CRASH_AGE_MS: u64 = 7 * 24 * 60 * 60 * 1000;
const MAX_FUTURE_SKEW_MS: u64 = 24 * 60 * 60 * 1000;
const SCHEMA_VERSION: u32 = 1;

pub(crate) struct ArmedCrashContext {
    pub(crate) base_dir: PathBuf,
    pub(crate) crash_dir: PathBuf,
    pub(crate) distinct_id: Uuid,
    pub(crate) generation: Uuid,
    pub(crate) app_version: &'static str,
    pub(crate) channel: &'static str,
    pub(crate) windows_build: Option<u32>,
    event_uuids: [Uuid; MAX_CRASH_FILES],
    next_slot: AtomicUsize,
}

impl ArmedCrashContext {
    pub(crate) fn new(
        base_dir: PathBuf,
        distinct_id: Uuid,
        generation: Uuid,
        app_version: &'static str,
        channel: &'static str,
        windows_build: Option<u32>,
        existing_count: usize,
    ) -> Self {
        let crash_dir = crash_dir(&base_dir);
        let event_uuids = std::array::from_fn(|_| Uuid::new_v4());
        Self {
            base_dir,
            crash_dir,
            distinct_id,
            generation,
            app_version,
            channel,
            windows_build,
            event_uuids,
            next_slot: AtomicUsize::new(existing_count.min(MAX_CRASH_FILES)),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub(crate) struct CrashRecord {
    pub(crate) schema_version: u32,
    pub(crate) event_uuid: Uuid,
    pub(crate) distinct_id: Uuid,
    pub(crate) generation: Uuid,
    pub(crate) unix_millis: u64,
    pub(crate) app_version: String,
    pub(crate) channel: String,
    pub(crate) windows_build: Option<u32>,
    pub(crate) panic_file: String,
    pub(crate) panic_line: u32,
    pub(crate) panic_column: u32,
}

static HOOK_INSTALLED: OnceLock<()> = OnceLock::new();
static ARMED: AtomicBool = AtomicBool::new(false);
static ARMED_CONTEXT: RwLock<Option<ArmedCrashContext>> = RwLock::new(None);

/// Installs a single process-wide panic hook once, independent of exporter
/// creation and teardown.
pub(crate) fn install_hook_once() {
    HOOK_INSTALLED.get_or_init(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            record_panic_if_armed(info.location());
            previous(info);
        }));
    });
}

pub(crate) fn crash_dir(base_dir: &Path) -> PathBuf {
    base_dir.join(CRASH_DIR)
}

/// Counts surviving valid crash-journal files on disk, failing closed to
/// `MAX_CRASH_FILES` if the directory cannot be safely enumerated.
pub(crate) fn count_existing_files(base_dir: &Path) -> usize {
    if !is_safe_directory(base_dir) {
        return MAX_CRASH_FILES;
    }
    let dir = crash_dir(base_dir);
    match dir.try_exists() {
        Ok(false) => return 0,
        Err(_) => return MAX_CRASH_FILES,
        Ok(true) => {}
    }
    if !is_safe_directory(&dir) {
        return MAX_CRASH_FILES;
    }
    let Ok(entries) = fs::read_dir(&dir) else {
        return MAX_CRASH_FILES;
    };
    entries
        .flatten()
        .filter(|entry| is_valid_crash_filename(entry.file_name().as_os_str()))
        .count()
        .min(MAX_CRASH_FILES)
}

pub(crate) fn arm(ctx: ArmedCrashContext) {
    if !is_safe_directory(&ctx.base_dir) && fs::create_dir_all(&ctx.base_dir).is_err() {
        return;
    }
    if !is_safe_directory(&ctx.base_dir) {
        return;
    }
    if !ctx.crash_dir.exists() && fs::create_dir_all(&ctx.crash_dir).is_err() {
        return;
    }
    if !is_safe_directory(&ctx.crash_dir) {
        return;
    }
    prune_excess(&ctx.base_dir, MAX_CRASH_FILES);
    let mut guard = ARMED_CONTEXT
        .write()
        .unwrap_or_else(|poison| poison.into_inner());
    *guard = Some(ctx);
    ARMED.store(true, Ordering::Release);
}

pub(crate) fn disarm(base_dir: &Path) {
    ARMED.store(false, Ordering::Release);
    let mut guard = ARMED_CONTEXT
        .write()
        .unwrap_or_else(|poison| poison.into_inner());
    *guard = None;
    drop(guard);
    purge_all(base_dir);
}

/// Removes only valid DisplayRig crash-journal files inside a verified,
/// non-reparse `crashes` directory. Unrelated files are never touched.
pub(crate) fn purge_all(base_dir: &Path) {
    if !is_safe_directory(base_dir) {
        return;
    }
    let dir = crash_dir(base_dir);
    if !is_safe_directory(&dir) {
        return;
    }
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if is_valid_crash_filename(entry.file_name().as_os_str()) && is_safe_regular_file(&path) {
            remove_crash_file(&path);
        }
    }
}

fn record_panic_if_armed(location: Option<&std::panic::Location<'_>>) {
    if !ARMED.load(Ordering::Acquire) {
        return;
    }
    let Ok(guard) = ARMED_CONTEXT.try_read() else {
        return;
    };
    if !ARMED.load(Ordering::Acquire) {
        return;
    }
    let Some(ctx) = guard.as_ref() else {
        return;
    };
    let (file, line, column) = location.map_or(("unknown", 0, 0), |loc| {
        (sanitize_source_path(loc.file()), loc.line(), loc.column())
    });
    let _ = write_record(ctx, file, line, column);
}

/// Writes a crash record into one of the `MAX_CRASH_FILES` pre-allocated slots.
/// Never calls an OS RNG and never exceeds the per-session slot budget.
pub(crate) fn write_record(
    ctx: &ArmedCrashContext,
    sanitized_file: &'static str,
    line: u32,
    column: u32,
) -> Option<PathBuf> {
    let slot = ctx.next_slot.fetch_add(1, Ordering::AcqRel);
    if slot >= MAX_CRASH_FILES {
        return None;
    }
    if !is_safe_directory(&ctx.base_dir) || !is_safe_directory(&ctx.crash_dir) {
        return None;
    }
    let unix_millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0);
    let event_uuid = ctx.event_uuids[slot];
    let record = CrashRecord {
        schema_version: SCHEMA_VERSION,
        event_uuid,
        distinct_id: ctx.distinct_id,
        generation: ctx.generation,
        unix_millis,
        app_version: ctx.app_version.to_owned(),
        channel: ctx.channel.to_owned(),
        windows_build: ctx.windows_build,
        panic_file: sanitized_file.to_owned(),
        panic_line: line,
        panic_column: column,
    };
    let mut bytes = serde_json::to_vec(&record).ok()?;
    bytes.push(b'\n');
    if bytes.len() > MAX_CRASH_BYTES {
        return None;
    }
    let path = ctx
        .crash_dir
        .join(format!("crash-{unix_millis:016}-{event_uuid}.json"));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .ok()?;
    if file.write_all(&bytes).is_err() {
        let _ = fs::remove_file(&path);
        return None;
    }
    Some(path)
}

/// Validates and loads pending crash records for the current active consent
/// grant. Corrupt, truncated, expired, stale-generation, or excess journal
/// files are purged; unrelated files are left untouched.
pub(crate) fn load_pending(
    base_dir: &Path,
    expected_distinct_id: Uuid,
    expected_generation: Uuid,
    now_millis: u64,
) -> Vec<(PathBuf, CrashRecord)> {
    if !is_safe_directory(base_dir) {
        return Vec::new();
    }
    let dir = crash_dir(base_dir);
    if !is_safe_directory(&dir) {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut valid = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_valid_crash_filename(entry.file_name().as_os_str()) || !is_safe_regular_file(&path) {
            continue;
        }
        match read_valid_record(&path, expected_distinct_id, expected_generation, now_millis) {
            Some(record) => valid.push((path, record)),
            None => remove_crash_file(&path),
        }
    }

    valid.sort_by_key(|(_, record)| (record.unix_millis, record.event_uuid));
    if valid.len() > MAX_CRASH_FILES {
        let excess = valid.len() - MAX_CRASH_FILES;
        for (path, _) in valid.drain(..excess) {
            remove_crash_file(&path);
        }
    }
    valid
}

fn read_valid_record(
    path: &Path,
    expected_distinct_id: Uuid,
    expected_generation: Uuid,
    now_millis: u64,
) -> Option<CrashRecord> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !is_safe_regular_file(path) || meta.len() == 0 || meta.len() > MAX_CRASH_BYTES as u64 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    // Require the trailing newline completion sentinel so truncated writes are rejected.
    if bytes.last() != Some(&b'\n') {
        return None;
    }
    let mut record: CrashRecord = serde_json::from_slice(&bytes).ok()?;
    if record.schema_version != SCHEMA_VERSION
        || record.event_uuid.is_nil()
        || record.distinct_id != expected_distinct_id
        || record.generation != expected_generation
        || record.unix_millis == 0
    {
        return None;
    }
    if now_millis > record.unix_millis && now_millis - record.unix_millis > MAX_CRASH_AGE_MS {
        return None;
    }
    if record.unix_millis > now_millis && record.unix_millis - now_millis > MAX_FUTURE_SKEW_MS {
        return None;
    }
    // Validate persisted metadata strictly before replay.
    let version = sanitize_version(&record.app_version);
    if version == "invalid" {
        return None;
    }
    if !is_allowed_channel(&record.channel) {
        return None;
    }
    record.app_version = version.into_owned();
    record.panic_file = sanitize_source_path(&record.panic_file).to_owned();
    Some(record)
}

fn is_allowed_channel(channel: &str) -> bool {
    matches!(channel, "github" | "store")
}

/// Strictly matches `crash-<digits>-<uuid>.json` so cleanup never deletes
/// unrelated files.
pub(crate) fn is_valid_crash_filename(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    let Some(rest) = name.strip_prefix("crash-") else {
        return false;
    };
    let Some(rest) = rest.strip_suffix(".json") else {
        return false;
    };
    let Some((digits, uuid_part)) = rest.split_once('-') else {
        return false;
    };
    !digits.is_empty()
        && digits.len() <= 20
        && digits.bytes().all(|b| b.is_ascii_digit())
        && Uuid::parse_str(uuid_part).is_ok()
}

pub(crate) fn remove_crash_file(path: &Path) {
    if !path.file_name().is_some_and(is_valid_crash_filename) || !is_safe_regular_file(path) {
        return;
    }
    clear_readonly_if_regular(path);
    let _ = fs::remove_file(path);
}

fn prune_excess(base_dir: &Path, max_files: usize) {
    if !is_safe_directory(base_dir) {
        return;
    }
    let dir = crash_dir(base_dir);
    if !is_safe_directory(&dir) {
        return;
    }
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter(|entry| is_valid_crash_filename(entry.file_name().as_os_str()))
        .map(|entry| entry.path())
        .filter(|path| is_safe_regular_file(path))
        .collect();
    if files.len() <= max_files {
        return;
    }
    files.sort();
    let excess = files.len() - max_files;
    for path in files.into_iter().take(excess) {
        remove_crash_file(&path);
    }
}

pub(crate) fn build_exception_event(record: &CrashRecord) -> CaptureEvent {
    let sanitized_file = sanitize_source_path(&record.panic_file);
    let sanitized_version = sanitize_version(&record.app_version).into_owned();
    let channel = if is_allowed_channel(&record.channel) {
        record.channel.as_str()
    } else {
        "unknown"
    };
    let fingerprint = format!("displayrig:panic:{sanitized_file}:{}", record.panic_line);
    let value = format!("DisplayRig panic at {sanitized_file}:{}", record.panic_line);

    let mut properties = Map::new();
    properties.insert("$geoip_disable".into(), Value::Bool(true));
    properties.insert("$lib".into(), Value::String("displayrig".into()));
    properties.insert(
        "$lib_version".into(),
        Value::String(sanitized_version.clone()),
    );
    properties.insert("$os".into(), Value::String("Windows".into()));
    properties.insert("app_version".into(), Value::String(sanitized_version));
    properties.insert("channel".into(), Value::String(channel.into()));
    if let Some(build) = record.windows_build {
        properties.insert("windows_build".into(), Value::from(build));
    }
    properties.insert("$exception_level".into(), Value::String("error".into()));
    properties.insert("$exception_fingerprint".into(), Value::String(fingerprint));
    properties.insert(
        "$exception_list".into(),
        json!([{
            "type": "RustPanic",
            "value": value,
            "mechanism": {
                "type": "panic",
                "handled": false,
                "synthetic": false
            }
        }]),
    );
    properties.insert("panic_file".into(), Value::String(sanitized_file.into()));
    properties.insert("panic_line".into(), Value::from(record.panic_line));
    properties.insert("panic_column".into(), Value::from(record.panic_column));

    CaptureEvent::new_with_identity(
        "$exception",
        record.event_uuid,
        record.distinct_id,
        format_rfc3339_millis(record.unix_millis),
        properties,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_journal_roundtrips_and_rejects_corrupt_expired_stale_and_untrusted_records() {
        let dir = tempfile::tempdir().unwrap();
        let cdir = crash_dir(dir.path());
        fs::create_dir_all(&cdir).unwrap();
        let distinct_id = Uuid::new_v4();
        let generation = Uuid::new_v4();
        let ctx = ArmedCrashContext::new(
            dir.path().to_path_buf(),
            distinct_id,
            generation,
            "0.7.0",
            "github",
            Some(26100),
            0,
        );

        let path = write_record(&ctx, "src/app/brightness.rs", 375, 12).unwrap();
        assert!(path.exists());

        // Unrelated user file in crashes/ must NEVER be deleted.
        let unrelated = cdir.join("notes.txt");
        fs::write(&unrelated, "keep me").unwrap();

        // Truncated valid-named crash file must be rejected and deleted.
        let truncated = cdir.join(format!("crash-0000000000000001-{}.json", Uuid::new_v4()));
        fs::write(&truncated, r#"{"schema_version":1"#).unwrap();

        // Record with untrusted channel must be rejected and deleted.
        let bad_channel = ArmedCrashContext::new(
            dir.path().to_path_buf(),
            distinct_id,
            generation,
            "0.7.0",
            "arbitrary-secret-channel",
            None,
            0,
        );
        let bad_channel_path = write_record(&bad_channel, "src/main.rs", 10, 1).unwrap();

        // Stale generation record must be rejected and deleted.
        let stale_ctx = ArmedCrashContext::new(
            dir.path().to_path_buf(),
            distinct_id,
            Uuid::new_v4(),
            "0.7.0",
            "github",
            None,
            0,
        );
        let stale_path = write_record(&stale_ctx, "src/main.rs", 10, 1).unwrap();

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let pending = load_pending(dir.path(), distinct_id, generation, now);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].0, path);
        assert!(unrelated.exists());
        assert!(!truncated.exists());
        assert!(!bad_channel_path.exists());
        assert!(!stale_path.exists());

        let event = build_exception_event(&pending[0].1);
        assert_eq!(event.event, "$exception");
        assert_eq!(event.uuid, pending[0].1.event_uuid);
        assert_eq!(
            event.properties["$exception_fingerprint"],
            "displayrig:panic:src/app/brightness.rs:375"
        );
        assert_eq!(event.properties["panic_file"], "src/app/brightness.rs");
        assert_eq!(event.properties["panic_line"], 375);

        // Purge leaves unrelated file intact.
        purge_all(dir.path());
        assert!(!path.exists());
        assert!(unrelated.exists());
    }

    #[test]
    fn crash_journal_bounds_record_count_during_session_immediately() {
        let dir = tempfile::tempdir().unwrap();
        let cdir = crash_dir(dir.path());
        fs::create_dir_all(&cdir).unwrap();
        let ctx = ArmedCrashContext::new(
            dir.path().to_path_buf(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            "0.7.0",
            "github",
            None,
            0,
        );
        let mut written = 0;
        for line in 1..=12 {
            if write_record(&ctx, "src/main.rs", line, 1).is_some() {
                written += 1;
            }
        }
        assert_eq!(written, MAX_CRASH_FILES);
        let on_disk = fs::read_dir(&cdir).unwrap().flatten().count();
        assert_eq!(on_disk, MAX_CRASH_FILES);
    }
}
