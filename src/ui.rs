//! The single sync screen of the application (egui front-end) and the app
//! entry points.
//!
//! This module lives in the library crate because the Android build needs
//! the app (and its `android_main` entry) inside the lib's cdylib: the
//! NativeActivity loads `libnextcloud_album_sync.so` and calls `android_main`
//! (see android/AndroidManifest.xml and scripts/build-android.sh). The
//! desktop binary (`src/main.rs`) is a thin wrapper around [`run_app`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::memories::{MemoriesClient, parse_share_link};
use crate::storage::SharedFileSystem;
// Desktop-only: the native picker target, and the trait import the
// concrete-type calls (`fs.describe()`) need. On Android the target is a
// trait object, which resolves its methods without an import.
#[cfg(not(target_os = "android"))]
use crate::storage::{FileSystem, NativeFs};
use crate::sync::cancel::{CancelSender, cancel_channel};
use crate::sync::engine::{Outcome, SyncEngine};
use crate::sync::progress::{Phase, ProgressSnapshot, SyncProgress};

/// How long the entry point waits for the sync worker to shut down after the
/// window was closed. In-flight downloads are interrupted immediately by the
/// cancel signal; this is only a safety net (e.g. a local disk write in
/// progress).
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// Runs the window to completion, then interrupts any running sync and waits
/// (bounded) for the worker to clean up. Shared by the desktop `main` and
/// the Android `android_main` entry points.
pub fn run_app(options: eframe::NativeOptions) -> eframe::Result<()> {
    // Shared with the app so the entry point can interrupt a running sync
    // when the window is closed.
    let shutdown: Arc<std::sync::Mutex<Option<RunningSync>>> =
        Arc::new(std::sync::Mutex::new(None));
    let shutdown_for_app = Arc::clone(&shutdown);

    // Android: JNI handle to the activity — back-button exit, the SAF
    // folder picker and the persisted-tree state (see `AndroidBridge`).
    #[cfg(target_os = "android")]
    let bridge = options.android_app.as_ref().map(|app| AndroidBridge {
        vm: app.vm_as_ptr(),
        activity: app.activity_as_ptr(),
    });

    let result = eframe::run_native(
        "Nextcloud Album Sync",
        options,
        Box::new(move |_cc| {
            #[cfg(target_os = "android")]
            {
                // Material Design 3 dark theme — the egui default reads as
                // gray-on-gray (desktop keeps the default for now).
                _cc.egui_ctx.set_visuals(crate::theme::m3_dark());
            }
            #[allow(unused_mut)]
            let mut app = SyncApp::new(shutdown_for_app.clone());
            #[cfg(target_os = "android")]
            {
                app.bridge = bridge;
                app.android_startup();
            }
            Ok(Box::new(app))
        }),
    );

    // The window was closed: interrupt all tasks and exit cleanly.
    let running = shutdown
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some(running) = running {
        running.cancel.cancel();
        // Wait (bounded) for the worker to abort in-flight downloads and
        // remove partial temp files.
        let deadline = Instant::now() + SHUTDOWN_GRACE;
        while !running.finished.load(SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    result
}

/// Android entry point: the NativeActivity loads the cdylib and calls
/// `android_main` when the activity is created. Returns when the activity is
/// destroyed; the shutdown handling then mirrors the desktop path. If Android
/// kills the process outright, the sync worker dies with it (in-flight
/// `.part` files may be left behind — documented limitation).
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Nextcloud Album Sync"),
        android_app: Some(app),
        ..Default::default()
    };
    let _ = run_app(options);
}

/// JNI handle for the Android activity: back-button exit, the SAF folder
/// picker and the persisted-tree state. Holds the raw `JavaVM` and
/// `Activity` pointers taken from the `AndroidApp`; touched only from the
/// event-loop thread that created it (hence the manual `Send`).
#[cfg(target_os = "android")]
pub struct AndroidBridge {
    vm: *mut std::ffi::c_void,
    activity: *mut std::ffi::c_void,
}

#[cfg(target_os = "android")]
unsafe impl Send for AndroidBridge {}

