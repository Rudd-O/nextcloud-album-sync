//! Nextcloud Memories album sync — library core.
//!
//! The `ui` module is the egui front-end (the single sync screen) and hosts
//! the app entry points; it lives here because the Android build needs the
//! app (and its `android_main` entry) inside the lib's cdylib. Everything in
//! the core modules (local, memories, sanitize, storage, sync) is
//! unit/integration-testable without a display.

pub mod local;
pub mod memories;
pub mod sanitize;
pub mod storage;
pub mod sync;
#[cfg(target_os = "android")]
mod theme;
pub mod ui;