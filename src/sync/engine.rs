//! The sync engine: drives listing, planning and downloading, and reports
//! progress + errors to the UI thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::StreamExt;

use crate::local::scan_local;
use crate::memories::{MemoriesClient, MemoriesError, RemoteFile};

use super::cancel::CancelReceiver;
use super::plan::{PlannedFile, plan_sync};
use super::progress::{Phase, SyncProgress};

/// Number of files downloaded in parallel.
const DOWNLOAD_CONCURRENCY: usize = 4;

/// Fatal errors: they stop the whole sync (per spec, listing and info
/// gathering requests are fatal; download errors are not).
#[derive(Debug)]
pub enum SyncError {
    /// Listing the album failed.
    List(MemoriesError),
    /// The local target folder could not be read.
    LocalScan(String),
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SyncError::List(e) => write!(f, "failed to list the album: {e}"),
            SyncError::LocalScan(e) => write!(f, "failed to read the target folder: {e}"),
        }
    }
}

impl std::error::Error for SyncError {}

/// Result of a (non-fatally) completed sync run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Files downloaded during this run.
    pub downloaded_files: u64,
    /// Bytes downloaded during this run.
    pub downloaded_bytes: u64,
    /// Number of non-fatal errors logged during the run.
    pub error_count: usize,
    /// True if the run was cut short because the app was closed.
    pub cancelled: bool,
}

/// Runs one incremental sync of a Memories album into a local folder.
pub struct SyncEngine {
    client: MemoriesClient,
    target: PathBuf,
}

impl SyncEngine {
    pub fn new(client: MemoriesClient, target: PathBuf) -> Self {
        Self { client, target }
    }

    /// Runs the full sync.
    ///
    /// * Listing / local-scan failures are logged into `progress`, marked
    ///   the run `Failed`, and returned as `Err` (fatal, per spec).
    /// * Individual download failures are logged into `progress` and the run
    ///   continues.
    /// * Signalling `cancel` aborts in-flight downloads immediately and
    ///   returns with `Outcome::cancelled == true` (the app is closing).
    pub async fn run(
        &self,
        progress: Arc<SyncProgress>,
        cancel: CancelReceiver,
    ) -> Result<Outcome, SyncError> {
        // ---- Phase 1: list the remote album (fatal on error) ----
        progress.set_phase(Phase::Listing);
        let remote: Vec<RemoteFile> = match self.client.list_album().await {
            Ok(files) => files,
            Err(e) => {
                let msg = format!("failed to list the album: {e}");
                progress.log_error(msg);
                progress.set_phase(Phase::Failed);
                return Err(SyncError::List(e));
            }
        };

        if cancel.is_cancelled() {
            progress.set_phase(Phase::Cancelled);
            return Ok(Outcome {
                cancelled: true,
                ..Default::default()
            });
        }

        // ---- Phase 2: list the local target folder (fatal on error) ----
        let local: HashMap<String, u64> = match scan_local(&self.target) {
            Ok(files) => files,
            Err(e) => {
                let msg = format!("failed to read the target folder: {e}");
                progress.log_error(msg);
                progress.set_phase(Phase::Failed);
                return Err(SyncError::LocalScan(e));
            }
        };

        // ---- Phase 3: plan ----
        let plan = plan_sync(&remote, &local);
        progress.set_totals(plan.total_files as u64, plan.total_bytes);
        progress.add_done(plan.present_files as u64, plan.present_bytes);
        progress.set_phase(Phase::Downloading);

        // ---- Phase 4: download mismatches ----
        let mut downloaded_files: u64 = 0;
        let mut downloaded_bytes: u64 = 0;

        let mut downloads = futures::stream::iter(plan.downloads)
            .map(|planned| {
                let client = self.client.clone();
                let target = self.target.clone();
                let cancel = cancel.clone();
                let progress = Arc::clone(&progress);
                async move {
                    let remote_name = planned.remote.name.clone();
                    let result =
                        download_one(&client, &target, &planned, &cancel, &progress).await;
                    (remote_name, result)
                }
            })
            .buffer_unordered(DOWNLOAD_CONCURRENCY);

        loop {
            if cancel.is_cancelled() {
                break;
            }
            match downloads.next().await {
                Some((_name, Ok(bytes))) => {
                    downloaded_files += 1;
                    downloaded_bytes += bytes;
                    progress.add_done(1, bytes);
                }
                Some((_name, Err(MemoriesError::Cancelled))) => {
                    // A worker noticed the cancel signal; stop everything.
                    break;
                }
                Some((name, Err(e))) => {
                    // Download errors are not fatal: log and move on.
                    progress.log_error(format!("failed to download '{name}': {e}"));
                }
                None => break,
            }
        }
        // Drop the stream: any in-flight downloads are aborted here, and
        // their temp-file guards clean up the partial files.
        drop(downloads);

        let error_count = progress.error_count();
        let cancelled = cancel.is_cancelled();
        progress.set_phase(if cancelled {
            Phase::Cancelled
        } else {
            Phase::Finished
        });

        Ok(Outcome {
            downloaded_files,
            downloaded_bytes,
            error_count,
            cancelled,
        })
    }
}

