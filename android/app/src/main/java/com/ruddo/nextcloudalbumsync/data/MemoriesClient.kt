package com.ruddo.nextcloudalbumsync.data

import com.google.gson.JsonElement
import com.google.gson.JsonNull
import com.google.gson.JsonParser
import com.ruddo.nextcloudalbumsync.BuildConfig
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.OutputStream
import java.net.SocketTimeoutException
import java.util.concurrent.TimeUnit

/** App version reported in the User-Agent header (from BuildConfig,
 *  which Gradle fills from the -PappVersion property derived from
 *  Cargo.toml — the single source of truth). */
val APP_VERSION = BuildConfig.VERSION_NAME

/** Time to wait for *any* data on a request before giving up (seconds). */
const val IDLE_TIMEOUT_SECS = 30L

/** How many day IDs are requested per `/api/days/<ids>` call. */
const val DAY_BATCH_SIZE = 20

/** Errors that can happen while talking to the Memories API. */
sealed class MemoriesError(message: String) : Exception(message) {
    class Http(val status: Int, url: String) : MemoriesError(
        if (status == 412)
            "server returned HTTP 412 (CSRF check failed) for $url — the request was not accepted as an API call"
        else "server returned HTTP $status for $url",
    )

    class Network(msg: String) : MemoriesError("network error: $msg")

    class Json(msg: String) : MemoriesError("unexpected server response: $msg")

    class Timeout(val secs: Long) : MemoriesError("timed out after ${secs}s without receiving data")

    /** The target volume is too full for this file (the low-space guard). */
    class LowSpace : MemoriesError("Low on disk space")
}

/**
 * Client for one shared Memories album. Ported from the Rust `client`
 * module: the `OCS-APIRequest` header (Nextcloud answers API calls without
 * it with 412 CSRF check failed), the no-data idle timeout, and the
 * day-batched listing. Android's system CA store is used by default (the
 * Rust manual-root-loading dance is unnecessary here).
 */
class MemoriesClient(baseUrl: String, private val token: String) {
    private val base: String = baseUrl.trimEnd('/')

    private val http: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(IDLE_TIMEOUT_SECS, TimeUnit.SECONDS)
        // No-data idle timeout: a request that sees no bytes for this long is
        // abandoned (matches the Rust client's per-read idle timeout).
        .readTimeout(IDLE_TIMEOUT_SECS, TimeUnit.SECONDS)
        .addInterceptor { chain ->
            chain.proceed(
                chain.request().newBuilder()
                    .header("OCS-APIRequest", "true")
                    .header("User-Agent", "nextcloud-album-sync/$APP_VERSION")
                    .build(),
            )
        }
        .build()

    private fun urlWithParams(path: String): String {
        val sep = if (path.contains('?')) '&' else '?'
        return "$base/$path${sep}token=$token&albums=$token"
    }

    private suspend fun getJson(path: String): JsonElement = withContext(Dispatchers.IO) {
        val url = urlWithParams(path)
        val request = Request.Builder().url(url).get().build()
        try {
            http.newCall(request).execute().use { resp ->
                if (!resp.isSuccessful) throw MemoriesError.Http(resp.code, url)
                val body = resp.body?.string() ?: throw MemoriesError.Network("empty body")
                try {
                    JsonParser.parseString(body)
                } catch (e: Exception) {
                    throw MemoriesError.Json("${e.message} in $url")
                }
            }
        } catch (e: MemoriesError) {
            throw e
        } catch (e: SocketTimeoutException) {
            throw MemoriesError.Timeout(IDLE_TIMEOUT_SECS)
        } catch (e: Exception) {
            throw MemoriesError.Network(e.message ?: "network error")
        }
    }

