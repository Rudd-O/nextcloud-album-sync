package com.ruddo.nextcloudalbumsync.sync

import java.util.concurrent.atomic.AtomicLong

/** High-level state of a sync run, as seen by the UI. */
enum class Phase { Listing, Downloading, Finished, Failed, Cancelled }

/** Immutable snapshot of the progress state for rendering. */
data class ProgressSnapshot(
    val phase: Phase,
    val totalFiles: Long,
    val totalBytes: Long,
    /** Files whose name+size already matched, plus files downloaded this run. */
    val doneFiles: Long,
    /** Bytes of album content present locally (matched + downloaded). */
    val doneBytes: Long,
    /**
     * Bytes written so far by still-in-flight downloads. Live progress is
     * `doneBytes + inflightBytes`, which moves continuously during large
     * downloads instead of jumping per file.
     */
    val inflightBytes: Long,
    val errors: List<String>,
)

/**
 * State shared between the sync worker and the UI. Ported from the Rust
 * `progress` module: atomic counters plus a lock-guarded error log. The
 * in-flight guard ([guardInflight]) tracks bytes written by downloads that
 * have not completed yet, so the bar moves during large files.
 */
class SyncProgress {
    @Volatile private var phaseField: Phase = Phase.Listing

    private val totalFiles = AtomicLong(0)
    private val totalBytes = AtomicLong(0)
    private val doneFiles = AtomicLong(0)
    private val doneBytes = AtomicLong(0)
    private val inflightBytes = AtomicLong(0)
    private val errors = ArrayList<String>()

    fun phase(): Phase = phaseField

    fun setPhase(p: Phase) {
        phaseField = p
    }

    /** Records the album totals once the listing completed. */
    fun setTotals(files: Long, bytes: Long) {
        totalFiles.set(files)
        totalBytes.set(bytes)
    }

    /** Adds newly matched/downloaded files and bytes to the done counters. */
    fun addDone(files: Long, bytes: Long) {
        doneFiles.addAndGet(files)
        doneBytes.addAndGet(bytes)
    }

    fun addInflight(n: Long) {
        inflightBytes.addAndGet(n)
    }

    private fun subInflight(n: Long) {
        // Exact by construction: every added byte is tracked by the guard
        // that added it, so this can never underflow.
        inflightBytes.addAndGet(-n)
    }

    fun logError(msg: String) {
        synchronized(errors) { errors.add(msg) }
    }

    fun errorCount(): Int = synchronized(errors) { errors.size }

    fun snapshot(): ProgressSnapshot = synchronized(errors) {
        ProgressSnapshot(
            phaseField,
            totalFiles.get(),
            totalBytes.get(),
            doneFiles.get(),
            doneBytes.get(),
            inflightBytes.get(),
            ArrayList(errors),
        )
    }

    /**
     * RAII-style guard (the Rust `InflightGuard`): tracks one in-flight
     * download's byte contribution; [close] — via `use { }`, so on success,
     * failure *or* cancellation — subtracts it again, leaking nothing.
     */
    fun guardInflight(): InflightGuard = InflightGuard()

    inner class InflightGuard : AutoCloseable {
        private var contribution = 0L

        fun add(n: Long) {
            contribution =
                if (n > 0 && contribution > Long.MAX_VALUE - n) Long.MAX_VALUE
                else contribution + n
            addInflight(n)
        }

        override fun close() {
            if (contribution > 0) subInflight(contribution)
        }
    }
}
