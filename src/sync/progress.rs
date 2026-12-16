//! Shared, lock-free-ish progress state between the sync worker thread and
//! the UI thread.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

/// High-level state of a sync run, as seen by the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    /// Fetching the album listing from the server (totals unknown yet).
    Listing = 0,
    /// Downloading mismatched files.
    Downloading = 1,
    /// Everything that could be synced is synced.
    Finished = 2,
    /// A fatal error (listing / local scan) stopped the sync.
    Failed = 3,
    /// The user closed the app; the worker is shutting down.
    Cancelled = 4,
}

impl Phase {
    pub fn from_u8(v: u8) -> Phase {
        match v {
            0 => Phase::Listing,
            1 => Phase::Downloading,
            2 => Phase::Finished,
            3 => Phase::Failed,
            _ => Phase::Cancelled,
        }
    }
}

/// Immutable snapshot of the progress state for rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressSnapshot {
    pub phase: Phase,
    pub total_files: u64,
    pub total_bytes: u64,
    /// Files whose (name, size) already matched locally, plus files
    /// successfully downloaded during this run.
    pub done_files: u64,
    /// Bytes of album content present locally (matched + downloaded).
    pub done_bytes: u64,
    pub errors: Vec<String>,
}

/// State shared between the sync worker and the UI.
pub struct SyncProgress {
    phase: AtomicU8,
    total_files: AtomicU64,
    total_bytes: AtomicU64,
    done_files: AtomicU64,
    done_bytes: AtomicU64,
    errors: Mutex<Vec<String>>,
}

impl SyncProgress {
    pub fn new() -> Self {
        Self {
            phase: AtomicU8::new(Phase::Listing as u8),
            total_files: AtomicU64::new(0),
            total_bytes: AtomicU64::new(0),
            done_files: AtomicU64::new(0),
            done_bytes: AtomicU64::new(0),
            errors: Mutex::new(Vec::new()),
        }
    }

    pub fn set_phase(&self, phase: Phase) {
        self.phase.store(phase as u8, Ordering::SeqCst);
    }

    pub fn phase(&self) -> Phase {
        Phase::from_u8(self.phase.load(Ordering::SeqCst))
    }

    /// Records the album totals once the listing completed.
    pub fn set_totals(&self, total_files: u64, total_bytes: u64) {
        self.total_files.store(total_files, Ordering::SeqCst);
        self.total_bytes.store(total_bytes, Ordering::SeqCst);
    }

    /// Adds newly matched/downloaded files and bytes to the done counters.
    pub fn add_done(&self, files: u64, bytes: u64) {
        self.done_files.fetch_add(files, Ordering::SeqCst);
        self.done_bytes.fetch_add(bytes, Ordering::SeqCst);
    }

    /// Appends an error message to the log shown in the UI.
    pub fn log_error(&self, msg: impl Into<String>) {
        let mut errors = self.errors.lock().unwrap_or_else(|e| e.into_inner());
        errors.push(msg.into());
    }

    pub fn error_count(&self) -> usize {
        self.errors.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Snapshot for rendering.
    pub fn snapshot(&self) -> ProgressSnapshot {
        ProgressSnapshot {
            phase: self.phase(),
            total_files: self.total_files.load(Ordering::SeqCst),
            total_bytes: self.total_bytes.load(Ordering::SeqCst),
            done_files: self.done_files.load(Ordering::SeqCst),
            done_bytes: self.done_bytes.load(Ordering::SeqCst),
            errors: self
                .errors
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        }
    }
}

impl Default for SyncProgress {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_and_errors() {
        let p = SyncProgress::new();
        assert_eq!(p.phase(), Phase::Listing);
        p.set_totals(10, 1000);
        p.add_done(3, 300);
        p.log_error("boom");
        p.set_phase(Phase::Finished);

        let s = p.snapshot();
        assert_eq!(s.phase, Phase::Finished);
        assert_eq!(s.total_files, 10);
        assert_eq!(s.total_bytes, 1000);
        assert_eq!(s.done_files, 3);
        assert_eq!(s.done_bytes, 300);
        assert_eq!(s.errors, vec!["boom".to_string()]);
        assert_eq!(p.error_count(), 1);
    }
}
