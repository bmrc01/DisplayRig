//! Independent daily-activity tracking persisted outside `analytics.json`.
//!
//! Because activity is written to its own file (`activity.json`), tagged with
//! the grant generation, and serialized with opt-out cleanup under a shared
//! storage lock, a delayed background write can never restore `Granted` or
//! survive revocation.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::consent::{clear_readonly_if_regular, write_json_atomic};

const ACTIVITY_FILE: &str = "activity.json";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
struct ActivityRecord {
    generation: Uuid,
    last_active_day: u64,
}

pub(crate) struct ActivityTracker {
    last_active_day: AtomicU64,
}

impl ActivityTracker {
    pub(crate) const fn new() -> Self {
        Self {
            last_active_day: AtomicU64::new(0),
        }
    }

    pub(crate) fn seed(&self, day: Option<u64>) {
        self.last_active_day
            .store(day.unwrap_or(0), Ordering::Release);
    }

    pub(crate) fn clear(&self) {
        self.last_active_day.store(0, Ordering::Release);
    }

    /// Atomically claims `day` if it has not yet been recorded, returning the
    /// previous day so callers can roll back if enqueueing fails.
    pub(crate) fn try_claim_day(&self, day: u64) -> Option<u64> {
        if day == 0 {
            return None;
        }
        let mut current = self.last_active_day.load(Ordering::Acquire);
        loop {
            if current >= day {
                return None;
            }
            match self.last_active_day.compare_exchange_weak(
                current,
                day,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(previous) => return Some(previous),
                Err(observed) => current = observed,
            }
        }
    }

    /// Rolls back a claimed day when enqueueing the `app_active` event failed
    /// (for example due to a saturated worker channel).
    pub(crate) fn revert_day(&self, claimed_day: u64, previous_day: u64) {
        let _ = self.last_active_day.compare_exchange(
            claimed_day,
            previous_day,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
}

pub(crate) fn activity_path(dir: &Path) -> PathBuf {
    dir.join(ACTIVITY_FILE)
}

pub(crate) fn load_day(dir: &Path, expected_generation: Uuid) -> Option<u64> {
    let bytes = std::fs::read(activity_path(dir)).ok()?;
    let record: ActivityRecord = serde_json::from_slice(&bytes).ok()?;
    (record.generation == expected_generation && record.last_active_day > 0)
        .then_some(record.last_active_day)
}

pub(crate) fn save_day(dir: &Path, generation: Uuid, day: u64) {
    let record = ActivityRecord {
        generation,
        last_active_day: day,
    };
    let _ = write_json_atomic(&activity_path(dir), &record, false);
}

pub(crate) fn remove_file(dir: &Path) {
    let path = activity_path(dir);
    if path.try_exists().unwrap_or(false) {
        clear_readonly_if_regular(&path);
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_is_scoped_to_grant_generation_and_rolls_back_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let gen1 = Uuid::new_v4();
        let gen2 = Uuid::new_v4();

        save_day(dir.path(), gen1, 20810);
        assert_eq!(load_day(dir.path(), gen1), Some(20810));
        assert_eq!(load_day(dir.path(), gen2), None);

        let tracker = ActivityTracker::new();
        tracker.seed(load_day(dir.path(), gen1));
        assert_eq!(tracker.try_claim_day(20810), None);
        let prev = tracker.try_claim_day(20811).unwrap();
        assert_eq!(prev, 20810);
        // Simulate failed enqueue -> revert so a later call can retry.
        tracker.revert_day(20811, prev);
        assert_eq!(tracker.try_claim_day(20811), Some(20810));
        assert_eq!(tracker.try_claim_day(20811), None);

        remove_file(dir.path());
        assert_eq!(load_day(dir.path(), gen1), None);
    }
}
