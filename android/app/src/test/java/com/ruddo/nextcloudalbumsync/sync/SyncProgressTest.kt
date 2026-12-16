package com.ruddo.nextcloudalbumsync.sync

import org.junit.Assert.assertEquals
import org.junit.Test

/** Ported from the Rust `sync::progress` test suite. */
class SyncProgressTest {
    @Test
    fun countersAndErrors() {
        val p = SyncProgress()
        assertEquals(Phase.Listing, p.phase())
        p.setTotals(10, 1000)
        p.addDone(3, 300)
        p.logError("boom")
        p.setPhase(Phase.Finished)

        val s = p.snapshot()
        assertEquals(Phase.Finished, s.phase)
        assertEquals(10L, s.totalFiles)
        assertEquals(1000L, s.totalBytes)
        assertEquals(3L, s.doneFiles)
        assertEquals(300L, s.doneBytes)
        assertEquals(0L, s.inflightBytes)
        assertEquals(listOf("boom"), s.errors)
        assertEquals(1, p.errorCount())
    }

    @Test
    fun inflightGuardTracksAndReleasesBytes() {
        val p = SyncProgress()

        p.guardInflight().use { g ->
            g.add(100)
            g.add(50)
            assertEquals(150L, p.snapshot().inflightBytes)
        } // close() released the 150

        assertEquals(0L, p.snapshot().inflightBytes)

        // Two concurrent downloads track independently.
        val g1 = p.guardInflight()
        g1.add(100)
        val g2 = p.guardInflight()
        g2.add(7)
        assertEquals(107L, p.snapshot().inflightBytes)

        g1.close()
        assertEquals(7L, p.snapshot().inflightBytes)
        p.addDone(1, 100)
        assertEquals(100L, p.snapshot().doneBytes)
        assertEquals(7L, p.snapshot().inflightBytes)

        g2.close()
        assertEquals(0L, p.snapshot().inflightBytes)
    }
}