/// Downloads one planned file:
///
/// 1. stream the bytes into a temporary file (hidden `.<name>.<fileid>.part`),
///    reporting every received chunk into an in-flight progress guard,
/// 2. verify the transferred size,
/// 3. atomically rename it to the final name.
///
/// On any failure (including cancellation) the temp file is removed and the
/// in-flight guard releases its byte contribution.
async fn download_one(
    client: &MemoriesClient,
    target: &Path,
    planned: &PlannedFile,
    cancel: &CancelReceiver,
    progress: &Arc<SyncProgress>,
) -> Result<u64, MemoriesError> {
    if cancel.is_cancelled() {
        return Err(MemoriesError::Cancelled);
    }

    let final_path = target.join(&planned.local_name);
    let tmp_path =
        target.join(format!(".{}.{}.part", planned.local_name, planned.remote.fileid));

    let mut guard = TempFileGuard::new(&tmp_path);
    let mut inflight = SyncProgress::guard_inflight(progress);

    let mut file = tokio::fs::File::create(&tmp_path).await.map_err(|e| {
        MemoriesError::Network(format!(
            "cannot create {}: {e}",
            tmp_path.display()
        ))
    })?;

    let written = client
        .download_to(&planned.remote, &mut file, cancel, |n| inflight.add(n))
        .await?;

    // Verify completeness (only possible when the server reported a size).
    if planned.remote.size > 0 && written != planned.remote.size {
        return Err(MemoriesError::Network(format!(
            "'{}' arrived incomplete: {} of {} bytes",
            planned.remote.name, written, planned.remote.size
        )));
    }

    use tokio::io::AsyncWriteExt;
    file.flush().await.ok();
    // On Windows an open handle blocks renaming, so close the file first.
    drop(file);

    tokio::fs::rename(&tmp_path, &final_path).await.map_err(|e| {
        MemoriesError::Network(format!(
            "cannot save to {}: {e}",
            final_path.display()
        ))
    })?;

    guard.commit();
    Ok(written)
}

/// Deletes the temp file on drop unless [`TempFileGuard::commit`] was called.
/// This makes aborted/cancelled downloads leave no partial files behind.
struct TempFileGuard {
    path: PathBuf,
    committed: bool,
}

impl TempFileGuard {
    fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            committed: false,
        }
    }

    fn commit(&mut self) {
        self.committed = true;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_guard_removes_file_until_committed() {
        let dir = std::env::temp_dir().join(format!("ncas-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tmp = dir.join("x.part");

        {
            let _g = TempFileGuard::new(&tmp);
            std::fs::write(&tmp, b"partial").unwrap();
            assert!(tmp.exists());
        } // drop without commit
        assert!(!tmp.exists(), "temp file should be removed on drop");

        {
            let mut g = TempFileGuard::new(&tmp);
            std::fs::write(&tmp, b"complete").unwrap();
            g.commit();
        } // drop with commit
        assert!(tmp.exists(), "committed temp file must survive");

        std::fs::remove_file(&tmp).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
}
