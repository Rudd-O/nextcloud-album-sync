package com.ruddo.nextcloudalbumsync.sync

import java.nio.charset.StandardCharsets.UTF_8

/**
 * File-name sanitization so downloaded files can be created on
 * FAT32 / NTFS / ext4 without clients hitting invalid-file-name errors.
 *
 * Ported 1:1 from the Rust `sanitize` module. The rules are the strictest
 * common denominator: forbidden characters -> `_`, trailing dots/spaces
 * stripped, a 255-byte cap (extension preserved), and reserved Windows
 * device names prefixed with `_`. Deterministic — the same remote name
 * always maps to the same local name, which is what makes incremental
 * re-syncs possible.
 */
object Sanitize {
    /** Longest file name we produce, in bytes (ext4 / FAT32 / NTFS limit). */
    const val MAX_FILE_NAME_BYTES = 255

    private val RESERVED_STEMS = setOf(
        "CON", "PRN", "AUX", "NUL",
        "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
        "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    )

    private fun isForbidden(c: Char): Boolean =
        c == '<' || c == '>' || c == ':' || c == '"' || c == '/' || c == '\\' ||
            c == '|' || c == '?' || c == '*' || c.code < 0x20

    private fun trimTrailing(name: String): String {
        var n = name
        while (n.endsWith('.') || n.endsWith(' ')) n = n.dropLast(1)
        return n
    }

    private fun isReservedStem(name: String): Boolean =
        name.substringBefore('.').uppercase() in RESERVED_STEMS

    private fun splitExtension(name: String): Pair<String, String> {
        val i = name.lastIndexOf('.')
        return if (i > 0) name.substring(0, i) to name.substring(i) else name to ""
    }

    /**
     * Truncates [s] to at most [max] UTF-8 bytes without splitting a code
     * point. Shared with [Plan] (the Rust `truncate_at_char_boundary`).
     */
    internal fun truncateToBytes(s: String, max: Int): String {
        if (s.toByteArray(UTF_8).size <= max) return s
        val sb = StringBuilder()
        var bytes = 0
        for (cp in s.codePoints().toArray()) {
            val cs = String(Character.toChars(cp))
            val n = cs.toByteArray(UTF_8).size
            if (bytes + n > max) break
            sb.append(cs)
            bytes += n
        }
        return sb.toString()
    }

    private fun truncateBytes(s: String, max: Int): String =
        trimTrailing(truncateToBytes(s, max))

    private fun truncateWithExtension(name: String, max: Int): String {
        val (stem, ext) = splitExtension(name)
        val extToUse = if (ext.toByteArray(UTF_8).size < 32) ext else ""
        val stemMax = (max - extToUse.toByteArray(UTF_8).size).coerceAtLeast(0)
        val newStem = truncateBytes(stem, stemMax).ifEmpty { "_" }
        return newStem + extToUse
    }

    /**
     * Converts a remote file name into a name that is safe to create on
     * FAT32 / NTFS / ext4 hosts: never empty, never longer than
     * [MAX_FILE_NAME_BYTES] bytes, and not ending with a dot or space.
     */
    fun sanitizeFileName(raw: String): String {
        // 1. Replace forbidden characters. Path separators are replaced (not
        //    treated as directory structure): a remote basename must never
        //    create — or escape from — directories locally.
        var name = buildString(raw.length) {
            for (c in raw) append(if (isForbidden(c)) '_' else c)
        }
        // 2. No trailing dots/spaces (Windows would strip them anyway).
        name = trimTrailing(name)
        // 3. Enforce the 255-byte limit, keeping the extension when possible.
        if (name.toByteArray(UTF_8).size > MAX_FILE_NAME_BYTES) {
            name = trimTrailing(truncateWithExtension(name, MAX_FILE_NAME_BYTES))
        }
        if (name.isEmpty()) name = "_"
        // 4. Reserved device names get a `_` prefix (CON, NUL, COM1, ...).
        if (isReservedStem(name)) {
            var prefixed = "_$name"
            if (prefixed.toByteArray(UTF_8).size > MAX_FILE_NAME_BYTES) {
                prefixed = trimTrailing(truncateWithExtension(prefixed, MAX_FILE_NAME_BYTES))
            }
            name = prefixed
        }
        return name
    }
}
