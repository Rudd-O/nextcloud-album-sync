package com.ruddo.nextcloudalbumsync.data

/** A single file inside the shared album. */
data class RemoteFile(
    /** Nextcloud file ID (used for the download URL). */
    val fileid: Long,
    /** File name on the server (`basename` from the Memories API). */
    val name: String,
    /** Size in bytes (`0` when the server did not report a size). */
    val size: Long,
)
