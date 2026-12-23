//! Opt-in analytics, privacy-safe diagnostics, and crash reporting.
//!
//! Only explicit consent starts the remote telemetry worker. Never forward
//! panic payloads, raw error strings, local paths, or hardware identifiers.
mod activity;
mod consent;
mod crash;
pub(crate) mod diagnostics;
mod transport;
mod worker;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value};
use uuid::Uuid;

use self::activity::ActivityTracker;
use self::consent::{
    Choice, Consent, RevocationStore, SystemRevocationStore, load_effective_choice, save_choice,
    validate_token,
};
use self::crash::ArmedCrashContext;
use self::diagnostics::{FailureInfo, classify_anyhow, classify_velopack};
use self::transport::{
    CaptureEvent, LogResource, OtlpLogRecord, TelemetryTransport, UreqTransport,
    format_rfc3339_millis, now_unix_millis, now_unix_nanos, validate_production_host,
};
use self::worker::{WorkerHandle, WorkerMsg};
use crate::logs::{LogValue, Severity};

pub(crate) const POLICY: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/blob/main/PRIVACY.md");
const SHUTDOWN_BUDGET: Duration = Duration::from_millis(600);

static CHANNEL: OnceLock<&'static str> = OnceLock::new();
static FIRST_RUN: AtomicBool = AtomicBool::new(false);
static PACKAGED: AtomicBool = AtomicBool::new(false);
static CONSENT_REVISION: AtomicU64 = AtomicU64::new(0);
static SHUTDOWN_COORD: OnceLock<Arc<ShutdownCoordinator>> = OnceLock::new();

#[cfg(debug_assertions)]
static PREVIEW: OnceLock<()> = OnceLock::new();

static CONTROLLER: LazyLock<AnalyticsController> = LazyLock::new(AnalyticsController::new_global);

struct ShutdownCoordinator {
    deadline: Instant,
    done: Mutex<bool>,
    cv: Condvar,
}

impl ShutdownCoordinator {
    fn start(budget: Duration) -> Arc<Self> {
        let deadline = Instant::now() + budget;
        let coord = Arc::new(Self {
            deadline,
            done: Mutex::new(false),
            cv: Condvar::new(),
        });
        // Log the stop line exactly once before closing the telemetry gate.
        crate::logs::info("DisplayRig stopped", []);
        let bg = Arc::clone(&coord);
        if std::thread::Builder::new()
            .name("displayrig-shutdown".into())
            .spawn(move || {
                CONTROLLER.shutdown_until(bg.deadline);
                let mut done = bg.done.lock().unwrap_or_else(|p| p.into_inner());
                *done = true;
                bg.cv.notify_all();
            })
            .is_err()
        {
            CONTROLLER.shutdown_until(coord.deadline);
            let mut done = coord.done.lock().unwrap_or_else(|p| p.into_inner());
            *done = true;
            coord.cv.notify_all();
        }
        coord
    }

    fn wait(&self) {
        let mut done = self.done.lock().unwrap_or_else(|p| p.into_inner());
        while !*done {
            let remaining = self.deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let (guard, result) = self
                .cv
                .wait_timeout(done, remaining)
                .unwrap_or_else(|p| p.into_inner());
            done = guard;
            if result.timed_out() {
                break;
            }
        }
    }
}

pub(crate) fn channel() -> &'static str {
    CHANNEL.get().copied().unwrap_or("unknown")
}

pub(crate) fn host() -> &'static str {
    configured(option_env!("POSTHOG_HOST")).unwrap_or("https://us.i.posthog.com")
}

pub(crate) fn configured(value: Option<&'static str>) -> Option<&'static str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn configured_token() -> Option<&'static str> {
    configured(option_env!("POSTHOG_PROJECT_TOKEN")).filter(|token| validate_token(token))
}

#[cfg(debug_assertions)]
pub(crate) fn preview(first_run: bool) {
    let _ = PREVIEW.set(());
    let _ = CHANNEL.set("preview");
    init(first_run, false);
    crate::logs::info("Local diagnostics preview", []);
}

pub(crate) fn is_preview() -> bool {
    #[cfg(debug_assertions)]
    return PREVIEW.get().is_some();
    #[cfg(not(debug_assertions))]
    false
}

pub(crate) fn available() -> bool {
    if cfg!(test) {
        return false;
    }
    if is_preview() {
        return true;
    }
    !cfg!(debug_assertions)
        && configured_token().is_some()
        && validate_production_host(host()).is_ok()
}

pub(crate) fn enabled() -> bool {
    CONTROLLER.is_enabled()
}

pub(crate) fn needs_choice() -> bool {
    available() && CONTROLLER.is_not_asked()
}

pub(crate) fn consent_revision() -> u64 {
    CONSENT_REVISION.load(Ordering::Acquire)
}