#[cfg(target_os = "android")]
impl AndroidBridge {
    /// Finishes the activity: the event loop then ends and `run_app` runs
    /// its shutdown path (cancel any sync, wait for the worker) — the same
    /// clean exit as closing the window on desktop.
    fn finish(&self) {
        use jni::objects::JObject;
        use jni::signature::RuntimeMethodSignature;
        use jni::strings::JNIString;
        // Same pattern as the android-activity crate itself (it shows and
        // hides the soft keyboard this way): attach the current thread and
        // call Activity methods through JNI.
        let vm = unsafe { jni::JavaVM::from_raw(self.vm.cast()) };
        let res = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
            // SAFETY: the pointer is this process's live Activity object —
            // an *unowned* JNI global reference (AndroidApp::activity_as_ptr).
            // JObject is a transparent wrapper with no Drop side effects,
            // so viewing it this way never deletes the reference.
            let act = unsafe { JObject::from_raw(env, self.activity as jni::sys::jobject) };
            let rms = RuntimeMethodSignature::from_str("()V")?;
            let sig = rms.method_signature();
            let _ = env.call_method(act, JNIString::new("finish"), &sig, &[])?;
            Ok(())
        });
        if let Err(e) = res {
            eprintln!("failed to finish the Android activity: {e:?}");
        }
    }

    /// Opens the system SAF folder picker (the transparent `PickerActivity`).
    fn launch_picker(&self) -> jni::errors::Result<()> {
        crate::storage::saf::launch_picker(self.vm, self.activity)
    }

    /// The persisted tree URI, if a folder was picked before.
    fn saved_tree(&self) -> jni::errors::Result<Option<String>> {
        crate::storage::saf::saved_tree(self.vm)
    }
}

/// Set by the JNI callback below when the system folder picker returned a
/// tree; polled by the UI thread in `logic`.
#[cfg(target_os = "android")]
static PICK_RESULT: AtomicBool = AtomicBool::new(false);

/// JNI callback for `NativePicker.onTreePicked` (declared in
/// android/java/…, called by `PickerActivity` on the Android main thread
/// after the tree URI and its persistable permission were stored). The raw
/// pointer arguments are never touched: the URI already lives on the Java
/// side (`Safer.setTree`), the callback only wakes the UI.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ruddo_nextcloudalbumsync_NativePicker_onTreePicked(
    _env: *mut std::ffi::c_void,
    _class: *mut std::ffi::c_void,
    _uri: *mut std::ffi::c_void,
) {
    PICK_RESULT.store(true, SeqCst);
}

/// Handle to a running sync, published to the entry point (`run_app`) so
/// that closing the window can interrupt all tasks and exit cleanly.
pub struct RunningSync {
    /// Signals the sync worker to abort.
    pub cancel: CancelSender,
    /// Set by the worker thread once it has fully shut down.
    pub finished: Arc<AtomicBool>,
}

/// Which screen is shown. The app has exactly one screen (the sync screen);
/// it swaps between its input state and its progress state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Input,
    Sync,
}

pub struct SyncApp {
    share_url: String,
    /// The sync target: a native folder (desktop) or a SAF tree (Android).
    target: Option<SharedFileSystem>,
    /// Cached human-readable description of the target (the SAF one is a
    /// content-provider query — never re-fetched per frame).
    target_desc: Option<String>,
    input_error: Option<String>,
    screen: Screen,

    /// Live progress state, shared with the sync worker thread.
    progress: Arc<SyncProgress>,
    /// Receiver for the worker's final outcome.
    outcome_rx: Option<mpsc::Receiver<Result<Outcome, String>>>,
    /// Filled once the outcome arrived.
    outcome: Option<Outcome>,
    /// Smoothed transfer-rate estimate, sampled from the progress counters.
    rate: TransferRate,

    /// Shared with `main` for shutdown-on-close.
    shutdown: Arc<std::sync::Mutex<Option<RunningSync>>>,

