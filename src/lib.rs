//! Nextcloud Memories album sync — library core.
//!
//! The binary (`src/main.rs` + `src/ui.rs`) is a thin egui front-end on top
//! of this library; everything here is unit/integration-testable without a
//! display.

pub mod local;
pub mod memories;
pub mod sanitize;
pub mod sync;
