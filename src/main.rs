//! Nextcloud Album Sync — desktop entry point.
//!
//! The app itself (the egui front-end and the shutdown handling) lives in
//! the library's `ui` module; the Android app is a separate pure-Kotlin
//! Gradle project under `android/` (see Developer.md).

// Hide the console window on Windows (GUI app, no console needed).
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Nextcloud Album Sync")
            .with_inner_size([640.0, 480.0])
            .with_min_inner_size([480.0, 340.0]),
        ..Default::default()
    };
    nextcloud_album_sync::ui::run_app(options)
}