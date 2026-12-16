package com.ruddo.nextcloudalbumsync.data

import java.net.URI
import java.net.URISyntaxException

/** A parsed Memories album share link. */
data class ShareLink(val baseUrl: String, val token: String)

/**
 * Why a pasted link could not be used; [message] is the text the UI shows.
 * Ported 1:1 from the Rust `LinkError`.
 */
sealed class LinkError(message: String) : Exception(message) {
    object Empty : LinkError("Please paste the Nextcloud share link.")

    class NotUrl(val input: String) :
        LinkError("'$input' is not a valid URL.")

    class NotHttp(val input: String) :
        LinkError("'$input' does not look like a Nextcloud link (http/https expected).")

    class NotAnAlbumShare(val input: String) :
        LinkError(
            "'$input' is not a Memories album share link " +
                "(expected .../apps/memories/a/<token>).",
        )

    object FilesShareInstead :
        LinkError(
            "That looks like a Files public link share (/s/<token>). " +
                "Only Memories album share links (.../apps/memories/a/<token>) are supported.",
        )

    object MissingToken :
        LinkError("The share link is missing its album token (.../apps/memories/a/<token>).")
}

private const val MARKER = "/apps/memories/a/"

/** Parses a user-pasted Memories album share link. */
fun parseShareLink(input: String): Result<ShareLink> = runCatching { parseOrThrow(input) }

private fun parseOrThrow(input: String): ShareLink {
    val trimmed = input.trim()
    if (trimmed.isEmpty()) throw LinkError.Empty

    // Be forgiving about a missing scheme when the rest looks like a URL.
    val withScheme = if (trimmed.contains("://")) trimmed else "https://$trimmed"
    val uri = try {
        URI(withScheme)
    } catch (e: URISyntaxException) {
        throw LinkError.NotUrl(trimmed)
    }
    val scheme = uri.scheme?.lowercase() ?: throw LinkError.NotHttp(trimmed)
    if (scheme != "http" && scheme != "https") throw LinkError.NotHttp(trimmed)

    val path = uri.path ?: ""
    // Locate the album-share marker; use the last occurrence so servers
    // mounted under odd prefixes still work.
    val idx = path.lastIndexOf(MARKER)
    if (idx < 0) {
        // Distinguish the common "wrong kind of link" case to help the user.
        if (path.contains("/s/")) throw LinkError.FilesShareInstead
        throw LinkError.NotAnAlbumShare(trimmed)
    }

    val token = path.substring(idx + MARKER.length).split('/', '?', '#').first()
    if (token.isEmpty()) throw LinkError.MissingToken

    val prefix = path.substring(0, idx)
    val baseUrl = origin(scheme, uri) + prefix + "/apps/memories"
    return ShareLink(baseUrl, token)
}

/** `scheme://host[:port]` with default ports omitted (the Rust url origin). */
private fun origin(scheme: String, uri: URI): String {
    val host = uri.host ?: ""
    val port = uri.port
    val default = when (scheme) {
        "http" -> 80
        "https" -> 443
        else -> -1
    }
    return if (port != -1 && port != default) "$scheme://$host:$port" else "$scheme://$host"
}
