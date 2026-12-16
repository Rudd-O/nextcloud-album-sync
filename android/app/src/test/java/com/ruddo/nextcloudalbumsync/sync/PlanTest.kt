package com.ruddo.nextcloudalbumsync.sync

import com.ruddo.nextcloudalbumsync.data.RemoteFile
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Ported from the Rust `plan` test suite. */
class PlanTest {
    private fun rf(fileid: Long, name: String, size: Long) = RemoteFile(fileid, name, size)

    private fun local(vararg entries: Pair<String, Long>) = entries.toMap()

    @Test
    fun matchingFilesAreSkipped() {
        val remote = listOf(rf(1, "a.jpg", 10), rf(2, "b.jpg", 20))
        val plan = Plan.planSync(remote, local("a.jpg" to 10L, "b.jpg" to 20L))
        assertTrue(plan.downloads.isEmpty())
        assertEquals(2, plan.presentFiles)
        assertEquals(30L, plan.presentBytes)
        assertEquals(2, plan.totalFiles)
        assertEquals(30L, plan.totalBytes)
    }

    @Test
    fun sizeMismatchIsDownloaded() {
        val remote = listOf(rf(1, "a.jpg", 10), rf(2, "b.jpg", 20))
        val plan = Plan.planSync(remote, local("a.jpg" to 999L, "b.jpg" to 20L))
        assertEquals(1, plan.downloads.size)
        assertEquals(1L, plan.downloads[0].remote.fileid)
        assertEquals(1, plan.presentFiles)
    }

    @Test
    fun missingLocalFileIsDownloaded() {
        val remote = listOf(rf(1, "a.jpg", 10))
        val plan = Plan.planSync(remote, local())
        assertEquals(1, plan.downloads.size)
        assertEquals("a.jpg", plan.downloads[0].localName)
    }

    @Test
    fun invalidNamesAreSanitized() {
        val remote = listOf(rf(1, "we<ird>:name?.jpg", 10))
        val plan = Plan.planSync(remote, local())
        assertEquals("we_ird__name_.jpg", plan.downloads[0].localName)
    }

    @Test
    fun sanitizedNameMatchesExistingLocalFile() {
        val remote = listOf(rf(1, "we<ird>.jpg", 10))
        val plan = Plan.planSync(remote, local("we_ird_.jpg" to 10L))
        assertTrue(plan.downloads.isEmpty())
        assertEquals(1, plan.presentFiles)
    }

    @Test
    fun repeatedServerNamesGetParenthesizedSuffixes() {
        val remote = listOf(rf(1, "A.mp4", 10), rf(2, "A.mp4", 20), rf(3, "A.mp4", 30))
        val plan = Plan.planSync(remote, local())
        assertEquals(
            listOf("A.mp4", "A (1).mp4", "A (2).mp4"),
            plan.downloads.map { it.localName },
        )
    }

    @Test
    fun suffixSkipsNamesTakenByOtherFiles() {
        val remote = listOf(rf(1, "A.mp4", 1), rf(2, "A (1).mp4", 2), rf(3, "A.mp4", 3))
        val plan = Plan.planSync(remote, local())
        assertEquals(
            listOf("A (1).mp4", "A.mp4", "A (2).mp4"),
            plan.downloads.map { it.localName },
        )
    }

    @Test
    fun nameCollisionsGetSuffixes() {
        val remote = listOf(rf(1, "a<b>.jpg", 10), rf(2, "a_b_.jpg", 20), rf(3, "a<b>.jpg", 30))
        val plan = Plan.planSync(remote, local())
        assertEquals(
            listOf("a_b_.jpg", "a_b_ (1).jpg", "a_b_ (2).jpg"),
            plan.downloads.map { it.localName },
        )
        assertEquals(listOf(1L, 3L, 2L), plan.downloads.map { it.remote.fileid })
        assertEquals(3, plan.totalFiles)
        assertEquals(60L, plan.totalBytes)
    }

    @Test
    fun collisionSuffixSkipsTakenNames() {
        val remote = listOf(rf(1, "a.jpg", 1), rf(2, "a.jpg", 2), rf(3, "a_1.jpg", 3))
        val plan = Plan.planSync(remote, local())
        assertEquals(
            listOf("a.jpg", "a (1).jpg", "a_1.jpg"),
            plan.downloads.map { it.localName },
        )
    }

    @Test
    fun emptyAlbum() {
        val plan = Plan.planSync(emptyList(), local("x.jpg" to 1L))
        assertEquals(0, plan.totalFiles)
        assertEquals(0L, plan.totalBytes)
        assertTrue(plan.downloads.isEmpty())
    }

    @Test
    fun planIsDeterministic() {
        val remote = listOf(rf(2, "z.jpg", 1), rf(1, "a.jpg", 2), rf(3, "m.jpg", 3))
        val p1 = Plan.planSync(remote, local())
        val p2 = Plan.planSync(remote, local())
        assertEquals(p1, p2)
        assertEquals(listOf(1L, 3L, 2L), p1.downloads.map { it.remote.fileid })
    }
}
