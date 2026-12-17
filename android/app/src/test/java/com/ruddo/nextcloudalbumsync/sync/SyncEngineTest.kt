package com.ruddo.nextcloudalbumsync.sync

import com.ruddo.nextcloudalbumsync.data.MemoriesClient
import com.ruddo.nextcloudalbumsync.storage.StorageException
import com.ruddo.nextcloudalbumsync.storage.TargetStorage
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.OutputStream

/**
 * End-to-end engine tests on the JVM: the real [SyncEngine], [Plan],
 * [SyncProgress] and [MemoriesClient] against a MockWebServer and an
 * in-memory [TargetStorage] fake — the Kotlin counterpart of the Rust
 * integration tests.
 */
class SyncEngineTest {
    private lateinit var server: MockWebServer

    @Before
    fun setUp() {
        server = MockWebServer()
        server.start()
    }

    @After
    fun tearDown() {
        server.shutdown()
    }

    /** Routes listing vs. per-file stream requests; download order varies. */
    private fun route(daysJson: String, photosJson: String, streams: Map<Long, MockResponse>) {
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path ?: ""
                return when {
                    path.contains("api/days?") -> MockResponse().setBody(daysJson)
                    path.contains("api/stream/") -> {
                        val id = path.substringAfter("api/stream/")
                            .substringBefore('?').toLongOrNull()
                        streams[id] ?: MockResponse().setResponseCode(404)
                    }
                    path.matches(Regex(".*/api/days/\\d+.*")) -> MockResponse().setBody(photosJson)
                    else -> MockResponse().setResponseCode(404)
                }
            }
        }
    }

    private val daysJson = """[{"dayid":1,"count":2}]"""

    private fun photos(vararg specs: Pair<Long, Pair<String, Long>>): String =
        specs.joinToString(",", "[", "]") { (id, spec) ->
            """{"fileid":$id,"basename":"${spec.first}","size":${spec.second}}"""
        }

    private fun client() =
        MemoriesClient(server.url("/apps/memories").toString(), "TOK")

    @Test
    fun downloadsMissingFilesAndSkipsPresent() = runBlocking {
        route(
            daysJson,
            photos(1L to ("a.jpg" to 12L), 2L to ("b.jpg" to 10L)),
            mapOf(
                1L to MockResponse().setBody("already-here"),
                2L to MockResponse().setBody("data-for-b"),
            ),
        )
        val storage = FakeStorage()
        storage.files["a.jpg"] = "already-here".toByteArray()

        val progress = SyncProgress()
        val outcome = SyncEngine(client(), storage).run(progress)

        assertEquals(1L, outcome.downloadedFiles)
        assertEquals(10L, outcome.downloadedBytes)
        assertEquals(0, outcome.errorCount)
        assertEquals("data-for-b", String(storage.files["b.jpg"]!!))
        // The present file was not re-downloaded.
        assertEquals("already-here", String(storage.files["a.jpg"]!!))
        assertTrue(storage.files.keys.none { it.endsWith(".part") })

        val s = progress.snapshot()
        assertEquals(Phase.Finished, s.phase)
        assertEquals(2L, s.totalFiles)
        assertEquals(22L, s.totalBytes)
        assertEquals(2L, s.doneFiles)
        assertEquals(22L, s.doneBytes)
        assertEquals(0L, s.inflightBytes)
        assertTrue(s.errors.isEmpty())
    }

    @Test
    fun lowSpaceAbortsTheRunAndSkipsTheRest() = runBlocking {
        route(
            daysJson,
            photos(1L to ("a.jpg" to 12L), 2L to ("b.jpg" to 10L)),
            mapOf(
                1L to MockResponse().setBody("already-here"),
                2L to MockResponse().setBody("data-for-b"),
            ),
        )
        val storage = FakeStorage()
        storage.free = 0L

        val progress = SyncProgress()
        val outcome = SyncEngine(client(), storage).run(progress)

        // The guard trips on the first file: nothing is downloaded and the
        // second file is not even attempted.
        assertEquals(0L, outcome.downloadedFiles)
        assertEquals(0L, outcome.downloadedBytes)
        assertEquals(Phase.Failed, progress.snapshot().phase)
        assertTrue(
            progress.snapshot().errors.any { it == "Low on disk space" },
        )
        assertTrue(storage.files.isEmpty())
        assertTrue(storage.files.keys.none { it.endsWith(".part") })
    }

    @Test
    fun downloadErrorIsNonFatal() = runBlocking {
        route(
            daysJson,
            photos(1L to ("a.jpg" to 5L), 2L to ("b.jpg" to 5L)),
            mapOf(
                1L to MockResponse().setResponseCode(500),
                2L to MockResponse().setBody("world"),
            ),
        )
        val storage = FakeStorage()
        val progress = SyncProgress()
        val outcome = SyncEngine(client(), storage).run(progress)

        assertEquals(1L, outcome.downloadedFiles)
        assertEquals(1, outcome.errorCount)
        assertEquals(Phase.Finished, progress.snapshot().phase)
        assertEquals("world", String(storage.files["b.jpg"]!!))
        assertFalse(storage.files.containsKey("a.jpg"))
        assertTrue(
            progress.snapshot().errors.any { it.contains("failed to download 'a.jpg'") },
        )
    }

    @Test
    fun sizeMismatchRemovesTempAndLogsError() = runBlocking {
        // The server claims 100 bytes but sends 5.
        route(
            daysJson,
            photos(1L to ("a.jpg" to 100L)),
            mapOf(1L to MockResponse().setBody("short")),
        )
        val storage = FakeStorage()
        val progress = SyncProgress()
        val outcome = SyncEngine(client(), storage).run(progress)

        assertEquals(0L, outcome.downloadedFiles)
        assertEquals(1, outcome.errorCount)
        assertEquals(Phase.Finished, progress.snapshot().phase)
        assertTrue(storage.files.isEmpty()) // temp cleaned up, no final file
        assertTrue(
            progress.snapshot().errors.any { it.contains("arrived incomplete") },
        )
    }

    @Test
    fun listingFailureIsFatal() = runBlocking {
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse =
                if ((request.path ?: "").contains("api/days?")) {
                    MockResponse().setResponseCode(500)
                } else {
                    MockResponse().setBody("[]")
                }
        }
        val progress = SyncProgress()
        try {
            SyncEngine(client(), FakeStorage()).run(progress)
            fail("expected a fatal listing error")
        } catch (e: SyncError.List) {
            // expected
        }
        assertEquals(Phase.Failed, progress.snapshot().phase)
        assertTrue(progress.snapshot().errors.any { it.contains("failed to list the album") })
    }

    @Test
    fun localScanFailureIsFatal() = runBlocking {
        route(daysJson, photos(1L to ("a.jpg" to 5L)), mapOf(1L to MockResponse().setBody("hello")))
        val storage = FakeStorage(failList = true)
        val progress = SyncProgress()
        try {
            SyncEngine(client(), storage).run(progress)
            fail("expected a fatal local-scan error")
        } catch (e: SyncError.LocalScan) {
            // expected
        }
        assertEquals(Phase.Failed, progress.snapshot().phase)
        assertTrue(
            progress.snapshot().errors.any { it.contains("failed to read the target folder") },
        )
    }

    @Test
    fun cancellationStopsTheRunAndCleansUp() = runBlocking {
        // A stream that never ends until the download is cancelled.
        server.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val path = request.path ?: ""
                return when {
                    path.contains("api/days?") -> MockResponse().setBody(daysJson)
                    path.contains("api/stream/") ->
                        MockResponse().setBody("x".repeat(10_000)).throttleBody(10, 1,
                            java.util.concurrent.TimeUnit.SECONDS)
                    else -> MockResponse().setBody(photos(1L to ("a.jpg" to 10_000L)))
                }
            }
        }
        val storage = FakeStorage()
        val progress = SyncProgress()
        val job = launch(Dispatchers.Default) {
            try {
                SyncEngine(client(), storage).run(progress)
            } catch (e: CancellationException) {
                // expected
            }
        }
        // Let the download start, then cancel it.
        delay(300)
        job.cancelAndJoin()
        assertEquals(Phase.Cancelled, progress.snapshot().phase)
        assertTrue(storage.files.isEmpty()) // no temp file left behind
    }

    /** In-memory [TargetStorage] for the JVM tests. */
    private class FakeStorage(var failList: Boolean = false) : TargetStorage {
        /** Pinned free space for the low-space guard; null = undeterminable. */
        var free: Long? = Long.MAX_VALUE

        override fun freeSpace(): Long? = free
        val files = LinkedHashMap<String, ByteArray>()

        override suspend fun describe(): String = "fake"

        override suspend fun validate(): String? = null

        override suspend fun listFiles(): Map<String, Long> {
            if (failList) throw StorageException("cannot list the selected folder: boom")
            return files
                .filterKeys { !(it.startsWith(".") && it.endsWith(".part")) }
                .mapValues { it.value.size.toLong() }
        }

        override suspend fun create(name: String): OutputStream {
            files.remove(name) // replace an existing file
            return object : OutputStream() {
                private val buf = ByteArrayOutputStream()
                override fun write(b: Int) {
                    buf.write(b)
                }

                override fun write(b: ByteArray, off: Int, len: Int) {
                    buf.write(b, off, len)
                }

                override fun flush() {
                    buf.flush()
                }

                // The engine closes before renaming: commit the content.
                override fun close() {
                    files[name] = buf.toByteArray()
                }
            }
        }

        override suspend fun rename(from: String, to: String) {
            val data = files.remove(from) ?: throw StorageException("file not found: $from")
            files[to] = data
        }

        override suspend fun remove(name: String) {
            files.remove(name)
        }
    }
}