    /**
     * Lists every file of the shared album (name + size). Listing failures
     * are fatal for a sync run: they throw and the caller must abort.
     */
    suspend fun listAlbum(): List<RemoteFile> = withContext(Dispatchers.IO) {
        // 1. All days that contain album photos.
        val daysEl = getJson("api/days?nopreload=1")
        val dayIds = ArrayList<Long>()
        if (daysEl.isJsonArray) {
            for (d in daysEl.asJsonArray) {
                if (!d.isJsonObject) continue
                jsonLong(d.asJsonObject.get("dayid"))?.let { dayIds.add(it) }
            }
        }
        // 2. Photos per day (batched: /api/days/<id1,id2,...>).
        val files = ArrayList<RemoteFile>()
        dayIds.distinct().sorted().chunked(DAY_BATCH_SIZE).forEach { chunk ->
            val ids = chunk.joinToString(",")
            val photosEl = getJson("api/days/$ids")
            if (photosEl.isJsonArray) {
                for (p in photosEl.asJsonArray) {
                    if (!p.isJsonObject) continue
                    val o = p.asJsonObject
                    val nameEl = o.get("basename")
                    // A photo without a name is useless for syncing; skip it.
                    if (nameEl == null || nameEl.isJsonNull) continue
                    val fileid = jsonLong(o.get("fileid")) ?: continue
                    val size = jsonLong(o.get("size")) ?: 0L
                    files.add(RemoteFile(fileid, nameEl.asString, size))
                }
            }
        }
        // Defensive: the same file ID must only appear once.
        files.sortedBy { it.fileid }.distinctBy { it.fileid }
    }

    /**
     * Streams the original bytes of [file] into [out], calling [onBytes]
     * after every chunk written, and returns the number of bytes written.
     * Always starts at byte 0 (no resume). Aborts when the calling coroutine
     * is cancelled; a request that sees no data for [IDLE_TIMEOUT_SECS]
     * times out.
     */
    suspend fun downloadTo(
        file: RemoteFile,
        out: OutputStream,
        onBytes: (Long) -> Unit,
    ): Long = withContext(Dispatchers.IO) {
        val url = urlWithParams("api/stream/${file.fileid}")
        val call = http.newCall(Request.Builder().url(url).get().build())
        // Cancelling the OkHttp call when the coroutine ends makes a blocked
        // read() return promptly (the Rust watch-channel wake equivalent).
        currentCoroutineContext()[Job]?.invokeOnCompletion { call.cancel() }
        try {
            val resp = call.execute()
            try {
                if (!resp.isSuccessful) throw MemoriesError.Http(resp.code, url)
                val body = resp.body ?: throw MemoriesError.Network("empty body")
                var written = 0L
                body.byteStream().use { input ->
                    val buf = ByteArray(64 * 1024)
                    while (currentCoroutineContext().isActive) {
                        val n = input.read(buf)
                        if (n < 0) break
                        if (n > 0) {
                            out.write(buf, 0, n)
                            written += n
                            onBytes(n.toLong())
                        }
                    }
                }
                written
            } finally {
                resp.close()
            }
        } catch (e: MemoriesError) {
            throw e
        } catch (e: Exception) {
            when {
                // The coroutine was cancelled while the read was blocked:
                // signal plain cancellation so structured concurrency
                // unwinds the whole run (the Rust `Cancelled` variant).
                currentCoroutineContext()[Job]?.isCancelled == true ->
                    throw CancellationException("download cancelled", e)
                e is SocketTimeoutException -> throw MemoriesError.Timeout(IDLE_TIMEOUT_SECS)
                else -> throw MemoriesError.Network(e.message ?: "network error")
            }
        }
    }

    /** Accepts both JSON numbers and JSON strings for integer-ish fields. */
    private fun jsonLong(el: JsonElement?): Long? {
        if (el == null || el is JsonNull || !el.isJsonPrimitive) return null
        val prim = el.asJsonPrimitive
        return when {
            prim.isNumber -> prim.asLong
            prim.isString -> prim.asString.trim().toLongOrNull()
            else -> null
        }
    }
}
