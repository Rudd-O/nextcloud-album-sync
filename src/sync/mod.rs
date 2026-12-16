//! The incremental sync engine: compare a remote album listing with the
//! local target folder and download only the files that do not match.

pub mod engine;
pub mod cancel;
pub mod plan;
pub mod progress;

pub use cancel::{CancelReceiver, CancelSender, cancel_channel};
pub use engine::{Outcome, SyncEngine, SyncError};
pub use plan::{PlannedFile, SyncPlan, plan_sync};
pub use progress::{Phase, SyncProgress};

use crate::memories::RemoteFile;

/// What the local folder currently contains: file name -> size in bytes.
pub type LocalListing = std::collections::HashMap<String, u64>;

/// Convenience alias used across the engine.
pub type RemoteListing = Vec<RemoteFile>;
