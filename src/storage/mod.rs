//! Where the sync writes: the file-system abstraction shared by the sync
//! engine and the local scan.
//!
//! Desktop runs on native paths ([`NativeFs`]). (The Android app used to
//! drive a SAF tree through this trait from Rust; it is now a separate
//! pure-Kotlin app under `android/` with its own storage layer.)

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub mod native;

pub use native::NativeFs;

/// The writer the engine streams one downloaded file into.
pub type TargetWriter = Box<dyn tokio::io::AsyncWrite + Send + Unpin>;

/// The future [`FileSystem::create`] returns: it resolves to the writer
/// the download streams into.
pub type CreateFuture<'a> =
    Pin<Box<dyn Future<Output = Result<TargetWriter, String>> + Send + 'a>>;

/// A sync target: somewhere the album is synchronized into.
///
/// The engine and the local scan talk only through this trait, so the core
/// does not care whether the target is a native folder or something else.
/// Only [`FileSystem::create`] is async — it returns the writer the
/// download streams into; the other operations are short calls.
pub trait FileSystem: Send + Sync {
    /// Human-readable description of the target, for the UI.
    fn describe(&self) -> String;

    /// Re-checks that the target is still usable (the folder still exists /
    /// the tree permission is still held).
    fn validate(&self) -> Result<(), String>;

    /// Files directly inside the target (name → size in bytes).
    ///
    /// Implementations skip sub-directories and their own temp files
    /// (`.<name>.<fileid>.part`); a target that cannot be read is an error
    /// (fatal for the sync).
    fn list_files(&self) -> Result<HashMap<String, u64>, String>;

    /// Creates the file `name` (replacing an existing one) and returns an
    /// async writer for it.
    fn create<'a>(&'a self, name: &'a str) -> CreateFuture<'a>;

    /// Renames `from` to `to` (names inside the target).
    fn rename(&self, from: &str, to: &str) -> Result<(), String>;

    /// Removes the file `name` (temp-file cleanup). A missing file is not
    /// an error.
    fn remove(&self, name: &str) -> Result<(), String>;

    /// Free bytes on the volume holding the target — what this process can
    /// actually use (`statvfs` available blocks on unix, the caller's
    /// available bytes from `GetDiskFreeSpaceEx` on Windows).  `None` when
    /// the volume's free space cannot be determined; the engine then skips
    /// the low-space guard for the run.
    fn free_space(&self) -> Option<u64>;
}

/// Sync targets are shared with the worker thread.
pub type SharedFileSystem = Arc<dyn FileSystem>;