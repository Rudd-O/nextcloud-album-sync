package com.ruddo.nextcloudalbumsync.data

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import java.io.ByteArrayOutputStream

/**
 * Memories API client tests against a mock server — the Kotlin counterpart
 * of the Rust integration tests' server side.
 */
class MemoriesClientTest {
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

    private fun client() = MemoriesClient(server.url("/apps/memories").toString(), "TOK")

    @Test
    fun listAlbumParsesDaysAndPhotos() {
        runBlocking {
            server.enqueue(
                MockResponse().setBody("""[{"dayid":5,"count":2},{"dayid":3,"count":1}]"""),
            )
            server.enqueue(
                MockResponse().setBody(
                    """[{"fileid":10,"basename":"a.jpg","size":100},""" +
                        """{"fileid":7,"basename":"b.jpg","size":200},""" +
                        """{"fileid":9,"basename":"c.jpg","size":null}]""",
                ),
            )
            val files = client().listAlbum()
            assertEquals(listOf(7L, 9L, 10L), files.map { it.fileid }.sorted())
            assertEquals("a.jpg", files.first { it.fileid == 10L }.name)
            assertEquals(200L, files.first { it.fileid == 7L }.size)
            // A null size means "always re-download" → 0.
            assertEquals(0L, files.first { it.fileid == 9L }.size)

            // Two requests: the day listing, then the batched photos ("3,5").
            val r1 = server.takeRequest()
            val r2 = server.takeRequest()
            assertTrue(r1.path!!.contains("api/days?nopreload=1"))
            assertTrue(r2.path!!.contains("api/days/3,5"))
            // Every request carries the share params + the API header.
            assertEquals("TOK", r1.requestUrl?.queryParameter("token"))
            assertEquals("TOK", r1.requestUrl?.queryParameter("albums"))
            assertEquals("true", r1.getHeader("OCS-APIRequest"))
            assertTrue(r1.getHeader("User-Agent")?.startsWith("nextcloud-album-sync/") == true)
        }
    }

    @Test
    fun listAlbumAcceptsStringIdsAndSizes() {
        runBlocking {
            // Some PHP/Nextcloud configs serialize big integers as strings.
            server.enqueue(MockResponse().setBody("""[{"dayid":"5","count":1}]"""))
            server.enqueue(
                MockResponse().setBody("""[{"fileid":"42","basename":"x.jpg","size":"1234"}]"""),
            )
            val files = client().listAlbum()
            assertEquals(1, files.size)
            assertEquals(42L, files[0].fileid)
            assertEquals(1234L, files[0].size)
            assertEquals("x.jpg", files[0].name)
        }
    }

    @Test
    fun downloadToStreamsBytes() {
        runBlocking {
            val text = "Hello Memories album! ".repeat(200)
            server.enqueue(MockResponse().setBody(text))
            val out = ByteArrayOutputStream()
            var total = 0L
            val written = client().downloadTo(
                RemoteFile(1, "a.txt", text.length.toLong()),
                out,
            ) { total += it }
            assertEquals(text.length.toLong(), written)
            assertArrayEquals(text.toByteArray(), out.toByteArray())
            assertEquals(text.length.toLong(), total)
            val req = server.takeRequest()
            assertTrue(req.path!!.contains("api/stream/1"))
            assertEquals("TOK", req.requestUrl?.queryParameter("token"))
        }
    }

    @Test
    fun httpErrorMaps() {
        runBlocking {
            server.enqueue(MockResponse().setResponseCode(412).setBody("CSRF check failed"))
            try {
                client().listAlbum()
                fail("expected an HTTP error")
            } catch (e: MemoriesError.Http) {
                assertEquals(412, e.status)
                assertTrue(e.message!!.contains("412"))
            }
        }
    }

    @Test
    fun photosWithoutNameAreSkipped() {
        runBlocking {
            server.enqueue(MockResponse().setBody("""[{"dayid":1,"count":2}]"""))
            server.enqueue(
                MockResponse().setBody(
                    """[{"fileid":1,"basename":"ok.jpg","size":5},""" +
                        """{"fileid":2,"size":9}]""",
                ),
            )
            val files = client().listAlbum()
            assertEquals(1, files.size)
            assertEquals("ok.jpg", files[0].name)
        }
    }
}
