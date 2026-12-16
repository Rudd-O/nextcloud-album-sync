package com.ruddo.nextcloudalbumsync.ui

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

    /** Seconds → "42s" / "3m 05s" / "1h 04m". */
    fun duration(seconds: Long): String {
        if (seconds < 60) return "${seconds}s"
        val m = seconds / 60
        if (m < 60) return "%dm %02ds".format(Locale.ROOT, m, seconds % 60)
        return "%dh %02dm".format(Locale.ROOT, m / 60, m % 60)
    }
}