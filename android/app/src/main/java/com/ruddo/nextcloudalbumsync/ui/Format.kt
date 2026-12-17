package com.ruddo.nextcloudalbumsync.ui

import com.ruddo.nextcloudalbumsync.sync.Phase
import com.ruddo.nextcloudalbumsync.sync.ProgressSnapshot
import java.util.Locale

/** Human-readable formatting for the progress display. */
object Format {
    private val UNITS = listOf("B", "KiB", "MiB", "GiB", "TiB")

    /** Byte count → "823 B" / "1.5 MiB" (binary units, like the desktop UI). */
    fun bytes(n: Long): String {
        if (n < 1024) return "$n B"
        var v = n.toDouble()
        var u = 0
        while (v >= 1024.0 && u < UNITS.size - 1) {
            v /= 1024.0
            u++
        }
        return String.format(Locale.ROOT, "%.1f %s", v, UNITS[u])
    }

    /** Seconds → "42s" / "12m30s" / "1h05m" (same shape as the desktop ETA). */
    fun duration(seconds: Long): String {
        if (seconds < 60) return "${seconds}s"
        val m = seconds / 60
        if (m < 60) return "%dm%02ds".format(Locale.ROOT, m, seconds % 60)
        return "%dh%02dm".format(Locale.ROOT, m / 60, m % 60)
    }

    /**
     * The one status line — counts, then rate and ETA while downloading —
     * in the same format as the desktop editions' `status_line`.
     */
    fun statusLine(
        snap: ProgressSnapshot,
        rateBps: Double,
        etaSeconds: Long?,
    ): String {
        val live = snap.doneBytes + snap.inflightBytes
        val line = StringBuilder()
            .append(snap.doneFiles)
            .append(" / ")
            .append(snap.totalFiles)
            .append(" file(s) · ")
            .append(bytes(live))
            .append(" / ")
            .append(bytes(snap.totalBytes))
        if (snap.phase == Phase.Downloading) {
            line.append(" · ").append(bytes(rateBps.toLong())).append("/s")
            val eta = etaSeconds ?: 0
            if (eta > 0) line.append(" · ETA ").append(duration(eta))
        }
        return line.toString()
    }
}