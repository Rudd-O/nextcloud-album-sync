package com.ruddo.nextcloudalbumsync.sync

import com.ruddo.nextcloudalbumsync.data.MemoriesClient
import com.ruddo.nextcloudalbumsync.data.MemoriesError
import com.ruddo.nextcloudalbumsync.data.RemoteFile
import com.ruddo.nextcloudalbumsync.storage.TargetStorage
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.asFlow
import kotlinx.coroutines.flow.flatMapMerge
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.withContext
import kotlin.coroutines.coroutineContext

/** Number of files downloaded in parallel. */
const val DOWNLOAD_CONCURRENCY = 4

/** Free-space headroom kept above the next file's size (mirrors the Rust
 * engine): a download that would leave the target volume with less than
 * this free refuses to start, so a sync can never fill a device's disk. */
const val LOW_SPACE_HEADROOM = 1024L * 1024L * 1024L

/**
 * Fatal errors: they stop the whole sync (per spec, listing and local
 * scanning are fatal; download errors are not).
 */
sealed class SyncError(message: String, cause: Throwable?) : Exception(message, cause) {
    /** Listing the album failed. */
    class List(cause: Throwable) : SyncError("failed to list the album: ${cause.message}", cause)

    /** The local target folder could not be read. */
    class LocalScan(cause: Throwable) :
        SyncError("failed to read the target folder: ${cause.message}", cause)
}

/** Result of a completed sync run. */
data class Outcome(
    /** Files downloaded during this run. */
    val downloadedFiles: Long,
    /** Bytes downloaded during this run. */
    val downloadedBytes: Long,
    /** Number of non-fatal errors logged during the run. */
    val errorCount: Int,
)

/**
 * The sync engine: drives listing, planning and downloading, and reports
 * progress + errors through [SyncProgress].
 *
 * Ported from the Rust `sync::engine`. Cancellation is plain coroutine
 * cancellation (the Rust watch-channel `CancelReceiver` is gone): when the
 * calling job is cancelled, in-flight downloads abort, their temp-file
 * guards clean up under [NonCancellable], and [run] rethrows
 * [CancellationException] after marking the run cancelled.
 */