    /// Android: JNI handle to the activity (back button, folder picker,
    /// persisted SAF tree).
    #[cfg(target_os = "android")]
    bridge: Option<AndroidBridge>,
}

impl SyncApp {
    pub fn new(shutdown: Arc<std::sync::Mutex<Option<RunningSync>>>) -> Self {
        Self {
            share_url: String::new(),
            target: None,
            target_desc: None,
            input_error: None,
            screen: Screen::Input,
            progress: Arc::new(SyncProgress::new()),
            outcome_rx: None,
            outcome: None,
            rate: TransferRate::default(),
            shutdown,
            #[cfg(target_os = "android")]
            bridge: None,
        }
    }

    /// Opens the folder selection: the native dialog on desktop, the
    /// system SAF picker on Android (the picker's persistable grant is
    /// what authorizes the access — no storage permission is involved).
    fn pick_target_folder(&mut self) {
        #[cfg(target_os = "android")]
        {
            let launched = self.bridge.as_ref().map(|b| b.launch_picker());
            match launched {
                Some(Ok(())) => self.input_error = None,
                Some(Err(e)) => {
                    self.input_error = Some(format!("cannot open the folder picker: {e}"))
                }
                None => self.input_error = Some("the folder picker is unavailable".into()),
            }
        }
        #[cfg(not(target_os = "android"))]
        {
            if let Some(dir) = rfd::FileDialog::new()
                .set_title("Select target folder for synchronization")
                .pick_folder()
            {
                match NativeFs::new(dir) {
                    Ok(fs) => {
                        self.target_desc = Some(fs.describe());
                        self.target = Some(Arc::new(fs));
                        self.input_error = None;
                    }
                    Err(e) => self.input_error = Some(e),
                }
            }
        }
    }

    /// Android: initialise the Java side (class-loader cache, `Safer.init`)
    /// and restore the previously picked folder, if the grant is still held.
    #[cfg(target_os = "android")]
    fn android_startup(&mut self) {
        let Some(bridge) = self.bridge.as_ref() else {
            return;
        };
        if let Err(e) = crate::storage::saf::java_init(bridge.vm, bridge.activity) {
            eprintln!("SAF init failed: {e:?}");
            return;
        }
        match bridge.saved_tree() {
            Ok(Some(_uri)) => {
                let fs: SharedFileSystem =
                    Arc::new(crate::storage::saf::SafFileSystem::new(bridge.vm));
                match fs.validate() {
                    Ok(()) => {
                        self.target_desc = Some(fs.describe());
                        self.target = Some(fs);
                    }
                    Err(e) => self.input_error = Some(e),
                }
            }
            // Nothing picked yet — the "Choose folder…" button says so.
            Ok(None) => {}
            Err(e) => eprintln!("cannot read the saved folder: {e:?}"),
        }
    }

    /// Android: adopt the folder the system picker returned — the Java side
    /// already stored it together with its persistable permission
    /// (`PickerActivity` → `Safer.setTree`); the JNI callback only woke us.
    #[cfg(target_os = "android")]
    fn on_tree_picked(&mut self) {
        let picked = self.bridge.as_ref().and_then(|b| b.saved_tree().ok());
        match picked.flatten() {
            Some(_uri) => {
                let Some(bridge) = self.bridge.as_ref() else {
                    return;
                };
                let fs: SharedFileSystem =
                    Arc::new(crate::storage::saf::SafFileSystem::new(bridge.vm));
                match fs.validate() {
                    Ok(()) => {
                        self.target_desc = Some(fs.describe());
                        self.target = Some(fs);
                        self.input_error = None;
                    }
                    Err(e) => self.input_error = Some(e),
                }
            }
            None => {
                self.input_error =
                    Some("Cannot read the selected folder — pick it again.".to_string())
            }
        }
    }

    /// Validates the inputs and starts the sync on a worker thread.
    fn start_sync(&mut self) {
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

        // Publish to `main` so closing the window interrupts the sync.
        *self.shutdown.lock().unwrap_or_else(|e| e.into_inner()) = Some(RunningSync {
            cancel: cancel_tx,
            finished,
        });

        self.outcome_rx = Some(rx);
        self.outcome = None;
        self.rate.clear();
        self.screen = Screen::Sync;
    }