pub(crate) fn init(first_run: bool, packaged: bool) {
    PACKAGED.store(packaged, Ordering::Release);
    let _ = CHANNEL.set(if packaged { "store" } else { "github" });
    let dir = production_directory(packaged).ok();
    FIRST_RUN.store(
        first_run
            || (packaged
                && matches!(crate::package::welcome_seen(), Ok(false))
                && dir
                    .as_ref()
                    .is_some_and(|dir| !dir.join("analytics.json").exists())),
        Ordering::Relaxed,
    );
    crash::install_hook_once();
    if !available() {
        return;
    }
    let Some(dir) = dir else {
        return;
    };
    let revocation = production_revocation_store(&dir, packaged);
    let transport_factory: TransportFactory = if is_preview() {
        Arc::new(|| Ok(None))
    } else {
        Arc::new(|| {
            let token = configured_token()
                .context("Missing or invalid PostHog project token")?
                .to_owned();
            let validated_host = validate_production_host(host())?;
            Ok(Some(
                Arc::new(UreqTransport::new(validated_host, token)) as Arc<dyn TelemetryTransport>
            ))
        })
    };
    CONTROLLER.configure(dir, revocation, transport_factory, is_preview());
    CONTROLLER.init_from_disk(channel());
}

pub(crate) fn set_enabled(on: bool) -> Result<()> {
    ensure!(
        !on || available(),
        "Analytics is unavailable in this build."
    );
    let result = CONTROLLER.set_enabled(on, channel());
    if result.is_ok() {
        CONSENT_REVISION.fetch_add(1, Ordering::AcqRel);
        if on && FIRST_RUN.swap(false, Ordering::Relaxed) {
            capture("first_launch", []);
        }
    } else if !on {
        CONSENT_REVISION.fetch_add(1, Ordering::AcqRel);
    }
    result
}

pub(crate) fn active() {
    CONTROLLER.active();
}

pub(crate) fn capture<const N: usize>(name: &'static str, properties: [(&'static str, Value); N]) {
    capture_vec(name, properties.into_iter().collect());
}

pub(crate) fn capture_vec(name: &'static str, properties: Vec<(&'static str, Value)>) {
    if !matches!(
        name,
        "app_started"
            | "analytics_enabled"
            | "first_launch"
            | "update_failed"
            | "welcome_acknowledged"
            | "brightness_failed"
            | "hdr_failed"
            | "profile_apply_failed"
            | "profile_reverted"
    ) {
        active();
    }
    CONTROLLER.capture(name, properties);
}

pub(crate) fn failure(name: &'static str, stage: &'static str, error: &anyhow::Error) {
    failure_info(name, stage, classify_anyhow(error));
}

pub(crate) fn failure_velopack(name: &'static str, stage: &'static str, error: &velopack::Error) {
    failure_info(name, stage, classify_velopack(error));
}

pub(crate) fn failure_info(name: &'static str, stage: &'static str, info: FailureInfo) {
    capture_vec(name, info.event_properties(stage));
    crate::logs::error_with(name, info.log_attributes(stage));
}

