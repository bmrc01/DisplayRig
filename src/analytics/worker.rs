//! Single consent-scoped background telemetry worker.
//!
//! Spawns at most one thread while telemetry sharing is enabled, batches
//! analytics events and OTLP logs, preserves Capture v1 retry identity and
//! backoff, deletes crash journal records only on explicit server acceptance,
//! serializes daily activity writes with opt-out cleanup, and enforces a strict
//! non-blocking shutdown deadline even under a saturated channel.
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::activity;
use super::crash;
use super::transport::{
    CaptureEvent, EventVerdict, LogResource, LogVerdict, OtlpLogRecord, TelemetryTransport,
};

pub(crate) const CHANNEL_CAPACITY: usize = 512;
const MAX_QUEUED_EVENTS: usize = 256;
const MAX_QUEUED_LOGS: usize = 256;
const MAX_BATCH_SIZE: usize = 32;
const FLUSH_INTERVAL: Duration = Duration::from_secs(2);
const BASE_RETRY_BACKOFF: Duration = Duration::from_millis(500);
const MAX_EVENT_ATTEMPTS: u32 = 3;
const MAX_LOG_ATTEMPTS: u32 = 2;

pub(crate) enum WorkerMsg {
    Event(CaptureEvent),
    DailyActive {
        event: CaptureEvent,
        dir: PathBuf,
        generation: Uuid,
        day: u64,
    },
    Crash {
        path: PathBuf,
        event: CaptureEvent,
    },
    Log(OtlpLogRecord),
    #[cfg(test)]
    Flush {
        done: mpsc::SyncSender<()>,
    },
}

struct PendingEvent {
    event: CaptureEvent,
    crash_path: Option<PathBuf>,
}

struct RetryEventBatch {
    request_id: Uuid,
    events: Vec<PendingEvent>,
    attempt: u32,
    next_eligible: Instant,
}

struct RetryLogBatch {
    logs: Vec<OtlpLogRecord>,
    attempt: u32,
    next_eligible: Instant,
}

struct ShutdownSignal {
    requested: AtomicBool,
    deadline: Mutex<Option<Instant>>,
    done_lock: Mutex<bool>,
    done_cv: Condvar,
}

impl ShutdownSignal {
    fn new() -> Self {
        Self {
            requested: AtomicBool::new(false),
            deadline: Mutex::new(None),
            done_lock: Mutex::new(false),
            done_cv: Condvar::new(),
        }
    }

    fn request(&self, deadline: Instant) {
        let mut guard = self
            .deadline
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if guard.is_none() {
            *guard = Some(deadline);
        }
        self.requested.store(true, Ordering::Release);
    }

    fn deadline(&self) -> Option<Instant> {
        if !self.requested.load(Ordering::Acquire) {
            return None;
        }
        *self
            .deadline
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn mark_finished(&self) {
        let mut done = self
            .done_lock
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *done = true;
        self.done_cv.notify_all();
    }

    fn wait_until(&self, deadline: Instant) {
        let mut done = self
            .done_lock
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        while !*done {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let (guard, result) = self
                .done_cv
                .wait_timeout(done, remaining)
                .unwrap_or_else(|poison| poison.into_inner());
            done = guard;
            if result.timed_out() {
                break;
            }
        }
    }
}

pub(crate) struct WorkerHandle {
    tx: Mutex<Option<mpsc::SyncSender<WorkerMsg>>>,
    cancelled: Arc<AtomicBool>,
    shutdown: Arc<ShutdownSignal>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl WorkerHandle {
    pub(crate) fn spawn(
        transport: Arc<dyn TelemetryTransport>,
        resource: LogResource,
        storage_lock: Arc<Mutex<()>>,
    ) -> anyhow::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(CHANNEL_CAPACITY);
        let cancelled = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(ShutdownSignal::new());
        let worker_cancelled = Arc::clone(&cancelled);
        let worker_shutdown = Arc::clone(&shutdown);
        let join = thread::Builder::new()
            .name("displayrig-telemetry".into())
            .spawn(move || {
                run_loop(
                    rx,
                    transport,
                    resource,
                    worker_cancelled,
                    worker_shutdown,
                    storage_lock,
                )
            })?;
        Ok(Self {
            tx: Mutex::new(Some(tx)),
            cancelled,
            shutdown,
            join: Mutex::new(Some(join)),
        })
    }