    /// Picks up the worker's final outcome, if it arrived.
    fn poll_outcome(&mut self) {
        let Some(rx) = self.outcome_rx.as_ref() else {
            return;
        };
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
}

/// Width of the centered form column (px).
const FORM_WIDTH: f32 = 460.0;

impl eframe::App for SyncApp {
    /// Runs before every UI pass (also while the window is hidden): poll the
    /// worker and keep repainting while a sync is in flight.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "android")]
        {
            // The back button exits the app through the same clean path as
            // closing the window on desktop — finish the activity, which
            // ends the event loop; `run_app` then cancels any running sync
            // and waits for the worker.
            if let Some(handle) = &self.bridge {
                if ctx.input(|i| i.key_pressed(egui::Key::BrowserBack)) {
                    handle.finish();
                }
            }
            // The system folder picker returned a tree (the JNI callback
            // flipped the flag): adopt it.
            if PICK_RESULT.swap(false, SeqCst) {
                self.on_tree_picked();
            }
        }

        self.poll_outcome();
        if self.screen == Screen::Sync {
            let phase = self.progress.phase();
            if phase == Phase::Listing || phase == Phase::Downloading {
                // Keeps the bar moving at least a few times per second while
                // a sync is in flight (the 150 ms repaint cadence is what
                // turns live progress counters into visible motion).
                ctx.request_repaint_after(Duration::from_millis(150));
            }
            if phase == Phase::Downloading {
                // Sample the transfer rate every logic pass, even while the
                // window is hidden.
                let snap = self.progress.snapshot();
                let live = snap.done_bytes.saturating_add(snap.inflight_bytes);
                self.rate.sample(std::time::Instant::now(), live);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Background panel.
        egui::CentralPanel::default().show(ui, |_ui| {});

        // The form as a single column, centered in the viewport —
        // horizontally *and* vertically — instead of hugging the top-left.
        egui::Area::new(egui::Id::unique("sync-form"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ui.ctx(), |ui| {
                ui.set_max_width(FORM_WIDTH);
                ui.vertical_centered(|ui| {
                    match self.screen {
                        Screen::Input => self.ui_input(ui),
                        Screen::Sync => self.ui_sync(ui),
                    }
                });
            });
    }
}

impl SyncApp {
    /// The startup state: share-link field, folder picker, Synchronize button.
    fn ui_input(&mut self, ui: &mut egui::Ui) {
        ui.heading("Nextcloud Album Sync");
        ui.add_space(4.0);
        ui.label("Download a Memories album (shared via public link) to a local folder.");
        ui.add_space(14.0);

        // Field 1: the share link.
        ui.label("Nextcloud share link:");
        ui.add(
            egui::TextEdit::singleline(&mut self.share_url)
                .hint_text("https://cloud.example.com/apps/memories/a/…"),
        );
        ui.add_space(10.0);

        // Field 2: the target folder. Desktop picks it with the native
        // dialog; Android with the system Storage Access Framework picker
        // (no permissions — the picker's grant authorizes the access).
        ui.label("Target folder for synchronization:");
        ui.horizontal(|ui| {
            let label = if self.target.is_some() {
                "Change folder…"
            } else {
                "Choose folder…"
            };
            if ui.button(label).clicked() {
                self.pick_target_folder();
            }
            match &self.target_desc {
                Some(desc) => {
                    ui.label(egui::RichText::new(desc.clone()).monospace());
                }
                None => {
                    ui.weak("no folder selected");
                }
            }
        });
        ui.add_space(18.0);

        if let Some(err) = &self.input_error {
            #[cfg(target_os = "android")]
            let err_color = crate::theme::ERROR;
            #[cfg(not(target_os = "android"))]
            let err_color = egui::Color32::from_rgb(220, 60, 50);
            ui.colored_label(err_color, err);
            ui.add_space(8.0);
        }

        // The button; hidden as soon as the sync starts. It stays disabled
        // until both required inputs are present, so a sync can neither be
        // started nor even attempted without them. (start_sync() re-validates
        // on click as a backstop, e.g. a folder deleted after selection.)
        let ready = self.sync_inputs_ready();
        if !ready {
            ui.weak(
                "Paste the share link and select a target folder to enable Synchronize.",
            );
        }
        if ui
            .add_enabled(
                ready,
                egui::Button::new("Synchronize").min_size(egui::vec2(160.0, 28.0)),
            )
            .clicked()
        {
            self.start_sync();
        }
    }

    /// Whether both required inputs are present — the enable gate for the
    /// Synchronize button.
    fn sync_inputs_ready(&self) -> bool {
        self.target.is_some() && !self.share_url.trim().is_empty()
    }

    /// The progress state: progress bar (where the button was), labels and
    /// the error text box.
    fn ui_sync(&mut self, ui: &mut egui::Ui) {
        let snap = self.progress.snapshot();

        match snap.phase {
            Phase::Listing => {
                ui.label("Listing album files…");
                ui.add(
                    egui::ProgressBar::new(0.0)
                        .animate(true)
                        .show_percentage(),
                );
            }
            Phase::Downloading => {
                let fraction = progress_fraction(&snap);
                // Percentage, transfer rate and ETA inside the bar.
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .animate(fraction < 1.0)
                        .text(progress_bar_text(fraction, self.rate.current(), &snap)),
                );
                ui.label(downloading_label(&snap));
            }
            Phase::Finished => {
                // 100% and clearly finished: no animation.
                ui.add(
                    egui::ProgressBar::new(1.0)
                        .animate(false)
                        .fill(egui::Color32::from_rgb(76, 165, 80))
                        .show_percentage(),
                );
                let mut msg = format!(
                    "Download finished — {} file(s), {} total.",
                    snap.total_files,
                    fmt_bytes(snap.total_bytes)
                );
                if let Some(o) = &self.outcome {
                    msg += &format!(
                        " {} file(s) downloaded this run.",
                        o.downloaded_files
                    );
                }
                if !snap.errors.is_empty() {
                    msg += &format!(
                        " {} error(s) occurred — see the log below.",
                        snap.errors.len()
                    );
                }
                ui.label(msg);
            }
            Phase::Failed => {
                let fraction = progress_fraction(&snap);
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .animate(false)
                        .fill(egui::Color32::from_rgb(220, 60, 50))
                        .show_percentage(),
                );
                ui.label("Sync failed — see the error log below.");
            }
            Phase::Cancelled => {
                ui.add(egui::ProgressBar::new(progress_fraction(&snap)).animate(false));
                ui.label("Cancelling…");
            }
        }

        // Error text box: only appears when an error took place.
        if !snap.errors.is_empty() {
            ui.add_space(10.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                // `.color()` wins over `.strong()` in egui's text-color
                // resolution, so on Android the heading stays readable:
                // `.strong()` alone would pick up the pressed-button
                // foreground (dark on a dark container).
                #[cfg(target_os = "android")]
                ui.label(
                    egui::RichText::new("Errors")
                        .color(crate::theme::PRIMARY)
                        .strong(),
                );
                #[cfg(not(target_os = "android"))]
                ui.label(egui::RichText::new("Errors").strong());
                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .show(ui, |ui| {
                        for err in &snap.errors {
                            ui.label(egui::RichText::new(err).monospace().small());
                        }
                    });
            });
        }
    }
}

