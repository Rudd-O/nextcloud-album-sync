//! UI-free sync-session orchestration, shared by both desktop front-ends.
//!
//! Holds everything the sync screen needs besides its widgets: the inputs,
//! the running worker handle, the progress/outcome plumbing, cancellation
//! and the transfer-rate estimator, plus the shared formatting helpers. The
//! egui front-end (Windows/macOS, `ui.rs`) and the GTK4 front-end (Linux,
//! `ui_gtk.rs`) both drive a [`Session`]; everything below it stays
//! display-free and tested.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::memories::{MemoriesClient, parse_share_link};
use crate::storage::{FileSystem, NativeFs, SharedFileSystem};
use crate::sync::cancel::{CancelSender, cancel_channel};
use crate::sync::engine::{Outcome, SyncEngine};
pub use crate::sync::progress::Phase;
use crate::sync::progress::{ProgressSnapshot, SyncProgress};

/// How long an entry point waits for the sync worker to shut down after the
/// window was closed. In-flight downloads are interrupted immediately by the
/// cancel signal; this is only a safety net (e.g. a local disk write in
/// progress).
pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// Handle to a running sync, published to the entry point so that closing
/// the window can interrupt all tasks and exit cleanly.
pub struct RunningSync {
    /// Signals the sync worker to abort.
    pub cancel: CancelSender,
    /// Set by the worker thread once it has fully shut down.
    pub finished: Arc<AtomicBool>,
}

/// The non-visual state of the sync screen: inputs, the running worker
/// handle, progress and outcome plumbing, cancellation and the rate
/// estimate. One instance per app run; both front-ends drive it the same
/// way (start once the inputs are ready, poll from the UI clock).
pub struct Session {
    share_url: String,
    /// The sync target: a native folder picked with the native dialog.
    target: Option<SharedFileSystem>,
    /// Cached human-readable description of the target (never re-fetched
    /// per frame).
    target_desc: Option<String>,
    input_error: Option<String>,
    started: bool,

    /// Live progress state, shared with the sync worker thread.
    progress: Arc<SyncProgress>,
    /// Receiver for the worker's final outcome.
    outcome_rx: Option<mpsc::Receiver<Result<Outcome, String>>>,
    /// Filled once the outcome arrived.
    outcome: Option<Outcome>,
    /// Smoothed transfer-rate estimate, sampled from the progress counters.
    rate: TransferRate,

    /// Shared with the entry point for shutdown-on-close.
    shutdown: Arc<std::sync::Mutex<Option<RunningSync>>>,
}

impl Session {
    pub fn new(shutdown: Arc<std::sync::Mutex<Option<RunningSync>>>) -> Self {
        Self {
            share_url: String::new(),
            target: None,
            target_desc: None,
            input_error: None,
            started: false,
            progress: Arc::new(SyncProgress::new()),
            outcome_rx: None,
            outcome: None,
            rate: TransferRate::default(),
            shutdown,
        }
    }

    /// The share-link field's buffer.
    pub fn share_url_mut(&mut self) -> &mut String {
        &mut self.share_url
    }

    /// The share-link field's content, for change detection.
    pub fn share_url(&self) -> &str {
        &self.share_url
    }

    /// Whether both required inputs are present — the enable gate for the
    /// Synchronize button.
    pub fn inputs_ready(&self) -> bool {
        self.target.is_some() && !self.share_url.trim().is_empty()
    }

    /// The input validation error, shown next to the inputs.
    pub fn input_error(&self) -> Option<&str> {
        self.input_error.as_deref()
    }

    /// Sets an input error (e.g. a folder the native dialog refused).
    pub fn set_input_error(&mut self, msg: String) {
        self.input_error = Some(msg);
    }

    /// Human-readable description of the picked target folder.
    pub fn target_desc(&self) -> Option<&str> {
        self.target_desc.as_deref()
    }

    /// Adopts a folder picked with the front-end's native dialog.
    pub fn set_target(&mut self, fs: NativeFs) {
        self.target_desc = Some(fs.describe());
        self.target = Some(Arc::new(fs));
        self.input_error = None;
    }

    /// Whether a sync has been started (the front-ends swap from the input
    /// state to the progress state once this is true).
    pub fn started(&self) -> bool {
        self.started
    }

