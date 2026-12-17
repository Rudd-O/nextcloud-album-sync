//! Nextcloud Album Sync — desktop entry point.
//!
//! Linux runs the GTK4 front-end (native look, see docs/SPEC.md → Linux
//! expectations); Windows and macOS run the egui front-end. The app itself
//! lives in the library (`ui_gtk` / `ui`); the Android app is a separate
//! pure-Kotlin Gradle project under `android/` (see docs/Developer.md).

// Hide the console window on Windows (GUI app, no console needed).
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "linux")]
    {
        nextcloud_album_sync::ui_gtk::run();
    }
    #[cfg(not(target_os = "linux"))]
    {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("Nextcloud Album Sync")
                .with_inner_size([640.0, 480.0])
                .with_min_inner_size([480.0, 340.0]),
            ..Default::default()
        };
        if let Err(e) = nextcloud_album_sync::ui::run_app(options) {
            eprintln!("eframe failed: {e:?}");
            std::process::exit(1);
        }
    }
}