    /// Attempts to enqueue a message without blocking. Returns `true` if queued.
    pub(crate) fn try_send(&self, msg: WorkerMsg) -> bool {
        if self.cancelled.load(Ordering::Acquire) || self.shutdown.requested.load(Ordering::Acquire)
        {
            return false;
        }
        let guard = self.tx.lock().unwrap_or_else(|poison| poison.into_inner());
        guard.as_ref().is_some_and(|tx| tx.try_send(msg).is_ok())
    }

    /// Cancels all queued work immediately without blocking the caller.
    /// The worker exits as soon as any in-flight request returns.
    pub(crate) fn stop_discard(&self) {
        self.cancelled.store(true, Ordering::Release);
        let mut tx = self.tx.lock().unwrap_or_else(|poison| poison.into_inner());
        *tx = None;
    }

    /// Requests a bounded flush without ever blocking on a saturated channel,
    /// waiting strictly until `deadline` before cancelling and returning.
    pub(crate) fn shutdown_until(&self, deadline: Instant) {
        self.shutdown.request(deadline);
        // Closing the channel wakes the worker immediately without blocking even
        // when all 512 channel slots are full.
        {
            let mut tx = self.tx.lock().unwrap_or_else(|poison| poison.into_inner());
            *tx = None;
        }
        self.shutdown.wait_until(deadline);
        self.cancelled.store(true, Ordering::Release);
        if let Some(handle) = self
            .join
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take()
            && handle.is_finished()
        {
            let _ = handle.join();
        }
    }

    #[cfg(test)]
    pub(crate) fn flush_blocking(&self, timeout: Duration) -> bool {
        let (done, finished) = mpsc::sync_channel(1);
        {
            let guard = self.tx.lock().unwrap_or_else(|poison| poison.into_inner());
            let Some(tx) = guard.as_ref() else {
                return false;
            };
            if tx.send(WorkerMsg::Flush { done }).is_err() {
                return false;
            }
        }
        finished.recv_timeout(timeout).is_ok()
    }

    #[cfg(test)]
    pub(crate) fn join_for_test(&self) {
        if let Some(handle) = self
            .join
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take()
        {
            let _ = handle.join();
        }
    }
}

struct WorkerState {
    fresh_events: VecDeque<PendingEvent>,
    retry_events: VecDeque<RetryEventBatch>,
    fresh_logs: VecDeque<OtlpLogRecord>,
    retry_logs: VecDeque<RetryLogBatch>,
    next_flush: Instant,
}

impl WorkerState {
    fn new() -> Self {
        Self {
            fresh_events: VecDeque::new(),
            retry_events: VecDeque::new(),
            fresh_logs: VecDeque::new(),
            retry_logs: VecDeque::new(),
            next_flush: Instant::now() + FLUSH_INTERVAL,
        }
    }

    fn is_idle(&self) -> bool {
        self.fresh_events.is_empty()
            && self.retry_events.is_empty()
            && self.fresh_logs.is_empty()
            && self.retry_logs.is_empty()
    }

