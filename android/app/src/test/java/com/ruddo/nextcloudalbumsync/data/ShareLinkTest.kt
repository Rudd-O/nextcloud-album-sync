package com.ruddo.nextcloudalbumsync.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Ported from the Rust `memories::link` test suite. */
class ShareLinkTest {
    private fun ok(input: String): ShareLink {
        val r = parseShareLink(input)
        return r.getOrNull() ?: error("expected success for '$input', got ${r.exceptionOrNull()}")
    }

    @Test
    fun standardLink() {
        val l = ok("https://cloud.example.com/apps/memories/a/AbCdEf123")
        assertEquals("https://cloud.example.com/apps/memories", l.baseUrl)
        assertEquals("AbCdEf123", l.token)
    }

    @Test
    fun subdirectoryInstallWithIndexPhp() {
        val l = ok("https://cloud.example.com/nextcloud/index.php/apps/memories/a/Tok9")
        assertEquals("https://cloud.example.com/nextcloud/index.php/apps/memories", l.baseUrl)
        assertEquals("Tok9", l.token)
    }

    @Test
    fun portAndTrailingSlash() {
        val l = ok("http://192.168.1.20:8080/apps/memories/a/xyz/")
        assertEquals("http://192.168.1.20:8080/apps/memories", l.baseUrl)
        assertEquals("xyz", l.token)
    }

    @Test
    fun queryStringAfterTokenIsIgnored() {
        assertEquals("tok123", ok("https://host.tld/apps/memories/a/tok123?foo=bar").token)
    }

    @Test
    fun whitespaceTrimmed() {
        assertEquals("tok", ok("  https://host.tld/apps/memories/a/tok  ").token)
    }

    @Test
    fun missingSchemeGetsHttps() {
        val l = ok("cloud.example.com/apps/memories/a/tok")
        assertEquals("https://cloud.example.com/apps/memories", l.baseUrl)
        assertEquals("tok", l.token)
    }

    @Test
    fun emptyInput() {
        assertTrue(parseShareLink("   ").exceptionOrNull() is LinkError.Empty)
    }

    @Test
    fun notAMemoriesLink() {
        assertTrue(
            parseShareLink("https://example.com/some/page").exceptionOrNull()
                is LinkError.NotAnAlbumShare,
        )
    }

    @Test
    fun filesPublicLinkRejectedWithHint() {
        assertTrue(
            parseShareLink("https://example.com/s/AbCdEf123").exceptionOrNull()
                is LinkError.FilesShareInstead,
        )
    }

    @Test
    fun missingToken() {
        assertTrue(
            parseShareLink("https://example.com/apps/memories/a/").exceptionOrNull()
                is LinkError.MissingToken,
        )
        assertTrue(
            parseShareLink("https://example.com/apps/memories/a").exceptionOrNull()
                is LinkError.NotAnAlbumShare,
        )
    }

    @Test
    fun nonHttpSchemeRejected() {
        assertTrue(
            parseShareLink("ftp://example.com/apps/memories/a/tok").exceptionOrNull()
                is LinkError.NotHttp,
        )
    }
}
