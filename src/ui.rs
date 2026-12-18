//! The single sync screen of the application — egui front-end, used on
//! Windows and macOS (the Linux edition is the GTK4 front-end in
//! `ui_gtk.rs`). Both front-ends drive the shared [`Session`] orchestration;
//! this module is only the view plus the window plumbing.
//!
//! The screen is one column: the inputs stay on screen while a sync runs
//! (disabled), the progress area appears below them and the controls are
//! re-enabled when the sync finishes or is cancelled (the Cancel button, or
//! closing the window).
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

pub struct SyncApp {
    session: Session,
    /// The share link as of the previous frame: a change — typed or
    /// injected through AT-SPI, where the text edit's own changed() stays
    /// false — clears the previous run's result.
    last_share: String,
}

impl SyncApp {
    pub fn new(shutdown: Arc<std::sync::Mutex<Option<RunningSync>>>) -> Self {
        let session = Session::new(shutdown);
        Self { last_share: session.share_url().to_string(), session }
    }

    /// Opens the native folder-selection dialog; true when a folder came
    /// back from it (picked or rejected), false when the user cancelled.
    fn pick_target_folder(&mut self) -> bool {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("Select target folder for synchronization")
            .pick_folder()
        {
            match NativeFs::new(dir) {
                Ok(fs) => self.session.set_target(fs),
                Err(e) => self.session.set_input_error(e),
            }
            true
        } else {
            false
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
        if self.session.busy() {
            // Keeps the bar moving at least a few times per second while a
            // sync is in flight (the 150 ms repaint cadence is what turns
            // live progress counters into visible motion).
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Background panel.
        egui::CentralPanel::default().show(ui, |_ui| {});

        // The single column, centered in the viewport — horizontally *and*
        // vertically — instead of hugging the top-left.
        egui::Area::new(egui::Id::unique("sync-form"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ui.ctx(), |ui| {
                ui.set_max_width(FORM_WIDTH);
                ui.vertical_centered(|ui| self.ui_screen(ui));
            });
    }
}

impl SyncApp {
    /// The one screen: inputs (disabled while a sync runs), the run controls
    /// and — once a sync started — the progress area and the error log.
    fn ui_screen(&mut self, ui: &mut egui::Ui) {
        // The previous run's result described the link as it was: any
        // change clears it, however the text got there.
        let link = self.session.share_url().to_string();
        if link != self.last_share {
            self.last_share = link;
            self.session.clear_results();
        }
        let busy = self.session.busy();
        let started = self.session.started();

        ui.label("Download a Memories album (shared via public link) to a local folder.");
        ui.add_space(14.0);

        // Field 1: the share link.
        ui.label("Nextcloud share link:");
        ui.add_enabled(
            !busy,
            egui::TextEdit::singleline(self.session.share_url_mut())
                .hint_text("https://cloud.example.com/apps/memories/a/…"),
        );
        ui.add_space(10.0);

        // Field 2: the target folder, picked with the native dialog.
        ui.label("Target folder for synchronization:");
        let folder_label = if self.session.target_desc().is_some() {
            "Change folder…"
        } else {
            "Choose folder…"
        };
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy, egui::Button::new(folder_label)).clicked() {
                if self.pick_target_folder() {
                    // The previous run's result described the old folder.
                    self.session.clear_results();
                }
            }
        });
        match self.session.target_desc() {
            Some(desc) => {
                ui.label(egui::RichText::new(desc.to_string()).monospace());
            }
            None => {
                ui.weak("no folder selected");
            }
        }
        ui.add_space(18.0);

        if let Some(err) = self.session.input_error() {
            ui.colored_label(egui::Color32::from_rgb(220, 60, 50), err);
            ui.add_space(8.0);
        }

        if !started && !busy && !self.session.inputs_ready() {
            ui.weak(
                "Paste the share link and select a target folder to enable Synchronize.",
            );
            ui.add_space(6.0);
        }

        // Run controls: Synchronize (disabled while a sync runs) and the
        // Cancel button (only while a sync runs).
        ui.horizontal(|ui| {
            let ready = self.session.inputs_ready();
            let sync = egui::Button::new(if busy { "Synchronizing…" } else { "Synchronize" })
                .min_size(egui::vec2(160.0, 28.0));
            if ui.add_enabled(!busy && ready, sync).clicked() {
                self.session.start();
            }
            if busy && ui.button("Cancel").clicked() {
                self.session.cancel();
            }
        });
        if busy {
            ui.add_space(4.0);
            ui.weak(
                "Do not exit the app while synchronizing — exiting interrupts the transfer.",
            );
        }

        // Progress area (only once a sync started).
        if started {
            ui.add_space(14.0);
            self.ui_progress(ui);
        }
    }

    /// The progress state: bar, counts, rate/ETA, final status and the error
    /// log.
    fn ui_progress(&mut self, ui: &mut egui::Ui) {
        let snap = self.session.snapshot();

        match snap.phase {
            Phase::Listing => {
                ui.add(egui::Label::new("Listing album files…").wrap());
                ui.add(egui::ProgressBar::new(0.0).animate(true).show_percentage());
            }
            Phase::Downloading => {
                let fraction = session::progress_fraction(&snap);
                // Percentage inside the bar; rate and ETA sit on the
                // status line below (shared with the other editions).
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .animate(fraction < 1.0)
                        .text(format!("{:.0}%", fraction * 100.0)),
                );
                ui.add(
                    egui::Label::new(session::status_line(&snap, self.session.rate()))
                        .wrap(),
                );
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
                    msg += &format!(" {} file(s) downloaded this run.", o.downloaded_files);
                }
                if !snap.errors.is_empty() {
                    msg += &format!(
                        " {} error(s) occurred — see the log below.",
                        snap.errors.len()
                    );
                }
                ui.add(egui::Label::new(msg).wrap());
            }
            Phase::Failed => {
                let fraction = session::progress_fraction(&snap);
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .animate(false)
                        .fill(egui::Color32::from_rgb(220, 60, 50)),
                );
                ui.add(egui::Label::new("Sync failed — see the error log below.").wrap());
            }
            Phase::Cancelled => {
                ui.add(egui::ProgressBar::new(session::progress_fraction(&snap)).animate(false));
                ui.add(egui::Label::new("Cancelled").wrap());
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