    fn next_wakeup(&self) -> Duration {
        let now = Instant::now();
        let mut earliest = if self.fresh_events.is_empty() && self.fresh_logs.is_empty() {
            now + FLUSH_INTERVAL
        } else {
            self.next_flush
        };
        if let Some(batch) = self.retry_events.front() {
            earliest = earliest.min(batch.next_eligible);
        }
        if let Some(batch) = self.retry_logs.front() {
            earliest = earliest.min(batch.next_eligible);
        }
        earliest.saturating_duration_since(now)
    }
}

fn run_loop(
    rx: mpsc::Receiver<WorkerMsg>,
    transport: Arc<dyn TelemetryTransport>,
    resource: LogResource,
    cancelled: Arc<AtomicBool>,
    shutdown: Arc<ShutdownSignal>,
    storage_lock: Arc<Mutex<()>>,
) {
    let mut state = WorkerState::new();

    loop {
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        let wait = state.next_wakeup();
        match rx.recv_timeout(wait) {
            Ok(msg) => {
                handle_msg(
                    msg,
                    &mut state,
                    &transport,
                    &resource,
                    &cancelled,
                    &storage_lock,
                );
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                flush_all(&mut state, &transport, &resource, &cancelled, None);
                state.next_flush = Instant::now() + FLUSH_INTERVAL;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Some(deadline) = shutdown.deadline() {
                    // Drain any remaining buffered messages before the bounded flush.
                    while let Ok(msg) = rx.try_recv() {
                        if cancelled.load(Ordering::Acquire) || Instant::now() >= deadline {
                            break;
                        }
                        ingest_only(msg, &mut state, &cancelled, &storage_lock);
                    }
                    flush_all(
                        &mut state,
                        &transport,
                        &resource,
                        &cancelled,
                        Some(deadline),
                    );
                }
                break;
            }
        }
    }

    shutdown.mark_finished();
}

fn ingest_only(
    msg: WorkerMsg,
    state: &mut WorkerState,
    cancelled: &Arc<AtomicBool>,
    storage_lock: &Arc<Mutex<()>>,
) {
    match msg {
        WorkerMsg::Event(event) => push_bounded_event(
            &mut state.fresh_events,
            PendingEvent {
                event,
                crash_path: None,
            },
        ),
        WorkerMsg::DailyActive {
            event,
            dir,
            generation,
            day,
        } => {
            save_activity_coordinated(&dir, generation, day, cancelled, storage_lock);
            push_bounded_event(
                &mut state.fresh_events,
                PendingEvent {
                    event,
                    crash_path: None,
                },
            );
        }
        WorkerMsg::Crash { path, event } => push_bounded_event(
            &mut state.fresh_events,
            PendingEvent {
                event,
                crash_path: Some(path),
            },
        ),
        WorkerMsg::Log(record) => {
            if state.fresh_logs.len() >= MAX_QUEUED_LOGS {
                state.fresh_logs.pop_front();
            }
            state.fresh_logs.push_back(record);
        }
        #[cfg(test)]
        WorkerMsg::Flush { done } => {
            let _ = done.send(());
        }
    }
}

fn handle_msg(
    msg: WorkerMsg,
    state: &mut WorkerState,
    transport: &Arc<dyn TelemetryTransport>,
    resource: &LogResource,
    cancelled: &Arc<AtomicBool>,
    storage_lock: &Arc<Mutex<()>>,
) {
    if cancelled.load(Ordering::Acquire) {
        return;
    }
    match msg {
        WorkerMsg::Event(event) => {
            if state.is_idle() {
                state.next_flush = Instant::now() + FLUSH_INTERVAL;
            }
            push_bounded_event(
                &mut state.fresh_events,
                PendingEvent {
                    event,
                    crash_path: None,
                },
            );
            if state.fresh_events.len() >= MAX_BATCH_SIZE {
                flush_events(state, transport, cancelled, None);
            }
        }
        WorkerMsg::DailyActive {
            event,
            dir,
            generation,
            day,
        } => {
            if state.is_idle() {
                state.next_flush = Instant::now() + FLUSH_INTERVAL;
            }
            save_activity_coordinated(&dir, generation, day, cancelled, storage_lock);
            push_bounded_event(
                &mut state.fresh_events,
                PendingEvent {
                    event,
                    crash_path: None,
                },
            );
            if state.fresh_events.len() >= MAX_BATCH_SIZE {
                flush_events(state, transport, cancelled, None);
            }
        }
        WorkerMsg::Crash { path, event } => {
            push_bounded_event(
                &mut state.fresh_events,
                PendingEvent {
                    event,
                    crash_path: Some(path),
                },
            );
            // Send fresh crash replays promptly without disturbing retry backoff.
            flush_fresh_events(state, transport, cancelled, None);
        }
        WorkerMsg::Log(record) => {
            if state.is_idle() {
                state.next_flush = Instant::now() + FLUSH_INTERVAL;
            }
            if state.fresh_logs.len() >= MAX_QUEUED_LOGS {
                state.fresh_logs.pop_front();
            }
            state.fresh_logs.push_back(record);
            if state.fresh_logs.len() >= MAX_BATCH_SIZE {
                flush_logs(state, transport, resource, cancelled, None);
            }
        }
        #[cfg(test)]
        WorkerMsg::Flush { done } => {
            flush_all(state, transport, resource, cancelled, None);
            let _ = done.send(());
        }
    }
}

fn save_activity_coordinated(
    dir: &std::path::Path,
    generation: Uuid,
    day: u64,
    cancelled: &Arc<AtomicBool>,
    storage_lock: &Arc<Mutex<()>>,
) {
    let _guard = storage_lock
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if !cancelled.load(Ordering::Acquire) {
        activity::save_day(dir, generation, day);
    }
}

fn push_bounded_event(events: &mut VecDeque<PendingEvent>, item: PendingEvent) {
    if events.len() >= MAX_QUEUED_EVENTS {
        if let Some(pos) = events.iter().position(|entry| entry.crash_path.is_none()) {
            events.remove(pos);
        } else {
            events.pop_front();
        }
    }
    events.push_back(item);
}

fn flush_all(
    state: &mut WorkerState,
    transport: &Arc<dyn TelemetryTransport>,
    resource: &LogResource,
    cancelled: &Arc<AtomicBool>,
    deadline: Option<Instant>,
) {
    flush_events(state, transport, cancelled, deadline);
    flush_logs(state, transport, resource, cancelled, deadline);
}

fn flush_events(
    state: &mut WorkerState,
    transport: &Arc<dyn TelemetryTransport>,
    cancelled: &Arc<AtomicBool>,
    deadline: Option<Instant>,
) {
    flush_retry_events(state, transport, cancelled, deadline);
    flush_fresh_events(state, transport, cancelled, deadline);
}

fn flush_retry_events(
    state: &mut WorkerState,
    transport: &Arc<dyn TelemetryTransport>,
    cancelled: &Arc<AtomicBool>,
    deadline: Option<Instant>,
) {
    let now = Instant::now();
    let count = state.retry_events.len();
    for _ in 0..count {
        if cancelled.load(Ordering::Acquire) || deadline_expired(deadline) {
            return;
        }
        let Some(front) = state.retry_events.front() else {
            return;
        };
        if front.next_eligible > now {
            return;
        }
        let batch = state.retry_events.pop_front().unwrap();
        let next_attempt = batch.attempt.saturating_add(1);
        if let Some(retry) = send_event_batch(
            batch.request_id,
            batch.events,
            next_attempt,
            transport,
            deadline,
        ) {
            state.retry_events.push_back(retry);
        }
    }
}

fn flush_fresh_events(
    state: &mut WorkerState,
    transport: &Arc<dyn TelemetryTransport>,
    cancelled: &Arc<AtomicBool>,
    deadline: Option<Instant>,
) {
    while !state.fresh_events.is_empty() {
        if cancelled.load(Ordering::Acquire) || deadline_expired(deadline) {
            return;
        }
        let count = state.fresh_events.len().min(MAX_BATCH_SIZE);
        let batch: Vec<PendingEvent> = state.fresh_events.drain(..count).collect();
        let request_id = Uuid::new_v4();
        if let Some(retry) = send_event_batch(request_id, batch, 1, transport, deadline) {
            if state.retry_events.len() < 8 {
                state.retry_events.push_back(retry);
            }
            // Stop flushing fresh batches during a transient outage.
            return;
        }
    }
}

fn send_event_batch(
    request_id: Uuid,
    batch: Vec<PendingEvent>,
    attempt: u32,
    transport: &Arc<dyn TelemetryTransport>,
    deadline: Option<Instant>,
) -> Option<RetryEventBatch> {
    let wire: Vec<CaptureEvent> = batch.iter().map(|item| item.event.clone()).collect();
    let outcome = transport.send_events(&wire, request_id, attempt, remaining_timeout(deadline));
    let mut to_retry = Vec::new();
    for item in batch {
        let verdict = outcome
            .verdicts
            .get(&item.event.uuid)
            .copied()
            .unwrap_or(EventVerdict::Unacknowledged);
        match verdict {
            EventVerdict::Accepted => {
                if let Some(path) = item.crash_path {
                    crash::remove_crash_file(&path);
                }
            }
            EventVerdict::Rejected => {
                if let Some(path) = item.crash_path {
                    crate::logs::local_error("Crash report permanently rejected by server");
                    crash::remove_crash_file(&path);
                }
            }
            EventVerdict::Unacknowledged | EventVerdict::Retryable => {
                if attempt < MAX_EVENT_ATTEMPTS {
                    to_retry.push(item);
                }
                // Unacknowledged or retryable crash files remain on disk for
                // the next launch with the same UUID + timestamp.
            }
        }
    }
    if to_retry.is_empty() {
        return None;
    }
    let backoff = outcome
        .retry_after
        .unwrap_or_else(|| exponential_backoff(attempt));
    Some(RetryEventBatch {
        request_id,
        events: to_retry,
        attempt,
        next_eligible: Instant::now() + backoff,
    })
}

fn flush_logs(
    state: &mut WorkerState,
    transport: &Arc<dyn TelemetryTransport>,
    resource: &LogResource,
    cancelled: &Arc<AtomicBool>,
    deadline: Option<Instant>,
) {
    let now = Instant::now();
    let retry_count = state.retry_logs.len();
    for _ in 0..retry_count {
        if cancelled.load(Ordering::Acquire) || deadline_expired(deadline) {
            return;
        }
        let Some(front) = state.retry_logs.front() else {
            return;
        };
        if front.next_eligible > now {
            return;
        }
        let batch = state.retry_logs.pop_front().unwrap();
        let next_attempt = batch.attempt.saturating_add(1);
        let outcome = transport.send_logs(&batch.logs, resource, remaining_timeout(deadline));
        if outcome.verdict == LogVerdict::Retryable && next_attempt < MAX_LOG_ATTEMPTS {
            let backoff = outcome
                .retry_after
                .unwrap_or_else(|| exponential_backoff(next_attempt));
            state.retry_logs.push_back(RetryLogBatch {
                logs: batch.logs,
                attempt: next_attempt,
                next_eligible: Instant::now() + backoff,
            });
        }
    }

    while !state.fresh_logs.is_empty() {
        if cancelled.load(Ordering::Acquire) || deadline_expired(deadline) {
            return;
        }
        let count = state.fresh_logs.len().min(MAX_BATCH_SIZE);
        let batch: Vec<OtlpLogRecord> = state.fresh_logs.drain(..count).collect();
        let outcome = transport.send_logs(&batch, resource, remaining_timeout(deadline));
        if outcome.verdict == LogVerdict::Retryable {
            if state.retry_logs.len() < 4 {
                let backoff = outcome
                    .retry_after
                    .unwrap_or_else(|| exponential_backoff(1));
                state.retry_logs.push_back(RetryLogBatch {
                    logs: batch,
                    attempt: 1,
                    next_eligible: Instant::now() + backoff,
                });
            }
            return;
        }
    }
}

fn exponential_backoff(attempt: u32) -> Duration {
    let factor = 1u32
        .checked_shl(attempt.saturating_sub(1).min(5))
        .unwrap_or(32);
    BASE_RETRY_BACKOFF.saturating_mul(factor)
}

fn deadline_expired(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|limit| Instant::now() >= limit)
}

fn remaining_timeout(deadline: Option<Instant>) -> Option<Duration> {
    deadline.map(|limit| {
        limit
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(50))
    })
}
