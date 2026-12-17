package com.ruddo.nextcloudalbumsync.storage

import java.io.OutputStream

/**
 * A sync-target failure (target unreadable, document cannot be created,
 * renamed or removed). The message is user-facing.
 */
class StorageException(message: String, cause: Throwable? = null) : Exception(message, cause)

/**
 * A sync target: somewhere the album is synchronized into.
 *
 * The engine talks only through this interface, so the same core runs over
 * the Storage Access Framework tree (Android). Ported 1:1 from the Rust
 * `storage::FileSystem` trait — the same contract: listing failures are
 * fatal for a sync, [`create`] hands back the stream the download writes
 * into, [`remove`] of a missing file is a no-op.
 */
interface TargetStorage {
    /** Human-readable description of the target, for the UI. */
    suspend fun describe(): String

    /**
     * Re-checks that the target is still usable (the folder still exists /
     * the tree permission is still held). Returns `null` when accessible,
     * otherwise the message to show.
     */
    suspend fun validate(): String?

    /**
     * Files directly inside the target (name → size in bytes).
     *
     * Implementations skip sub-directories and their own temp files
     * (`.<name>.<fileid>.part`); a target that cannot be read is an error
     * (fatal for the sync).
     */
    suspend fun listFiles(): Map<String, Long>

    /**
     * Creates the file `name` (replacing an existing one) and returns the
     * stream the download writes into. The caller closes it; the engine
     * closes it *before* renaming (an open stream can block a rename).
     */
    suspend fun create(name: String): OutputStream

    /** Renames `from` to `to` (names inside the target), replacing `to`. */
    suspend fun rename(from: String, to: String)

    /** Removes the file `name` (temp-file cleanup). A missing file is not
     * an error. */
    suspend fun remove(name: String)

    /** Free bytes on the volume holding the target (what the app can
     * actually use), or `null` when the volume's free space cannot be
     * determined — the engine then skips the low-space guard for the run.
     * Mirrors the Rust `FileSystem::free_space`. */
    fun freeSpace(): Long?
}