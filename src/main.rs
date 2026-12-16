//! Nextcloud Album Sync — desktop app entry point.
//!
//! A single-window app: paste a Memories album share link, pick a target
//! folder, press *Synchronize*. Closing the window interrupts the sync and
//! exits cleanly.

// Hide the console window on Windows (GUI app, no console needed).
#![cfg_attr(windows, windows_subsystem = "windows")]

mod ui;

use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

/// How long `main` waits for the sync worker to shut down after the window
/// was closed. In-flight downloads are interrupted immediately by the cancel
/// signal; this is only a safety net (e.g. a local disk write in progress).
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

fn main() -> eframe::Result<()> {
    // Shared with the app so `main` can interrupt a running sync when the
    // window is closed.
    let shutdown: Arc<std::sync::Mutex<Option<ui::RunningSync>>> =
        Arc::new(std::sync::Mutex::new(None));
    let shutdown_for_app = Arc::clone(&shutdown);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Nextcloud Album Sync")
            .with_inner_size([640.0, 480.0])
            .with_min_inner_size([480.0, 340.0]),
        ..Default::default()
    };

    let result = eframe::run_native(
        "Nextcloud Album Sync",
        options,
        Box::new(move |_cc| Ok(Box::new(ui::SyncApp::new(shutdown_for_app.clone())))),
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