    /// Validates the inputs and starts the sync on a worker thread. On a
    /// validation failure [`Session::input_error`] carries the message and
    /// nothing is started; [`Session::started`] turns true on success.
    pub fn start(&mut self) {
        self.input_error = None;

        // 1. The pasted share link.
        let link = match parse_share_link(&self.share_url) {
            Ok(link) => link,
            Err(e) => {
                self.input_error = Some(e.to_string());
                return;
            }
        };

        // 2. The sync target — selected, and still usable?
        let Some(target) = self.target.clone() else {
            self.input_error = Some("Please select a target folder for synchronization.".into());
            return;
        };
        if let Err(e) = target.validate() {
            self.input_error = Some(format!("Target folder is not usable: {e}"));
            return;
        }

        let client = match MemoriesClient::new(&link.base_url, &link.token) {
            Ok(client) => client,
            Err(e) => {
                self.input_error = Some(format!("Cannot reach the server: {e}"));
                return;
            }
        };

        let engine = SyncEngine::new(client, target);
        let progress = Arc::new(SyncProgress::new());
        self.progress = Arc::clone(&progress);

        let (cancel_tx, cancel_rx) = cancel_channel();
        let finished = Arc::new(AtomicBool::new(false));
        let finished_for_worker = Arc::clone(&finished);
        let (tx, rx) = mpsc::channel();

        // The worker owns its own tokio runtime; the UI thread never blocks.
        let spawned = std::thread::Builder::new()
            .name("sync-worker".into())
            .spawn(move || {
                let outcome = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt
                        .block_on(engine.run(progress, cancel_rx))
                        .map_err(|e| e.to_string()),
                    Err(e) => Err(format!("cannot start the async runtime: {e}")),
                };
                let _ = tx.send(outcome);
                finished_for_worker.store(true, SeqCst);
            });

        match spawned {
            Ok(_) => {}
            Err(e) => {
                self.input_error = Some(format!("Cannot start the sync worker: {e}"));
                return;
            }
        }

        // Publish to the entry point so closing the window interrupts the
        // sync.
        *self.shutdown.lock().unwrap_or_else(|e| e.into_inner()) = Some(RunningSync {
            cancel: cancel_tx,
            finished,
        });

