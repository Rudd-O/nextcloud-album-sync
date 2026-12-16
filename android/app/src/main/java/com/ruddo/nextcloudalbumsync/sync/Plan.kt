package com.ruddo.nextcloudalbumsync.sync

import com.ruddo.nextcloudalbumsync.data.RemoteFile
import java.nio.charset.StandardCharsets.UTF_8

/** A remote file together with the (unique, sanitized) name it gets locally. */
data class PlannedFile(val remote: RemoteFile, val localName: String)

/** The result of comparing the remote and local listings. */
data class SyncPlan(
    /** Files that must be downloaded, in a deterministic order. */
    val downloads: List<PlannedFile>,
    /** Total number of files in the album. */
    val totalFiles: Int,
    /** Total size of the album in bytes. */
    val totalBytes: Long,
    /** Files already present locally with a matching name + size. */
    val presentFiles: Int,
    /** Bytes of the album already present locally. */
    val presentBytes: Long,
)

/**
 * Plans an incremental sync: a remote file counts as already synced when a
 * local file exists whose name equals the *sanitized* remote name and whose
 * size matches; everything else is (re-)downloaded from byte 0.
 *
 * Ported 1:1 from the Rust `plan` module.
 */
object Plan {
    /**
     * Sanitized, collision-free local name for [remote], given the names
     * already claimed in [taken]. Two remote files can want the same local
     * name (the album lists it twice, or sanitization maps two names onto
     * one); repeats get a ` (N)` suffix before the extension. The assignment
     * is deterministic because [planSync] processes files in (name, fileid)
     * order.
     */
    fun uniqueLocalName(remote: RemoteFile, taken: MutableSet<String>): String {
        val desired = Sanitize.sanitizeFileName(remote.name)
        if (taken.add(desired)) return desired

        val i = desired.lastIndexOf('.')
        val stem = if (i > 0) desired.substring(0, i) else desired
        val ext = if (i > 0) desired.substring(i) else ""
        val extBytes = ext.toByteArray(UTF_8).size

        var n = 1L
        while (true) {
            val suffix = " ($n)"
            val suffixBytes = suffix.toByteArray(UTF_8).size
            val stemBudget =
                (Sanitize.MAX_FILE_NAME_BYTES - extBytes - suffixBytes).coerceAtLeast(0)
            val stemPart = Sanitize.truncateToBytes(stem, stemBudget)
            val candidate = stemPart + suffix + ext
            if (taken.add(candidate)) return candidate
            n++
        }
    }

    /** Compares the remote album with the local folder and produces a plan. */
    fun planSync(remote: List<RemoteFile>, local: Map<String, Long>): SyncPlan {
        // Deterministic order: by remote name, then file ID.
        val ordered = remote.sortedWith(compareBy({ it.name }, { it.fileid }))
        val taken = HashSet<String>()
        val downloads = mutableListOf<PlannedFile>()
        var presentFiles = 0
        var presentBytes = 0L
        var totalBytes = 0L
        for (file in ordered) {
            totalBytes = satAdd(totalBytes, file.size)
            val localName = uniqueLocalName(file, taken)
            val localSize = local[localName]
            if (localSize != null && localSize == file.size) {
                // Name + size match: already synced, nothing to do.
                presentFiles++
                presentBytes = satAdd(presentBytes, file.size)
            } else {
                // Missing locally, or size mismatch (changed/corrupted).
                downloads.add(PlannedFile(file, localName))
            }
        }
        return SyncPlan(downloads, remote.size, totalBytes, presentFiles, presentBytes)
    }

    private fun satAdd(a: Long, b: Long): Long =
        if (b > 0 && a > Long.MAX_VALUE - b) Long.MAX_VALUE else a + b
}