pub(crate) fn enqueue_log(
    severity: Severity,
    message: &'static str,
    attributes: Vec<(&'static str, LogValue)>,
) {
    CONTROLLER.enqueue_log(severity, message, attributes);
}

/// Logs the stop line once and flushes queued telemetry within one shared
/// 600 ms absolute deadline across both `cx.on_app_quit` and `main.rs`.
pub(crate) fn shutdown() {
    let coord = SHUTDOWN_COORD.get_or_init(|| ShutdownCoordinator::start(SHUTDOWN_BUDGET));
    coord.wait();
}

/// Isolated storage per distribution channel so packaged MSIX builds never
/// inherit or resurrect an unpackaged GitHub consent file.
fn production_directory(packaged: bool) -> Result<PathBuf> {
    if is_preview() {
        return Ok(crate::data_dir()?.join("preview"));
    }
    if packaged {
        let local = crate::package::local_folder()
            .context("Could not resolve packaged application local folder")?;
        return Ok(local.join("telemetry"));
    }
    crate::data_dir()
}

fn production_revocation_store(dir: &std::path::Path, packaged: bool) -> Arc<dyn RevocationStore> {
    if is_preview() {
        Arc::new(SystemRevocationStore::Preview(dir.to_path_buf()))
    } else if packaged {
        Arc::new(SystemRevocationStore::Packaged)
    } else {
        Arc::new(SystemRevocationStore::Unpacked)
    }
}

fn windows_build() -> Option<u32> {
    static WINDOWS_BUILD: OnceLock<Option<u32>> = OnceLock::new();
    *WINDOWS_BUILD.get_or_init(|| {
        winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
            .ok()?
            .get_value::<String, _>("CurrentBuildNumber")
            .ok()?
            .parse()
            .ok()
    })
}

type TransportFactory = Arc<dyn Fn() -> Result<Option<Arc<dyn TelemetryTransport>>> + Send + Sync>;

struct ControllerInner {
    dir: Option<PathBuf>,
    revocation: Option<Arc<dyn RevocationStore>>,
    transport_factory: Option<TransportFactory>,
    preview_mode: bool,
    choice: Choice,
    worker: Option<WorkerHandle>,
    channel: &'static str,
    arm_global_crash_hook: bool,
}

struct AnalyticsController {
    enabled: AtomicBool,
    activity: ActivityTracker,
    storage_lock: Arc<Mutex<()>>,
    inner: Mutex<ControllerInner>,
}

impl AnalyticsController {
    fn new_global() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            activity: ActivityTracker::new(),
            storage_lock: Arc::new(Mutex::new(())),
            inner: Mutex::new(ControllerInner {
                dir: None,
                revocation: None,
                transport_factory: None,
                preview_mode: false,
                choice: Choice::NotAsked,
                worker: None,
                channel: "unknown",
                arm_global_crash_hook: true,
            }),
        }
    }

    #[cfg(test)]
    fn new_isolated(
        dir: PathBuf,
        revocation: Arc<dyn RevocationStore>,
        transport_factory: TransportFactory,
        channel: &'static str,
    ) -> Self {
        Self {
            enabled: AtomicBool::new(false),
            activity: ActivityTracker::new(),
            storage_lock: Arc::new(Mutex::new(())),
            inner: Mutex::new(ControllerInner {
                dir: Some(dir),
                revocation: Some(revocation),
                transport_factory: Some(transport_factory),
                preview_mode: false,
                choice: Choice::NotAsked,
                worker: None,
                channel,
                arm_global_crash_hook: false,
            }),
        }
    }

    fn configure(
        &self,
        dir: PathBuf,
        revocation: Arc<dyn RevocationStore>,
        transport_factory: TransportFactory,
        preview_mode: bool,
    ) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        inner.dir = Some(dir);
        inner.revocation = Some(revocation);
        inner.transport_factory = Some(transport_factory);
        inner.preview_mode = preview_mode;
    }

    fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    fn is_not_asked(&self) -> bool {
        let Ok(inner) = self.inner.lock() else {
            return false;
        };
        matches!(inner.choice, Choice::NotAsked)
    }

    fn init_from_disk(&self, channel: &'static str) {
        let (dir, revocation, transport_factory, preview_mode, arm_hook) = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            inner.channel = channel;
            let (Some(dir), Some(revocation), Some(factory)) = (
                inner.dir.clone(),
                inner.revocation.clone(),
                inner.transport_factory.clone(),
            ) else {
                return;
            };
            (
                dir,
                revocation,
                factory,
                inner.preview_mode,
                inner.arm_global_crash_hook,
            )
        };

        let saved = load_effective_choice(&dir, revocation.as_ref());
        let Choice::Granted { consent, decision } = saved else {
            self.enabled.store(false, Ordering::Release);
            self.activity.clear();
            {
                let _storage = self
                    .storage_lock
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                if arm_hook {
                    crash::disarm(&dir);
                } else {
                    crash::purge_all(&dir);
                }
                activity::remove_file(&dir);
            }
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            inner.choice = saved;
            return;
        };

        let worker = match spawn_worker_if_needed(
            &transport_factory,
            preview_mode,
            channel,
            Arc::clone(&self.storage_lock),
        ) {
            Ok(worker) => worker,
            Err(_) => {
                self.enabled.store(false, Ordering::Release);
                return;
            }
        };

        let generation = consent.effective_generation();
        let seed_day = activity::load_day(&dir, generation).or(consent.last_active_day);
        self.activity.seed(seed_day);

        let pending_crashes = crash::load_pending(&dir, consent.id, generation, now_unix_millis());
        if let Some(worker) = &worker {
            for (path, record) in pending_crashes {
                let event = crash::build_exception_event(&record);
                let _ = worker.try_send(WorkerMsg::Crash { path, event });
            }
        }

        if arm_hook && !preview_mode {
            let existing_crash_count = crash::count_existing_files(&dir);
            crash::arm(ArmedCrashContext::new(
                dir.clone(),
                consent.id,
                generation,
                env!("CARGO_PKG_VERSION"),
                channel,
                windows_build(),
                existing_crash_count,
            ));
        }

        {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            inner.choice = Choice::Granted {
                consent: consent.clone(),
                decision,
            };
            inner.worker = worker;
        }
        self.enabled.store(true, Ordering::Release);
        self.capture("app_started", Vec::new());
    }

    fn set_enabled(&self, on: bool, channel: &'static str) -> Result<()> {
        if !on {
            return self.disable();
        }
        if self.is_enabled() {
            return Ok(());
        }
        self.enable(channel)
    }

    fn disable(&self) -> Result<()> {
        // 1. Immediately close atomic gate & cancel active worker before I/O.
        self.enabled.store(false, Ordering::Release);
        self.activity.clear();

        let (dir, revocation, old_worker, preview_mode, arm_hook) = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            inner.choice = Choice::decided(false);
            (
                inner.dir.clone(),
                inner.revocation.clone(),
                inner.worker.take(),
                inner.preview_mode,
                inner.arm_global_crash_hook,
            )
        };

        if let Some(worker) = old_worker {
            worker.stop_discard();
        }

        if preview_mode {
            eprintln!("[local only] Diagnostics off");
        }

        let Some(dir) = dir else {
            return Ok(());
        };

        // 2. Coordinate cleanup with any in-flight worker activity write so
        // `activity.json` can never reappear after opt-out.
        {
            let _storage = self
                .storage_lock
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            if arm_hook {
                crash::disarm(&dir);
            } else {
                crash::purge_all(&dir);
            }
            activity::remove_file(&dir);
        }

        // 3. Persist independent revocation marker FIRST, then replace analytics.json.
        let revocation_saved = revocation
            .as_ref()
            .is_some_and(|store| store.set_revoked(true).is_ok());
        let file_result = save_choice(&dir, &Choice::decided(false));

        if file_result.is_ok() || revocation_saved {
            if file_result.is_err() {
                crate::logs::local_error("Consent file update deferred to revocation record");
            }
            Ok(())
        } else {
            file_result
                .context("Could not save your privacy choice. Analytics is off for this session.")
        }
    }

    fn enable(&self, channel: &'static str) -> Result<()> {
        let (dir, revocation, transport_factory, preview_mode, arm_hook) = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            inner.channel = channel;
            let dir = inner
                .dir
                .clone()
                .context("Analytics storage is not configured.")?;
            let revocation = inner
                .revocation
                .clone()
                .context("Analytics revocation store is not configured.")?;
            let factory = inner
                .transport_factory
                .clone()
                .context("Analytics transport is not configured.")?;
            (
                dir,
                revocation,
                factory,
                inner.preview_mode,
                inner.arm_global_crash_hook,
            )
        };

        let choice = Choice::decided(true);
        let Choice::Granted { ref consent, .. } = choice else {
            unreachable!();
        };

        // Step 1: Establish a durable revoked barrier BEFORE writing the grant
        // so any crash or failure mid-enable fails closed on restart.
        revocation
            .set_revoked(true)
            .context("Could not prepare analytics revocation state.")?;

        // Purge any leftover crash/activity data from earlier identities.
        {
            let _storage = self
                .storage_lock
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            crash::purge_all(&dir);
            activity::remove_file(&dir);
        }

        // Step 2: Persist the new grant file while the revocation barrier is active.
        save_choice(&dir, &choice).context("Could not save your privacy choice.")?;

        // Step 3: Spawn worker before committing.
        let worker = match spawn_worker_if_needed(
            &transport_factory,
            preview_mode,
            channel,
            Arc::clone(&self.storage_lock),
        ) {
            Ok(worker) => worker,
            Err(error) => {
                let _ = save_choice(&dir, &Choice::decided(false));
                return Err(error);
            }
        };

        // Step 4: Clear revocation barrier as the final durable commit.
        if let Err(error) = revocation.set_revoked(false) {
            if let Some(worker) = worker {
                worker.stop_discard();
            }
            let _ = save_choice(&dir, &Choice::decided(false));
            return Err(error).context("Could not update analytics revocation state.");
        }

        let generation = consent.effective_generation();
        if arm_hook && !preview_mode {
            let existing_crash_count = crash::count_existing_files(&dir);
            crash::arm(ArmedCrashContext::new(
                dir.clone(),
                consent.id,
                generation,
                env!("CARGO_PKG_VERSION"),
                channel,
                windows_build(),
                existing_crash_count,
            ));
        }

        let previous_worker = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            inner.choice = choice;
            std::mem::replace(&mut inner.worker, worker)
        };
        if let Some(old) = previous_worker {
            old.stop_discard();
        }
        self.activity.clear();
        self.enabled.store(true, Ordering::Release);
        self.capture("analytics_enabled", Vec::new());
        Ok(())
    }

    fn active(&self) {
        if !self.is_enabled() {
            return;
        }
        let day = now_unix_millis() / 86_400_000;
        let Some(previous_day) = self.activity.try_claim_day(day) else {
            return;
        };
        let queued = {
            let Ok(inner) = self.inner.lock() else {
                self.activity.revert_day(day, previous_day);
                return;
            };
            let Choice::Granted { consent, .. } = &inner.choice else {
                self.activity.revert_day(day, previous_day);
                return;
            };
            let event = build_event("app_active", consent, inner.channel, Vec::new());
            if inner.preview_mode {
                if let Some(dir) = &inner.dir {
                    let _storage = self
                        .storage_lock
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    activity::save_day(dir, consent.effective_generation(), day);
                }
                eprintln!(
                    "[local only] {} {} {:?}",
                    event.event, event.distinct_id, event.properties
                );
                true
            } else if let Some(worker) = &inner.worker
                && let Some(dir) = &inner.dir
            {
                worker.try_send(WorkerMsg::DailyActive {
                    event,
                    dir: dir.clone(),
                    generation: consent.effective_generation(),
                    day,
                })
            } else {
                false
            }
        };
        if !queued {
            self.activity.revert_day(day, previous_day);
        }
    }

    fn capture(&self, name: &'static str, properties: Vec<(&'static str, Value)>) {
        if !self.is_enabled() {
            return;
        }
        let Ok(inner) = self.inner.lock() else {
            return;
        };
        let Choice::Granted { consent, .. } = &inner.choice else {
            return;
        };
        let event = build_event(name, consent, inner.channel, properties);
        if inner.preview_mode {
            eprintln!(
                "[local only] {} {} {:?}",
                event.event, event.distinct_id, event.properties
            );
        } else if let Some(worker) = &inner.worker {
            let _ = worker.try_send(WorkerMsg::Event(event));
        }
    }

    fn enqueue_log(
        &self,
        severity: Severity,
        message: &'static str,
        attributes: Vec<(&'static str, LogValue)>,
    ) {
        if !self.is_enabled() {
            return;
        }
        let Ok(inner) = self.inner.lock() else {
            return;
        };
        if inner.preview_mode {
            return;
        }
        if let Some(worker) = &inner.worker {
            let _ = worker.try_send(WorkerMsg::Log(OtlpLogRecord {
                time_unix_nano: now_unix_nanos(),
                severity,
                body: message,
                attributes,
            }));
        }
    }

    fn shutdown_until(&self, deadline: Instant) {
        self.enabled.store(false, Ordering::Release);
        let worker = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            inner.worker.take()
        };
        if let Some(worker) = worker {
            worker.shutdown_until(deadline);
        }
    }

    #[cfg(test)]
    fn disable_and_join_for_test(&self) -> Result<()> {
        self.enabled.store(false, Ordering::Release);
        self.activity.clear();
        let old_worker = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            inner.worker.take()
        };
        if let Some(worker) = old_worker {
            worker.stop_discard();
            worker.join_for_test();
        }
        self.disable()
    }

    #[cfg(test)]
    fn flush_for_test(&self, timeout: Duration) -> bool {
        let Ok(inner) = self.inner.lock() else {
            return false;
        };
        inner
            .worker
            .as_ref()
            .is_some_and(|worker| worker.flush_blocking(timeout))
    }
}