class SyncEngine(private val client: MemoriesClient, private val storage: TargetStorage) {
    /**
     * Runs the full sync.
     *
     * * Listing / local-scan failures are logged into [progress], marked
     *   the run failed, and thrown as [SyncError] (fatal, per spec).
     * * Individual download failures are logged into [progress] and the
     *   run continues.
     * * Cancelling the calling job aborts in-flight downloads immediately;
     *   [run] sets the phase to cancelled and rethrows.
     */
    suspend fun run(progress: SyncProgress): Outcome = coroutineScope {
        // ---- Phase 1: list the remote album (fatal on error) ----
        progress.setPhase(Phase.Listing)
        val remote: List<RemoteFile> = try {
            client.listAlbum()
        } catch (e: CancellationException) {
            progress.setPhase(Phase.Cancelled)
            throw e
        } catch (e: Exception) {
            progress.logError("failed to list the album: ${e.message}")
            progress.setPhase(Phase.Failed)
            throw SyncError.List(e)
        }

        // ---- Phase 2: list the sync target (fatal on error) ----
        val local: Map<String, Long> = try {
            storage.listFiles()
        } catch (e: CancellationException) {
            progress.setPhase(Phase.Cancelled)
            throw e
        } catch (e: Exception) {
            progress.logError("failed to read the target folder: ${e.message}")
            progress.setPhase(Phase.Failed)
            throw SyncError.LocalScan(e)
        }

        // ---- Phase 3: plan ----
        val plan = Plan.planSync(remote, local)
        progress.setTotals(plan.totalFiles.toLong(), plan.totalBytes)
        progress.addDone(plan.presentFiles.toLong(), plan.presentBytes)
        progress.setPhase(Phase.Downloading)

        // The guard needs the target's free space; say so once when it
        // cannot be determined (trees whose provider does not map to a
        // real path).
        if (storage.freeSpace() == null) {
            progress.logError(
                "free space of the target could not be determined; the low-space guard is inactive for this run",
            )
        }

        // ---- Phase 4: download mismatches (4 at a time) ----
        var downloadedFiles = 0L
        var downloadedBytes = 0L
        var hitLowSpace = false
        try {
            plan.downloads.asFlow()
                .flatMapMerge(concurrency = DOWNLOAD_CONCURRENCY) { planned ->
                    flow {
                        // Once the guard has tripped, later files are not
                        // attempted at all.
                        if (hitLowSpace) return@flow
                        val result = try {
                            Result.success(downloadOne(planned, progress))
                        } catch (e: CancellationException) {
                            // Cancellation must propagate, never be logged.
                            throw e
                        } catch (e: Exception) {
                            Result.failure(e)
                        }
                        emit(planned to result)
                    }
                }
                .collect { (planned, result) ->
                    result.onSuccess { bytes ->
                        downloadedFiles++
                        downloadedBytes += bytes
                        progress.addDone(1, bytes)
                    }.onFailure { e ->
                        if (e is MemoriesError.LowSpace) {
                            // The target volume is too full: stop here —
                            // no further download is attempted.
                            progress.logError("Low on disk space")
                            hitLowSpace = true
                        } else {
                            // Download errors are not fatal: log and move on.
                            progress.logError(
                                "failed to download '${planned.remote.name}': ${e.message}",
                            )
                        }
                    }
                }
        } catch (e: CancellationException) {
            progress.setPhase(Phase.Cancelled)
            throw e
        }

        progress.setPhase(if (hitLowSpace) Phase.Failed else Phase.Finished)
        Outcome(downloadedFiles, downloadedBytes, progress.errorCount())
    }

    /**
     * Downloads one planned file:
     *
     * 1. stream the bytes into a temporary file (hidden
     *    `.<name>.<fileid>.part`), reporting every received chunk into an
     *    in-flight progress guard,
     * 2. verify the transferred size,
     * 3. close the stream and rename it to the final name.
     *
     * On any failure (including cancellation) the temp file is removed and
     * the in-flight guard releases its byte contribution.
     */
    private suspend fun downloadOne(planned: PlannedFile, progress: SyncProgress): Long {
        coroutineContext.ensureActive()
        // Low-space guard: refuse to start a file the target volume
        // cannot hold with the headroom intact.
        storage.freeSpace()?.let { free ->
            if (free <= LOW_SPACE_HEADROOM + planned.remote.size) {
                throw MemoriesError.LowSpace()
            }
        }
        val tmpName = ".${planned.localName}.${planned.remote.fileid}.part"
        val guard = progress.guardInflight()
        var committed = false
        try {
            val out = storage.create(tmpName)
            val written = try {
                client.downloadTo(planned.remote, out) { n -> guard.add(n) }
            } finally {
                // Close before the rename: an open stream can block a
                // rename, and the SAF provider holds it until closed.
                runCatching { out.flush() }
                runCatching { out.close() }
            }
            // Verify completeness (only possible when the server reported
            // a size).
            if (planned.remote.size > 0 && written != planned.remote.size) {
                throw MemoriesError.Network(
                    "'${planned.remote.name}' arrived incomplete: " +
                        "$written of ${planned.remote.size} bytes",
                )
            }
            try {
                storage.rename(tmpName, planned.localName)
            } catch (e: Exception) {
                throw MemoriesError.Network(
                    "cannot save to ${planned.localName}: ${e.message}",
                )
            }
            committed = true
            return written
        } finally {
            guard.close()
            if (!committed) {
                // The coroutine may already be cancelled here; the cleanup
                // still has to run, so it escapes the cancellation.
                withContext(NonCancellable) {
                    runCatching { storage.remove(tmpName) }
                }
            }
        }
    }
}