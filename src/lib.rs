//! Nextcloud Memories album sync — library core.
//!
//! The core modules (`local`, `memories`, `sanitize`, `session`, `storage`,
//! `sync`) are UI-free and unit/integration-testable without a display. The
//! front-ends are target-gated: `ui` (egui) serves Windows and macOS,
//! `ui_gtk` (GTK4) is the Linux edition. The Android app is a separate
//! pure-Kotlin project under `android/` (see docs/Developer.md).

pub mod local;
pub mod memories;
pub mod sanitize;
pub mod session;
pub mod storage;
pub mod sync;

#[cfg(not(target_os = "linux"))]
pub mod ui;
#[cfg(target_os = "linux")]
pub mod ui_gtk;