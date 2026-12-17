package com.ruddo.nextcloudalbumsync.ui

import com.ruddo.nextcloudalbumsync.sync.Phase
import com.ruddo.nextcloudalbumsync.sync.ProgressSnapshot
import org.junit.Assert.assertEquals
import org.junit.Test

/** The status line must match the desktop editions' `status_line`. */
class FormatTest {
    private fun snap(phase: Phase) = ProgressSnapshot(
        phase = phase,
        totalFiles = 3,
        totalBytes = 1048576,
        doneFiles = 1,
        doneBytes = 524288,
        inflightBytes = 0,
        errors = emptyList(),
    )

    @Test
    fun downloadingLineCarriesRateAndEta() {
        assertEquals(
            "1 / 3 file(s) · 512.0 KiB / 1.0 MiB · 200.0 KiB/s · ETA 3s",
            Format.statusLine(snap(Phase.Downloading), 204800.0, 3L),
        )
    }

    @Test
    fun listingLineHasNoRate() {
        val listing = ProgressSnapshot(
            phase = Phase.Listing,
            totalFiles = 0,
            totalBytes = 0,
            doneFiles = 0,
            doneBytes = 0,
            inflightBytes = 0,
            errors = emptyList(),
        )
        assertEquals(
            "0 / 0 file(s) · 0 B / 0 B",
            Format.statusLine(listing, 0.0, null),
        )
    }

    @Test
    fun durationMatchesDesktopEtaShape() {
        assertEquals("42s", Format.duration(42))
        assertEquals("2m05s", Format.duration(125))
        assertEquals("12m30s", Format.duration(750))
        assertEquals("1h01m", Format.duration(3660))
    }
}