fn spawn_worker_if_needed(
    factory: &TransportFactory,
    preview_mode: bool,
    channel: &'static str,
    storage_lock: Arc<Mutex<()>>,
) -> Result<Option<WorkerHandle>> {
    if preview_mode {
        return Ok(None);
    }
    let Some(transport) = factory()? else {
        return Ok(None);
    };
    let resource = LogResource {
        service_version: env!("CARGO_PKG_VERSION"),
        channel,
    };
    Ok(Some(WorkerHandle::spawn(
        transport,
        resource,
        storage_lock,
    )?))
}

fn build_event(
    name: &'static str,
    consent: &Consent,
    channel: &'static str,
    extra: Vec<(&'static str, Value)>,
) -> CaptureEvent {
    let mut properties = Map::new();
    properties.insert("$geoip_disable".into(), Value::Bool(true));
    properties.insert("$lib".into(), Value::String("displayrig".into()));
    properties.insert(
        "$lib_version".into(),
        Value::String(env!("CARGO_PKG_VERSION").into()),
    );
    properties.insert("$os".into(), Value::String("Windows".into()));
    properties.insert(
        "app_version".into(),
        Value::String(env!("CARGO_PKG_VERSION").into()),
    );
    properties.insert("channel".into(), Value::String(channel.into()));
    if let Some(build) = windows_build() {
        properties.insert("windows_build".into(), Value::from(build));
    }
    for (key, value) in extra {
        properties.insert(key.into(), value);
    }
    CaptureEvent::new_with_identity(
        name,
        Uuid::new_v4(),
        consent.id,
        format_rfc3339_millis(now_unix_millis()),
        properties,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;
    use std::thread;

    struct MemoryRevocation {
        revoked: AtomicBool,
    }

    impl MemoryRevocation {
        fn new() -> Self {
            Self {
                revoked: AtomicBool::new(false),
            }
        }
    }

    impl RevocationStore for MemoryRevocation {
        fn is_revoked(&self) -> Result<bool> {
            Ok(self.revoked.load(Ordering::Acquire))
        }

        fn set_revoked(&self, revoked: bool) -> Result<()> {
            self.revoked.store(revoked, Ordering::Release);
            Ok(())
        }
    }

    struct RecordingTransport {
        events: Mutex<Vec<CaptureEvent>>,
        logs: Mutex<Vec<OtlpLogRecord>>,
        request_ids: Mutex<Vec<(Uuid, u32)>>,
        event_verdict: Mutex<transport::EventVerdict>,
        log_verdict: Mutex<transport::LogVerdict>,
        log_attempts: AtomicUsize,
        delay: Mutex<Duration>,
    }

    impl RecordingTransport {
        fn new() -> Self {
            Self {
                events: Mutex::new(Vec::new()),
                logs: Mutex::new(Vec::new()),
                request_ids: Mutex::new(Vec::new()),
                event_verdict: Mutex::new(transport::EventVerdict::Accepted),
                log_verdict: Mutex::new(transport::LogVerdict::Accepted),
                log_attempts: AtomicUsize::new(0),
                delay: Mutex::new(Duration::ZERO),
            }
        }
    }

    impl TelemetryTransport for RecordingTransport {
        fn send_events(
            &self,
            batch: &[CaptureEvent],
            request_id: Uuid,
            attempt: u32,
            _timeout: Option<Duration>,
        ) -> transport::EventBatchOutcome {
            let delay = *self.delay.lock().unwrap();
            if !delay.is_zero() {
                thread::sleep(delay);
            }
            self.request_ids.lock().unwrap().push((request_id, attempt));
            let verdict = *self.event_verdict.lock().unwrap();
            if verdict == transport::EventVerdict::Accepted {
                self.events.lock().unwrap().extend(batch.iter().cloned());
            }
            transport::EventBatchOutcome {
                verdicts: batch.iter().map(|event| (event.uuid, verdict)).collect(),
                retry_after: None,
            }
        }

        fn send_logs(
            &self,
            logs: &[OtlpLogRecord],
            _resource: &LogResource,
            _timeout: Option<Duration>,
        ) -> transport::LogBatchOutcome {
            self.log_attempts.fetch_add(1, Ordering::Relaxed);
            let verdict = *self.log_verdict.lock().unwrap();
            if verdict == transport::LogVerdict::Accepted {
                self.logs.lock().unwrap().extend(logs.iter().cloned());
            }
            transport::LogBatchOutcome {
                verdict,
                retry_after: None,
            }
        }
    }

    fn make_controller(
        dir: &std::path::Path,
        revocation: Arc<dyn RevocationStore>,
        transport: Arc<RecordingTransport>,
    ) -> AnalyticsController {
        let factory: TransportFactory =
            Arc::new(move || Ok(Some(Arc::clone(&transport) as Arc<dyn TelemetryTransport>)));
        AnalyticsController::new_isolated(dir.to_path_buf(), revocation, factory, "github")
    }

    #[test]
    fn consent_lifecycle_generates_fresh_ids_and_revokes_cleanly() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let revocation = Arc::new(MemoryRevocation::new());
        let transport = Arc::new(RecordingTransport::new());
        let ctrl = make_controller(dir.path(), revocation.clone(), transport.clone());

        ctrl.init_from_disk("github");
        assert!(!ctrl.is_enabled());
        assert!(transport.events.lock().unwrap().is_empty());

        ctrl.set_enabled(true, "github")?;
        ctrl.active();
        assert!(ctrl.flush_for_test(Duration::from_secs(2)));
        let first_id = transport.events.lock().unwrap()[0].distinct_id.clone();

        let path = consent::consent_path(dir.path());
        let mut perms = std::fs::metadata(&path)?.permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms)?;

        ctrl.set_enabled(false, "github")?;
        assert!(!ctrl.is_enabled());
        assert!(revocation.is_revoked()?);

        let transport2 = Arc::new(RecordingTransport::new());
        let ctrl2 = make_controller(dir.path(), revocation.clone(), transport2.clone());
        ctrl2.init_from_disk("github");
        assert!(!ctrl2.is_enabled());
        assert!(transport2.events.lock().unwrap().is_empty());

        ctrl2.set_enabled(true, "github")?;
        assert!(ctrl2.flush_for_test(Duration::from_secs(2)));
        let second_id = transport2.events.lock().unwrap()[0].distinct_id.clone();
        assert_ne!(first_id, second_id);

        ctrl2.shutdown_until(Instant::now() + Duration::from_millis(500));
        Ok(())
    }

    #[test]
    fn crash_journal_only_deletes_after_explicit_server_acceptance() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let revocation = Arc::new(MemoryRevocation::new());
        let transport1 = Arc::new(RecordingTransport::new());
        let ctrl1 = make_controller(dir.path(), revocation.clone(), transport1.clone());
        ctrl1.set_enabled(true, "github")?;
        let (distinct_id, generation) = {
            let inner = ctrl1.inner.lock().unwrap();
            let Choice::Granted { consent, .. } = &inner.choice else {
                panic!("expected grant");
            };
            (consent.id, consent.effective_generation())
        };
        let crash_dir = crash::crash_dir(dir.path());
        std::fs::create_dir_all(&crash_dir)?;
        let ctx = ArmedCrashContext::new(
            dir.path().to_path_buf(),
            distinct_id,
            generation,
            env!("CARGO_PKG_VERSION"),
            "github",
            Some(26100),
            0,
        );
        let crash_path = crash::write_record(&ctx, "src/app/brightness.rs", 375, 8).unwrap();
        ctrl1.shutdown_until(Instant::now() + Duration::from_millis(300));

        // Restart 1: Unacknowledged 200 (missing UUID / malformed body) MUST keep file on disk!
        let transport2 = Arc::new(RecordingTransport::new());
        *transport2.event_verdict.lock().unwrap() = transport::EventVerdict::Unacknowledged;
        let ctrl2 = make_controller(dir.path(), revocation.clone(), transport2.clone());
        ctrl2.init_from_disk("github");
        assert!(ctrl2.flush_for_test(Duration::from_secs(2)));
        assert!(crash_path.exists());
        ctrl2.shutdown_until(Instant::now() + Duration::from_millis(300));

        // Restart 2: Retryable failure MUST keep file on disk!
        let transport3 = Arc::new(RecordingTransport::new());
        *transport3.event_verdict.lock().unwrap() = transport::EventVerdict::Retryable;
        let ctrl3 = make_controller(dir.path(), revocation.clone(), transport3.clone());
        ctrl3.init_from_disk("github");
        assert!(ctrl3.flush_for_test(Duration::from_secs(2)));
        assert!(crash_path.exists());
        ctrl3.shutdown_until(Instant::now() + Duration::from_millis(300));

        // Restart 3: Explicit acceptance delivers exception with stable UUID and deletes file!
        let transport4 = Arc::new(RecordingTransport::new());
        let ctrl4 = make_controller(dir.path(), revocation, transport4.clone());
        ctrl4.init_from_disk("github");
        assert!(ctrl4.flush_for_test(Duration::from_secs(2)));
        assert!(!crash_path.exists());

        let events = transport4.events.lock().unwrap();
        let exc = events
            .iter()
            .find(|e| e.event == "$exception")
            .expect("replayed crash exception");
        assert_eq!(
            exc.properties["$exception_fingerprint"],
            "displayrig:panic:src/app/brightness.rs:375"
        );
        assert_eq!(exc.properties["$geoip_disable"], true);
        assert_eq!(exc.options["process_person_profile"], false);
        ctrl4.shutdown_until(Instant::now() + Duration::from_millis(300));
        Ok(())
    }

    #[test]
    fn shutdown_enforces_budget_even_with_saturated_channel_and_stalled_transport() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let revocation = Arc::new(MemoryRevocation::new());
        let transport = Arc::new(RecordingTransport::new());
        *transport.delay.lock().unwrap() = Duration::from_secs(5);
        let ctrl = make_controller(dir.path(), revocation, transport);
        ctrl.set_enabled(true, "github")?;
        // Saturate the entire 512-slot channel while the worker is stalled in HTTP.
        for _ in 0..(worker::CHANNEL_CAPACITY + 64) {
            ctrl.capture("profile_applied", Vec::new());
        }

        let start = Instant::now();
        ctrl.shutdown_until(start + Duration::from_millis(250));
        assert!(
            start.elapsed() < Duration::from_millis(750),
            "shutdown exceeded budget: {:?}",
            start.elapsed()
        );
        Ok(())
    }

    #[test]
    fn ureq_transport_delivers_capture_v1_and_otlp_json_and_checks_uuid_acks() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let received = Arc::new(Mutex::new(Vec::<String>::new()));
        let count = Arc::new(AtomicUsize::new(0));
        let srv_received = Arc::clone(&received);
        let srv_count = Arc::clone(&count);
        // Request 0: proper UUID-keyed Capture v1 ack.
        // Request 1: empty 200 `{}` (must NOT count as Accepted!).
        // Request 2: HTTP 302 redirect (must be Retryable, never Rejected!).
        // Request 3: OTLP logs 200 `{}`.
        let server = thread::spawn(move || {
            for req_idx in 0..4 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut data = Vec::new();
                let mut buf = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                while let Ok(n) = stream.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    data.extend_from_slice(&buf[..n]);
                    if header_end.is_none()
                        && let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        let end = pos + 4;
                        header_end = Some(end);
                        let headers = String::from_utf8_lossy(&data[..pos]);
                        for line in headers.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(end) = header_end
                        && data.len() >= end + content_len
                    {
                        break;
                    }
                }
                let raw = String::from_utf8_lossy(&data).into_owned();
                let body_str = header_end
                    .map(|end| String::from_utf8_lossy(&data[end..]).into_owned())
                    .unwrap_or_default();
                srv_received.lock().unwrap().push(raw);
                srv_count.fetch_add(1, Ordering::Relaxed);

                let resp = if req_idx == 0 {
                    let parsed: Value = serde_json::from_str(&body_str).unwrap();
                    let uuid = parsed["batch"][0]["uuid"].as_str().unwrap();
                    let resp_body = format!(r#"{{"results":{{"{uuid}":{{"result":"ok"}}}}}}"#);
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    )
                } else if req_idx == 2 {
                    "HTTP/1.1 302 Found\r\nLocation: https://captive.example/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_owned()
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}"
                        .to_owned()
                };
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let host = transport::normalize_and_validate_host(&format!("http://{addr}"), true)?;
        let tx = UreqTransport::new(host, "phc_test_token_12345".into());
        let consent = Consent::new_grant();
        let ev = build_event("app_started", &consent, "github", Vec::new());

        let ok_outcome = tx.send_events(
            std::slice::from_ref(&ev),
            Uuid::new_v4(),
            1,
            Some(Duration::from_secs(2)),
        );
        assert_eq!(
            ok_outcome.verdicts.get(&ev.uuid),
            Some(&transport::EventVerdict::Accepted)
        );

        let unacked_outcome = tx.send_events(
            std::slice::from_ref(&ev),
            Uuid::new_v4(),
            2,
            Some(Duration::from_secs(2)),
        );
        assert_eq!(
            unacked_outcome.verdicts.get(&ev.uuid),
            Some(&transport::EventVerdict::Unacknowledged)
        );

        let redirect_outcome = tx.send_events(
            std::slice::from_ref(&ev),
            Uuid::new_v4(),
            3,
            Some(Duration::from_secs(2)),
        );
        assert_eq!(
            redirect_outcome.verdicts.get(&ev.uuid),
            Some(&transport::EventVerdict::Retryable)
        );

        let log_outcome = tx.send_logs(
            &[OtlpLogRecord {
                time_unix_nano: now_unix_nanos(),
                severity: Severity::Error,
                body: "brightness_failed",
                attributes: vec![("stage", "hardware".into())],
            }],
            &LogResource {
                service_version: "0.7.0",
                channel: "github",
            },
            Some(Duration::from_secs(2)),
        );
        assert_eq!(log_outcome.verdict, transport::LogVerdict::Accepted);
        let _ = server.join();
        assert_eq!(count.load(Ordering::Relaxed), 4);
        let requests = received.lock().unwrap();
        assert!(requests[0].contains("POST /i/v1/analytics/events HTTP/1.1"));
        assert!(
            requests[0]
                .to_ascii_lowercase()
                .contains("authorization: bearer phc_test_token_12345")
        );
        assert!(requests[0].contains("posthog-request-id"));
        assert!(requests[0].contains("\"$geoip_disable\":true"));
        assert!(requests[3].contains("POST /i/v1/logs HTTP/1.1"));
        assert!(requests[3].contains("\"resourceLogs\""));
        assert!(requests[3].contains("\"brightness_failed\""));
        Ok(())
    }

    #[test]
    fn twenty_enable_disable_cycles_rotate_ids_and_cleanly_stop_workers() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let revocation = Arc::new(MemoryRevocation::new());
        let transport = Arc::new(RecordingTransport::new());
        let ctrl = make_controller(dir.path(), revocation, transport.clone());
        let mut seen_ids = std::collections::BTreeSet::new();

        for _ in 0..20 {
            ctrl.set_enabled(true, "github")?;
            let id = {
                let inner = ctrl.inner.lock().unwrap();
                let Choice::Granted { consent, .. } = &inner.choice else {
                    panic!("expected grant");
                };
                consent.id
            };
            assert!(seen_ids.insert(id), "expected fresh installation id");
            ctrl.disable_and_join_for_test()?;
            assert!(!ctrl.is_enabled());
        }
        assert_eq!(seen_ids.len(), 20);
        Ok(())
    }

    #[test]
    fn delayed_activity_write_cannot_restore_consent_after_opt_out() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let revocation = Arc::new(MemoryRevocation::new());
        let transport = Arc::new(RecordingTransport::new());
        let ctrl = make_controller(dir.path(), revocation.clone(), transport);
        ctrl.set_enabled(true, "github")?;
        let old_gen = {
            let inner = ctrl.inner.lock().unwrap();
            let Choice::Granted { consent, .. } = &inner.choice else {
                panic!("expected grant");
            };
            consent.effective_generation()
        };
        ctrl.disable_and_join_for_test()?;

        activity::save_day(dir.path(), old_gen, 20999);

        let transport2 = Arc::new(RecordingTransport::new());
        let ctrl2 = make_controller(dir.path(), revocation, transport2.clone());
        ctrl2.init_from_disk("github");
        assert!(!ctrl2.is_enabled());
        assert!(transport2.events.lock().unwrap().is_empty());
        Ok(())
    }

    #[test]
    fn capture_retries_preserve_request_id_and_logs_stop_after_bounded_attempts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let revocation = Arc::new(MemoryRevocation::new());
        let transport = Arc::new(RecordingTransport::new());
        *transport.event_verdict.lock().unwrap() = transport::EventVerdict::Retryable;
        *transport.log_verdict.lock().unwrap() = transport::LogVerdict::Retryable;
        let ctrl = make_controller(dir.path(), revocation, transport.clone());
        ctrl.set_enabled(true, "github")?;
        ctrl.enqueue_log(Severity::Error, "brightness_failed", Vec::new());

        // Flush attempt 1, wait past 500ms backoff, flush attempt 2, wait past 1s, flush attempt 3.
        assert!(ctrl.flush_for_test(Duration::from_secs(2)));
        thread::sleep(Duration::from_millis(600));
        assert!(ctrl.flush_for_test(Duration::from_secs(2)));
        thread::sleep(Duration::from_millis(1100));
        assert!(ctrl.flush_for_test(Duration::from_secs(2)));

        let attempts = transport.request_ids.lock().unwrap().clone();
        assert!(attempts.len() >= 2, "expected retries: {attempts:?}");
        let first_id = attempts[0].0;
        assert!(
            attempts.iter().all(|(id, _)| *id == first_id),
            "retry request_id changed across attempts: {attempts:?}"
        );
        assert_eq!(attempts[0].1, 1);
        assert_eq!(attempts[1].1, 2);

        // Log batch must stop retrying after MAX_LOG_ATTEMPTS (2).
        let log_attempts = transport.log_attempts.load(Ordering::Relaxed);
        assert_eq!(log_attempts, 2, "expected exactly 2 bounded log attempts");

        ctrl.shutdown_until(Instant::now() + Duration::from_millis(300));
        Ok(())
    }

    #[test]
    fn debug_and_test_builds_never_send_to_production() {
        assert!(!available());
        assert!(set_enabled(true).is_err());
        assert!(!enabled());
    }
}