/// Progress fraction: album bytes already present *or in flight* over total
/// album bytes (falling back to file counts when the server reported no
/// sizes at all). Including in-flight bytes is what keeps the bar moving
/// during large downloads instead of freezing until a file completes.
fn progress_fraction(snap: &ProgressSnapshot) -> f32 {
    let live = snap.done_bytes.saturating_add(snap.inflight_bytes);
    if snap.total_bytes > 0 {
        (live as f64 / snap.total_bytes as f64) as f32
    } else if snap.total_files > 0 {
        (snap.done_files as f64 / snap.total_files as f64) as f32
    } else {
        1.0
    }
}

fn downloading_label(snap: &ProgressSnapshot) -> String {
    let remaining = snap.total_files.saturating_sub(snap.done_files);
    let live = snap.done_bytes.saturating_add(snap.inflight_bytes);
    format!(
        "{} / {} file(s) synced — {} / {} received ({} file(s) to go)",
        snap.done_files,
        snap.total_files,
        fmt_bytes(live),
        fmt_bytes(snap.total_bytes),
        remaining
    )
}

/// Sliding-window transfer-rate estimator: an exponential moving average
/// over samples of the *live* byte counter (done + in-flight), sampled by
/// the UI thread. The time-constant filter smooths out per-chunk jitter
/// while still reacting within a second or two.
#[derive(Debug, Default)]
struct TransferRate {
    last_sample: Option<(std::time::Instant, u64)>,
    ema: f64,
}

