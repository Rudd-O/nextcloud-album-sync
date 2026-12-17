//! The single sync screen of the application — egui front-end, used on
//! Windows and macOS (the Linux edition is the GTK4 front-end in
//! `ui_gtk.rs`). Both front-ends drive the shared [`Session`] orchestration;
//! this module is only the view plus the window plumbing.
//!
//! The desktop binary (`src/main.rs`) is a thin wrapper around [`run_app`].
//! The Android app is a separate pure-Kotlin project under `android/`.

use std::sync::Arc;

use crate::session::{self, RunningSync, Session};
use crate::storage::NativeFs;
use crate::sync::progress::Phase;

/// Runs the window to completion, then interrupts any running sync and waits
/// (bounded) for the worker to clean up.
pub fn run_app(options: eframe::NativeOptions) -> eframe::Result<()> {
    // Shared with the app so the entry point can interrupt a running sync
    // when the window is closed.
    let shutdown: Arc<std::sync::Mutex<Option<RunningSync>>> =
        Arc::new(std::sync::Mutex::new(None));
    let shutdown_for_app = Arc::clone(&shutdown);

    let result = eframe::run_native(
        "Nextcloud Album Sync",
        options,
        Box::new(move |_cc| Ok(Box::new(SyncApp::new(shutdown_for_app.clone())))),
    );

    // The window was closed: interrupt all tasks and exit cleanly.
    let running = shutdown
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some(running) = running {
        session::wait_for_shutdown(running);
    }

    result
}

/// Which screen is shown. The app has exactly one screen (the sync screen);
/// it swaps between its input state and its progress state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Input,
    Sync,
}

pub struct SyncApp {
    session: Session,
    screen: Screen,
}

impl SyncApp {
    pub fn new(shutdown: Arc<std::sync::Mutex<Option<RunningSync>>>) -> Self {
        Self {
            session: Session::new(shutdown),
            screen: Screen::Input,
        }
    }

    /// Opens the native folder-selection dialog.
    fn pick_target_folder(&mut self) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("Select target folder for synchronization")
            .pick_folder()
        {
            match NativeFs::new(dir) {
                Ok(fs) => self.session.set_target(fs),
                Err(e) => self.session.set_input_error(e),
            }
        }
    }

    /// Validates the inputs and starts the sync; swaps to the progress state
    /// once it did start.
    fn start_sync(&mut self) {
        self.session.start();
        if self.session.started() {
            self.screen = Screen::Sync;
        }
    }
}

/// Width of the centered form column (px).
const FORM_WIDTH: f32 = 460.0;

impl eframe::App for SyncApp {
    /// Runs before every UI pass (also while the window is hidden): poll the
    /// worker and keep repainting while a sync is in flight.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.session.poll();
        if self.screen == Screen::Sync && self.session.busy() {
            // Keeps the bar moving at least a few times per second while a
            // sync is in flight (the 150 ms repaint cadence is what turns
            // live progress counters into visible motion).
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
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
            egui::TextEdit::singleline(self.session.share_url_mut())
                .hint_text("https://cloud.example.com/apps/memories/a/…"),
        );
        ui.add_space(10.0);

        // Field 2: the target folder, picked with the native dialog.
        ui.label("Target folder for synchronization:");
        ui.horizontal(|ui| {
            let label = if self.session.target_desc().is_some() {
                "Change folder…"
            } else {
                "Choose folder…"
            };
            if ui.button(label).clicked() {
                self.pick_target_folder();
            }
            match self.session.target_desc() {
                Some(desc) => {
                    ui.label(egui::RichText::new(desc.to_string()).monospace());
                }
                None => {
                    ui.weak("no folder selected");
                }
            }
        });
        ui.add_space(18.0);

        if let Some(err) = self.session.input_error() {
            ui.colored_label(egui::Color32::from_rgb(220, 60, 50), err);
            ui.add_space(8.0);
        }

        // The button; hidden as soon as the sync starts. It stays disabled
        // until both required inputs are present, so a sync can neither be
        // started nor even attempted without them. (start() re-validates on
        // click as a backstop, e.g. a folder deleted after selection.)
        let ready = self.session.inputs_ready();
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

    /// The progress state: progress bar (where the button was), labels and
    /// the error text box.
    fn ui_sync(&mut self, ui: &mut egui::Ui) {
        let snap = self.session.snapshot();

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
                let fraction = session::progress_fraction(&snap);
                // Percentage, transfer rate and ETA inside the bar.
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .animate(fraction < 1.0)
                        .text(session::progress_bar_text(
                            fraction,
                            self.session.rate(),
                            &snap,
                        )),
                );
                ui.label(session::downloading_label(&snap));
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
                    session::fmt_bytes(snap.total_bytes)
                );
                if let Some(o) = self.session.outcome() {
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
                let fraction = session::progress_fraction(&snap);
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .animate(false)
                        .fill(egui::Color32::from_rgb(220, 60, 50)),
                );
                ui.label("Sync failed — see the error log below.");
            }
            Phase::Cancelled => {
                ui.add(egui::ProgressBar::new(session::progress_fraction(&snap)).animate(false));
                ui.label("Cancelling…");
            }
        }

        // Error text box: only appears when an error took place.
        if !snap.errors.is_empty() {
            ui.add_space(10.0);
            egui::Frame::group(ui.style()).show(ui, |ui| {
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