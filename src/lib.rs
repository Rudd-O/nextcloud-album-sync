//! Nextcloud Memories album sync — library core.
//!
//! The `ui` module is the egui front-end (the single sync screen) plus the
//! desktop app entry point. Everything in the core modules (local,
//! memories, sanitize, storage, sync) is unit/integration-testable without
//! a display. The Android app is a separate pure-Kotlin project under
//! `android/` (see Developer.md).

pub mod local;
pub mod memories;
pub mod sanitize;
pub mod storage;
pub mod sync;
pub mod ui;