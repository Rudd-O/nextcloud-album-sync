package com.ruddo.nextcloudalbumsync.sync

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Ported from the Rust `sanitize` test suite. Non-BMP characters are written
 * as surrogate pairs (Kotlin has no `\u{...}` escape); `\uXXXX` for BMP.
 * 📷 = D83D DCF7, 🏖 = D83C DFD6 (+ FE0F variation selector),
 * Фотка = 0424 043E 0442 043A 0430.
 */
class SanitizeTest {
    @Test
    fun plainNameUnchanged() {
        assertEquals("IMG_1234.JPG", Sanitize.sanitizeFileName("IMG_1234.JPG"))
        assertEquals("holiday photo.jpg", Sanitize.sanitizeFileName("holiday photo.jpg"))
    }

    @Test
    fun windowsForbiddenCharsReplaced() {
        assertEquals(
            "a_b_c_d_e_f_g_h_i_j.jpg",
            Sanitize.sanitizeFileName("a<b>c:d\"e/f\\g|h?i*j.jpg"),
        )
    }

    @Test
    fun controlCharactersReplaced() {
        assertEquals("be__fore.jpg", Sanitize.sanitizeFileName("be\u0000\u001Ffore.jpg"))
        assertEquals("tab_here.jpg", Sanitize.sanitizeFileName("tab\there.jpg"))
    }

    @Test
    fun pathSeparatorsAreReplaced() {
        assertEquals(".._.._etc_passwd", Sanitize.sanitizeFileName("../../etc/passwd"))
        assertEquals("a_b_c.jpg", Sanitize.sanitizeFileName("a\\b\\c.jpg"))
    }

    @Test
    fun trailingDotsAndSpacesStripped() {
        assertEquals("photo", Sanitize.sanitizeFileName("photo. "))
        assertEquals("photo", Sanitize.sanitizeFileName("photo.."))
        assertEquals("photo", Sanitize.sanitizeFileName("photo. . "))
    }

    @Test
    fun emptyNamesFallback() {
        assertEquals("_", Sanitize.sanitizeFileName(""))
        assertEquals("_", Sanitize.sanitizeFileName("..."))
        assertEquals("_", Sanitize.sanitizeFileName("   "))
        assertEquals("_", Sanitize.sanitizeFileName("/"))
    }

    @Test
    fun reservedNamesPrefixed() {
        assertEquals("_CON", Sanitize.sanitizeFileName("CON"))
        assertEquals("_con.jpg", Sanitize.sanitizeFileName("con.jpg"))
        assertEquals("_NUL.txt", Sanitize.sanitizeFileName("NUL.txt"))
        assertEquals("_com1.mp4", Sanitize.sanitizeFileName("com1.mp4"))
        assertEquals("_lpt9.log", Sanitize.sanitizeFileName("lpt9.log"))
        // Not reserved: only the exact stem counts.
        assertEquals("CONSOLE.jpg", Sanitize.sanitizeFileName("CONSOLE.jpg"))
        assertEquals("myCON.jpg", Sanitize.sanitizeFileName("myCON.jpg"))
        // A leading dot hides the stem, so it is not reserved.
        assertEquals(".hidden", Sanitize.sanitizeFileName(".hidden"))
    }

    @Test
    fun longNamesTruncatedTo255BytesKeepingExtension() {
        val out = Sanitize.sanitizeFileName("${"a".repeat(300)}.jpg")
        assertEquals(255, out.toByteArray(Charsets.UTF_8).size)
        assertTrue(out.endsWith(".jpg"))
        assertTrue(out.startsWith("aaa"))
    }

    @Test
    fun longExtensionOnlyNameTruncated() {
        val out = Sanitize.sanitizeFileName(".${"x".repeat(300)}")
        assertTrue(out.toByteArray(Charsets.UTF_8).size <= 255)
        assertTrue(out.isNotEmpty())
    }

    @Test
    fun truncationDoesNotSplitUtf8() {
        // 100 emoji = 400 bytes; the name must stay valid and <= 255 bytes.
        val out = Sanitize.sanitizeFileName("\uD83D\uDCF7".repeat(100))
        assertTrue(out.toByteArray(Charsets.UTF_8).size <= 255)
        // A dangling high surrogate would mean a code point was split.
        assertTrue(!out.last().isHighSurrogate())
    }

    @Test
    fun truncationDoesNotLeaveTrailingDot() {
        val out = Sanitize.sanitizeFileName("${"a".repeat(300)}.jpg")
        assertTrue(!out.endsWith(".") && !out.endsWith(" "))
    }

    @Test
    fun unicodeNamesPreserved() {
        val beach = " vacation\uD83C\uDFD6\uFE0F.JPG"
        assertEquals(beach, Sanitize.sanitizeFileName(beach))
        val cyr = "\u0424\u043E\u0442\u043A\u0430.png"
        assertEquals(cyr, Sanitize.sanitizeFileName(cyr))
    }

    @Test
    fun sanitizeIsIdempotent() {
        for (raw in listOf("a<b>.jpg", "CON.jpg", "x".repeat(300), "photo. ", "\uD83D\uDCF7.jpg")) {
            val once = Sanitize.sanitizeFileName(raw)
            val twice = Sanitize.sanitizeFileName(once)
            assertEquals(once, twice)
        }
    }
}