        self.outcome_rx = Some(rx);
        self.outcome = None;
        self.rate.clear();
        self.started = true;
    }

    /// Picks up the worker's final outcome, if it arrived, and keeps the
    /// transfer-rate estimate sampling while bytes are in flight. Call from
    /// the UI clock (a few times per second while a sync runs).
    pub fn poll(&mut self) {
        // The worker's final outcome.
        if let Some(rx) = self.outcome_rx.as_ref() {
            match rx.try_recv() {
                Ok(Ok(outcome)) => {
                    self.outcome = Some(outcome);
                    self.outcome_rx = None;
                }
                Ok(Err(msg)) => {
                    // Fatal failure already logged + phase set by the engine;
                    // this is only a belt-and-braces message.
                    self.progress.log_error(format!("sync aborted: {msg}"));
                    self.progress.set_phase(Phase::Failed);
                    self.outcome_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    // The worker thread died without reporting (e.g. panic).
                    self.progress
                        .log_error("the sync worker stopped unexpectedly".to_string());
                    self.progress.set_phase(Phase::Failed);
                    self.outcome_rx = None;
                }
            }
        }

        // Sample the transfer rate while bytes are in flight.
        if self.phase() == Phase::Downloading {
            let snap = self.progress.snapshot();
            let live = snap.done_bytes.saturating_add(snap.inflight_bytes);
            self.rate.sample(Instant::now(), live);
        }
    }

    /// The current sync phase.
    pub fn phase(&self) -> Phase {
        self.progress.phase()
    }

    /// Whether a sync is in flight (listing or downloading). A fresh session
    /// is never busy even though the progress state starts in the Listing
    /// phase: the phase only means "in flight" once a run has been started.
    pub fn busy(&self) -> bool {
        self.started && matches!(self.phase(), Phase::Listing | Phase::Downloading)
    }

    /// Drops the previous run's result and progress line: they describe the
    /// last run for the old inputs, so changing an input must clear them.
    /// `started` goes with them — the progress area renders only once a run
    /// has started, and a fresh progress state starts in the Listing phase
    /// that `busy()` would read as in-flight.  A no-op mid-run.
    pub fn clear_results(&mut self) {
        if self.busy() {
            return;
        }
        self.progress = Arc::new(SyncProgress::new());
        self.outcome = None;
        self.started = false;
    }

    /// A consistent snapshot of the progress counters.
    pub fn snapshot(&self) -> ProgressSnapshot {
        self.progress.snapshot()
    }

    /// The worker's final outcome, once it arrived.
    pub fn outcome(&self) -> Option<&Outcome> {
        self.outcome.as_ref()
    }

    /// The current smoothed transfer rate in bytes/second.
    pub fn rate(&self) -> f64 {
        self.rate.current()
    }

    /// Interrupts the running sync, if any.
    pub fn cancel(&mut self) {
        if let Some(running) = self.shutdown.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            running.cancel.cancel();
        }
    }

    /// Whether a sync worker is published for shutdown-on-close.
    pub fn has_running(&self) -> bool {
        self.shutdown
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Takes the running worker handle (entry points on window close).
    pub fn take_running(&mut self) -> Option<RunningSync> {
        self.shutdown.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

/// Waits (bounded) for a running sync's worker to abort in-flight downloads
/// and remove partial temp files; entry points call this on window close.
pub fn wait_for_shutdown(running: RunningSync) {
    let deadline = Instant::now() + SHUTDOWN_GRACE;
    while !running.finished.load(SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Sliding-window transfer-rate estimator: an exponential moving average
/// over samples of the *live* byte counter (done + in-flight), sampled by
/// the UI thread. The time-constant filter smooths out per-chunk jitter
/// while still reacting within a second or two.
#[derive(Debug, Default)]
pub struct TransferRate {
    last_sample: Option<(Instant, u64)>,
    ema: f64,
}

impl TransferRate {
    /// Time constant of the moving average, in seconds.
    const TAU_SECS: f64 = 2.0;

    /// Feeds one sample of the live byte total and returns the current
    /// smoothed rate in bytes/second.
    fn sample(&mut self, now: Instant, total_bytes: u64) -> f64 {
        let Some((prev_time, prev_total)) = self.last_sample.replace((now, total_bytes)) else {
            // First sample only primes the window.
            return self.ema;
        };
        let dt = now.duration_since(prev_time).as_secs_f64();
        if dt <= f64::EPSILON {
            return self.ema;
        }
        let instant = total_bytes.saturating_sub(prev_total) as f64 / dt;
        let alpha = dt / (dt + Self::TAU_SECS);
        self.ema += alpha * (instant - self.ema);
        self.ema
    }

    /// Current smoothed rate in bytes/second.
    fn current(&self) -> f64 {
        self.ema
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Progress fraction: album bytes already present *or in flight* over total
/// album bytes (falling back to file counts when the server reported no
/// sizes at all). Including in-flight bytes is what keeps the bar moving
/// during large downloads instead of freezing until a file completes.
pub fn progress_fraction(snap: &ProgressSnapshot) -> f32 {
    let live = snap.done_bytes.saturating_add(snap.inflight_bytes);
    if snap.total_bytes > 0 {
        (live as f64 / snap.total_bytes as f64) as f32
    } else if snap.total_files > 0 {
        snap.done_files as f32 / snap.total_files as f32
    } else {
        1.0
    }
}

/// The counts label under the bar while downloading; the front-ends append
/// the transfer rate and ETA to the same line while downloading.
pub fn downloading_label(snap: &ProgressSnapshot) -> String {
    let live = snap.done_bytes.saturating_add(snap.inflight_bytes);
    format!(
        "{} / {} file(s) · {} / {}",
        snap.done_files,
        snap.total_files,
        fmt_bytes(live),
        fmt_bytes(snap.total_bytes)
    )
}

/// Human-readable transfer rate.
pub fn fmt_rate(bytes_per_sec: f64) -> String {
    const UNITS: [&str; 5] = ["B/s", "KiB/s", "MiB/s", "GiB/s", "TiB/s"];
    if bytes_per_sec.is_nan() || bytes_per_sec <= 0.0 {
        return "0 B/s".to_string();
    }
    let mut value = bytes_per_sec;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// The status line under the progress bar: the counts, then — while
/// downloading — the transfer rate and, once measurable, the ETA on the
/// same line. Front-ends wrap it when it is too wide for their column.
pub fn status_line(snap: &ProgressSnapshot, rate: f64) -> String {
    let mut text = downloading_label(snap);
    if snap.phase == Phase::Downloading {
        text += &format!(" · {}", fmt_rate(rate));
        // A zero ETA (everything already received) is not worth showing.
        if let Some(eta) = eta_secs(snap, rate).filter(|eta| *eta > 0.0) {
            text += &format!(" · ETA {}", fmt_eta(eta));
        }
    }
    text
}

/// Estimated seconds until the remaining bytes arrive at the current rate,
/// when that can be estimated at all: the server must have reported sizes,
/// and the rate must be finite and positive (an EMA that has not yet seen
/// traffic is 0 and cannot project anything).
pub fn eta_secs(snap: &ProgressSnapshot, rate: f64) -> Option<f64> {
    if snap.total_bytes == 0 || !rate.is_finite() || rate <= 0.0 {
        return None;
    }
    let live = snap.done_bytes.saturating_add(snap.inflight_bytes);
    let remaining = snap.total_bytes.saturating_sub(live);
    Some(remaining as f64 / rate)
}

/// Human-readable ETA: `45s`, `12m30s`, `1h05m`.
pub fn fmt_eta(total_secs: f64) -> String {
    if !total_secs.is_finite() || total_secs <= 0.0 {
        return "0s".to_string();
    }
    let secs = total_secs.round() as u64;
    let (hours, minutes, secs) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if hours > 0 {
        format!("{hours}h{minutes:02}m")
    } else if minutes > 0 {
        format!("{minutes}m{secs:02}s")
    } else {
        format!("{secs}s")
    }
}

/// Human-readable byte count.
pub fn fmt_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_formatting() {
        assert_eq!(fmt_bytes(0), "0 B");
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(1024), "1.0 KiB");
        assert_eq!(fmt_bytes(1536), "1.5 KiB");
        assert_eq!(fmt_bytes(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(fmt_bytes(3 * 1024 * 1024 * 1024 + 512 * 1024 * 1024), "3.5 GiB");
    }

    #[test]
    fn progress_fraction_edge_cases() {
        let mut snap = ProgressSnapshot {
            phase: Phase::Downloading,
            total_files: 0,
            total_bytes: 0,
            done_files: 0,
            done_bytes: 0,
            inflight_bytes: 0,
            errors: vec![],
        };
        // Empty album: nothing to do, show full.
        assert_eq!(progress_fraction(&snap), 1.0);
        snap.total_files = 3;
        snap.total_bytes = 300;
        snap.done_files = 1;
        snap.done_bytes = 100;
        assert!((progress_fraction(&snap) - 1.0 / 3.0).abs() < 1e-6);
        // In-flight bytes count towards the bar while downloading.
        snap.inflight_bytes = 50;
        assert!((progress_fraction(&snap) - 0.5).abs() < 1e-6);
        snap.inflight_bytes = 0;
        // No sizes reported: fall back to file counts.
        snap.total_bytes = 0;
        assert!((progress_fraction(&snap) - 1.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn downloading_label_mentions_all_counts() {
        let snap = ProgressSnapshot {
            phase: Phase::Downloading,
            total_files: 10,
            total_bytes: 1000,
            done_files: 4,
            done_bytes: 400,
            inflight_bytes: 100,
            errors: vec![],
        };
        let label = downloading_label(&snap);
        assert!(label.contains("4 / 10"));
        // Live bytes = done + in-flight.
        assert!(label.contains("500 B / 1000 B"));
        assert!(!label.contains("to go"), "the to-go count was dropped");
    }

    #[test]
    fn fresh_session_is_not_busy() {
        let session = Session::new(Arc::new(std::sync::Mutex::new(None)));
        // The progress state starts in the Listing phase, but nothing has
        // been started: the UI must treat a fresh session as idle.
        assert_eq!(session.phase(), Phase::Listing);
        assert!(!session.busy(), "a fresh session must not report busy");
    }

    #[test]
    fn synchronize_button_gate() {
        let mut session = Session::new(Arc::new(std::sync::Mutex::new(None)));
        assert!(!session.inputs_ready(), "nothing entered yet");

        *session.share_url_mut() = "   ".to_string();
        assert!(!session.inputs_ready(), "whitespace is not a link");
        *session.share_url_mut() = "https://cloud.example.com/apps/memories/a/tok".to_string();
        assert!(!session.inputs_ready(), "still no target folder");

        session.set_target(NativeFs::new(std::env::temp_dir()).unwrap());
        assert!(session.inputs_ready(), "both inputs present");
    }

    #[test]
    fn transfer_rate_converges_and_decays() {
        let mut rate = TransferRate::default();
        let t0 = Instant::now();
        // First sample only primes the estimator.
        assert_eq!(rate.sample(t0, 0), 0.0);

        // A steady 1000 B/s.
        let mut now = t0;
        let mut bytes = 0u64;
        for i in 1..=40 {
            now = t0 + Duration::from_millis(i * 100);
            bytes += 100;
            rate.sample(now, bytes);
        }
        let steady = rate.sample(now + Duration::from_millis(100), bytes + 10);
        assert!(
            (500.0..1500.0).contains(&steady),
            "expected ~1000 B/s, got {steady}"
        );

        // A stall (no new bytes) must decay the estimate towards zero.
        let mut stalled = steady;
        let mut t = now + Duration::from_millis(100);
        for _ in 0..200 {
            t += Duration::from_millis(100);
            stalled = rate.sample(t, bytes);
        }
        assert!(stalled < steady / 4.0, "stalled rate {stalled} should decay");
    }
}