impl TransferRate {
    /// Time constant of the moving average, in seconds.
    const TAU_SECS: f64 = 2.0;

    /// Feeds one sample of the live byte total and returns the current
    /// smoothed rate in bytes/second.
    fn sample(&mut self, now: std::time::Instant, total_bytes: u64) -> f64 {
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

/// Human-readable transfer rate.
fn fmt_rate(bytes_per_sec: f64) -> String {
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

/// Text drawn inside the progress bar: percentage, transfer rate, and —
/// once a positive rate has been measured and bytes remain — the ETA.
fn progress_bar_text(fraction: f32, rate: f64, snap: &ProgressSnapshot) -> String {
    let mut text = format!("{:.0}% · {}", fraction * 100.0, fmt_rate(rate));
    // A zero ETA (everything already received) is not worth showing.
    if let Some(eta) = eta_secs(snap, rate).filter(|eta| *eta > 0.0) {
        text += &format!(" · ETA {}", fmt_eta(eta));
    }
    text
}

/// Estimated seconds until the remaining bytes arrive at the current rate,
/// when that can be estimated at all: the server must have reported sizes,
/// and the rate must be finite and positive (an EMA that has not yet seen
/// traffic is 0 and cannot project anything).
fn eta_secs(snap: &ProgressSnapshot, rate: f64) -> Option<f64> {
    if snap.total_bytes == 0 || !rate.is_finite() || rate <= 0.0 {
        return None;
    }
    let live = snap.done_bytes.saturating_add(snap.inflight_bytes);
    let remaining = snap.total_bytes.saturating_sub(live);
    Some(remaining as f64 / rate)
}

/// Human-readable ETA: `45s`, `12m30s`, `1h05m`.
fn fmt_eta(total_secs: f64) -> String {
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
fn fmt_bytes(bytes: u64) -> String {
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
    use crate::storage::NativeFs;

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
        assert!(label.contains("6 file(s) to go"));
    }

    #[test]
    fn synchronize_button_gate() {
        let app = SyncApp::new(Arc::new(std::sync::Mutex::new(None)));
        assert!(!app.sync_inputs_ready(), "nothing entered yet");

        let mut app = app;
        app.share_url = "   ".to_string();
        assert!(!app.sync_inputs_ready(), "whitespace is not a link");
        app.share_url = "https://cloud.example.com/apps/memories/a/tok".to_string();
        assert!(!app.sync_inputs_ready(), "still no target folder");
        app.target = Some(Arc::new(NativeFs::new(std::env::temp_dir()).unwrap()));
        assert!(app.sync_inputs_ready(), "both inputs present");
    }

    #[test]
    fn transfer_rate_converges_and_decays() {
        let mut rate = TransferRate::default();
        let t0 = std::time::Instant::now();
        // First sample only primes the estimator.
        assert_eq!(rate.sample(t0, 0), 0.0);

        // A steady 1000 B/s.
        let mut now = t0;
        let mut bytes = 0u64;
        for i in 1..=40 {
            now = t0 + std::time::Duration::from_millis(i * 100);
            bytes += 100;
            rate.sample(now, bytes);
        }
        let steady = rate.sample(
            now + std::time::Duration::from_millis(100),
            bytes + 10,
        );
        assert!(
            (500.0..1500.0).contains(&steady),
            "expected ~1000 B/s, got {steady}"
        );

        // A stall (no new bytes) must decay the estimate towards zero.
        let mut stalled = steady;
        let mut t = now;
        for _ in 0..50 {
            t += std::time::Duration::from_millis(200);
            stalled = rate.sample(t, bytes + 10);
        }
        assert!(
            stalled < steady / 2.0,
            "rate should decay when nothing arrives: {stalled}"
        );

        rate.clear();
        assert_eq!(rate.sample(t, bytes), 0.0);
    }

    #[test]
    fn rate_formatting() {
        assert_eq!(fmt_rate(0.0), "0 B/s");
        assert_eq!(fmt_rate(512.0), "512.0 B/s");
        assert_eq!(fmt_rate(1024.0), "1.0 KiB/s");
        assert_eq!(fmt_rate(12.5 * 1024.0 * 1024.0), "12.5 MiB/s");
        assert_eq!(fmt_rate(f64::NAN), "0 B/s");
    }

    #[test]
    fn eta_formatting() {
        assert_eq!(fmt_eta(0.0), "0s");
        assert_eq!(fmt_eta(0.4), "0s"); // rounds down
        assert_eq!(fmt_eta(45.0), "45s");
        assert_eq!(fmt_eta(59.6), "1m00s"); // rounds up to a minute
        assert_eq!(fmt_eta(12.0 * 60.0 + 30.0), "12m30s");
        assert_eq!(fmt_eta(3600.0), "1h00m");
        assert_eq!(fmt_eta(3600.0 + 5.0 * 60.0), "1h05m");
        assert_eq!(fmt_eta(25.0 * 3600.0 + 61.0), "25h01m");
        assert_eq!(fmt_eta(f64::NAN), "0s");
        assert_eq!(fmt_eta(f64::INFINITY), "0s");
    }

    #[test]
    fn eta_secs_guards_and_math() {
        let snap = ProgressSnapshot {
            phase: Phase::Downloading,
            total_files: 10,
            total_bytes: 1000,
            done_files: 4,
            done_bytes: 400,
            inflight_bytes: 100,
            errors: vec![],
        };
        // 500 bytes remaining at 100 B/s -> 5 s.
        assert_eq!(eta_secs(&snap, 100.0), Some(5.0));
        // In-flight bytes count as received when computing the remainder.
        let mut snap = snap;
        snap.inflight_bytes = 500;
        assert_eq!(eta_secs(&snap, 100.0), Some(1.0));
        snap.inflight_bytes = 0;
        // No sizes reported -> nothing to project.
        snap.total_bytes = 0;
        assert_eq!(eta_secs(&snap, 100.0), None);
        snap.total_bytes = 1000;
        // No measurable rate yet -> nothing to project.
        assert_eq!(eta_secs(&snap, 0.0), None);
        assert_eq!(eta_secs(&snap, f64::NAN), None);
        assert_eq!(eta_secs(&snap, f64::INFINITY), None);
    }

    #[test]
    fn progress_bar_text_composition() {
        let snap = ProgressSnapshot {
            phase: Phase::Downloading,
            total_files: 10,
            total_bytes: 1000,
            done_files: 4,
            done_bytes: 400,
            inflight_bytes: 100,
            errors: vec![],
        };
        // 50% at 100 B/s with 500 B to go -> ETA 5 s.
        assert_eq!(
            progress_bar_text(0.5, 100.0, &snap),
            "50% · 100.0 B/s · ETA 5s"
        );
        // Before any rate is measured there is no ETA yet.
        assert_eq!(progress_bar_text(0.5, 0.0, &snap), "50% · 0 B/s");
        // Nothing left to wait for: no ETA.
        let mut done = snap;
        done.done_bytes = 900;
        done.inflight_bytes = 100;
        assert_eq!(progress_bar_text(1.0, 100.0, &done), "100% · 100.0 B/s");
    }
}
