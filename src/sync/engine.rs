//! The sync engine: drives listing, planning and downloading, and reports
//! progress + errors to the UI thread.

use std::collections::HashMap;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use futures::StreamExt;

use crate::local::scan_local;
use crate::memories::{MemoriesClient, MemoriesError, RemoteFile};
use crate::storage::{SharedFileSystem, TargetWriter};

use super::cancel::CancelReceiver;
use super::plan::{PlannedFile, plan_sync};
use super::progress::{Phase, SyncProgress};

/// Number of files downloaded in parallel.
const DOWNLOAD_CONCURRENCY: usize = 4;

/// Free-space headroom kept above the next file's size: a download that
/// would leave the target volume with less than this free refuses to
/// start, so a sync can never fill a device's disk mid-transfer.
pub const LOW_SPACE_HEADROOM: u64 = 1024 * 1024 * 1024;

/// Whether the low-space guard trips for a file of `size` bytes: the
/// target volume has at or below the headroom plus the file's size free.
/// Free space that cannot be determined (`None`) never trips.
fn low_space(free: Option<u64>, size: u64) -> bool {
    free.is_some_and(|free| free <= LOW_SPACE_HEADROOM + size)
}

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

/// Runs one incremental sync of a Memories album into a sync target.
pub struct SyncEngine {
    client: MemoriesClient,
    fs: SharedFileSystem,
}

impl SyncEngine {
    pub fn new(client: MemoriesClient, fs: SharedFileSystem) -> Self {
        Self { client, fs }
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
        // Cancellation must end the run even while the listing request is
        // stalled: without the select! the no-data timeout (30 s) would hold
        // the run up before the cancel check below could fire.
        let listed = tokio::select! {
            listed = self.client.list_album() => listed,
            _ = cancel.cancelled() => {
                progress.set_phase(Phase::Cancelled);
                return Ok(Outcome {
                    cancelled: true,
                    ..Default::default()
                });
            }
        };
        let remote: Vec<RemoteFile> = match listed {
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

        // ---- Phase 2: list the sync target (fatal on error) ----
        let local: HashMap<String, u64> = match scan_local(&*self.fs) {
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

        // The guard needs the target's free space; say so once when it
        // cannot be determined (Android trees whose provider does not map
        // to a real path).
        if self.fs.free_space().is_none() {
            progress.log_error(
                "free space of the target could not be determined; the low-space guard is inactive for this run",
            );
        }

        // ---- Phase 4: download mismatches ----
        let mut downloaded_files: u64 = 0;
        let mut downloaded_bytes: u64 = 0;
        let mut hit_low_space = false;

        let mut downloads = futures::stream::iter(plan.downloads)
            .map(|planned| {
                let client = self.client.clone();
                let fs = Arc::clone(&self.fs);
                let cancel = cancel.clone();
                let progress = Arc::clone(&progress);
                async move {
                    let remote_name = planned.remote.name.clone();
                    let result = download_one(&client, &fs, &planned, &cancel, &progress).await;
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
                Some((_name, Err(MemoriesError::LowSpace))) => {
                    // The target volume is too full: stop here — no
                    // further download is attempted.
                    progress.log_error(MemoriesError::LowSpace.to_string());
                    hit_low_space = true;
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
        } else if hit_low_space {
            Phase::Failed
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
/// 3. rename it to the final name.
///
/// On any failure (including cancellation) the temp file is removed and the
/// in-flight guard releases its byte contribution.
async fn download_one(
    client: &MemoriesClient,
    fs: &SharedFileSystem,
    planned: &PlannedFile,
    cancel: &CancelReceiver,
    progress: &Arc<SyncProgress>,
) -> Result<u64, MemoriesError> {
    if cancel.is_cancelled() {
        return Err(MemoriesError::Cancelled);
    }

    // Low-space guard: refuse to start a file the target volume cannot
    // hold with the headroom intact.
    if low_space(fs.free_space(), planned.remote.size) {
        return Err(MemoriesError::LowSpace);
    }

    let tmp_name = format!(".{}.{}.part", planned.local_name, planned.remote.fileid);
    let mut guard = TempFileGuard::new(Arc::clone(fs), tmp_name.clone());
    let mut inflight = SyncProgress::guard_inflight(progress);

    let sink: TargetWriter = fs
        .create(&tmp_name)
        .await
        .map_err(MemoriesError::Network)?;

    let written = {
        // `out` owns the pinned sink and is dropped at the end of this
        // block: the native file handle / SAF output stream is closed
        // before the rename (an open handle can block a rename, and the
        // SAF provider holds the stream until it is closed).
        let mut out = AnySink(Box::pin(sink));
        let written = client
            .download_to(&planned.remote, &mut out, cancel, |n| inflight.add(n))
            .await?;
        // Verify completeness (only possible when the server reported a size).
        if planned.remote.size > 0 && written != planned.remote.size {
            return Err(MemoriesError::Network(format!(
                "'{}' arrived incomplete: {} of {} bytes",
                planned.remote.name, written, planned.remote.size
            )));
        }
        use tokio::io::AsyncWriteExt;
        out.flush().await.ok();
        written
    };

    fs.rename(&tmp_name, &planned.local_name)
        .map_err(|e| {
            MemoriesError::Network(format!("cannot save to {}: {e}", planned.local_name))
        })?;

    guard.commit();
    Ok(written)
}

/// Owns the pinned sink so the generic `download_to` can consume it.
struct AnySink(Pin<TargetWriter>);

impl tokio::io::AsyncWrite for AnySink {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.get_mut().0.as_mut().poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_mut().0.as_mut().poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_mut().0.as_mut().poll_shutdown(cx)
    }
}

/// Deletes the temp file on drop unless [`TempFileGuard::commit`] was called.
/// This makes aborted/cancelled downloads leave no partial files behind.
struct TempFileGuard {
    fs: SharedFileSystem,
    name: String,
    committed: bool,
}

impl TempFileGuard {
    fn new(fs: SharedFileSystem, name: String) -> Self {
        Self {
            fs,
            name,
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
            let _ = self.fs.remove(&self.name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::NativeFs;

    #[test]
    fn low_space_guard_trips_at_the_headroom_boundary() {
        let size = 500;
        let edge = LOW_SPACE_HEADROOM + size;
        assert!(!low_space(None, size), "unknown free space never trips");
        assert!(!low_space(Some(edge + 1), size), "above the edge it passes");
        assert!(low_space(Some(edge), size), "at the edge it trips");
        assert!(low_space(Some(edge - 1), size), "below the edge it trips");
        assert!(low_space(Some(0), 0), "a zero-size file trips at zero free");
    }

    #[test]
    fn temp_guard_removes_file_until_committed() {
        let dir = std::env::temp_dir().join(format!("ncas-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fs: SharedFileSystem = Arc::new(NativeFs::new(&dir).unwrap());
        let tmp = dir.join("x.part");

        {
            let _g = TempFileGuard::new(Arc::clone(&fs), "x.part".to_string());
            std::fs::write(&tmp, b"partial").unwrap();
            assert!(tmp.exists());
        } // drop without commit
        assert!(!tmp.exists(), "temp file should be removed on drop");

        {
            let mut g = TempFileGuard::new(Arc::clone(&fs), "x.part".to_string());
            std::fs::write(&tmp, b"complete").unwrap();
            g.commit();
        } // drop with commit
        assert!(tmp.exists(), "committed temp file must survive");

        std::fs::remove_file(&tmp).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
}
