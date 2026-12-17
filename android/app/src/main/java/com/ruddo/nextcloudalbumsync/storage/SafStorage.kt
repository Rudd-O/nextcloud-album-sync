package com.ruddo.nextcloudalbumsync.storage

import android.content.Context
import android.net.Uri
import android.os.Environment
import android.os.StatFs
import android.provider.DocumentsContract
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.io.OutputStream

/**
 * Sync target rooted at the folder the user picked through the system
 * Storage Access Framework picker ([android.provider.DocumentsContract] +
 * [android.content.ContentResolver]).
 *
 * The app holds no storage permission at all — the picker grant (a
 * persistable URI permission, taken by the Activity and persisted by
 * [TreeStore]) is what authorizes every access. Ported from the Java
 * `Safer` helper of the previous Rust/JNI design; because this runs as
 * native Kotlin there is no JNI layer and no stream-handle table:
 * [create] returns a real [java.io.OutputStream] the engine writes into.
 */
class SafStorage(private val context: Context, private val treeUri: Uri) : TargetStorage {
    private val resolver = context.applicationContext.contentResolver

    override suspend fun describe(): String =
        withContext(Dispatchers.IO) { treeName() }

    override suspend fun validate(): String? = withContext(Dispatchers.IO) {
        try {
            // A readable child listing proves the tree + grant are alive.
            resolver.query(childUri(), arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID),
                null, null, null)?.close()
            null
        } catch (e: Exception) {
            "the selected folder is no longer accessible — pick it again"
        }
    }

    override suspend fun listFiles(): Map<String, Long> = withContext(Dispatchers.IO) {
        val out = HashMap<String, Long>()
        try {
            resolver.query(
                childUri(),
                arrayOf(
                    DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                    DocumentsContract.Document.COLUMN_SIZE,
                    DocumentsContract.Document.COLUMN_MIME_TYPE,
                ),
                null, null, null,
            )?.use { c ->
                val nameCol = c.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
                val sizeCol = c.getColumnIndex(DocumentsContract.Document.COLUMN_SIZE)
                val mimeCol = c.getColumnIndex(DocumentsContract.Document.COLUMN_MIME_TYPE)
                while (c.moveToNext()) {
                    val mime = if (mimeCol >= 0) c.getString(mimeCol) else null
                    if (DIR_MIME == mime) continue
                    val rawName = if (nameCol >= 0) c.getString(nameCol) else null
                    if (rawName == null) continue
                    // Skip the temp files of our own aborted runs.
                    if (rawName.startsWith(".") && rawName.endsWith(".part")) continue
                    out[rawName] = if (sizeCol >= 0) c.getLong(sizeCol) else 0L
                }
            }
        } catch (e: Exception) {
            throw StorageException("cannot list the selected folder: ${e.message}", e)
        }
        out
    }

    override suspend fun create(name: String): OutputStream = withContext(Dispatchers.IO) {
        try {
            // Replace an existing file so the provider cannot auto-suffix it.
            findChild(name)?.let { resolver.delete(it, null, null) }
            // createDocument wants the parent's DOCUMENT uri (the provider
            // resolves EXTRA_URI through getDocumentId, which rejects tree
            // uris) — build it from the tree root.
            val parentDoc = DocumentsContract.buildDocumentUriUsingTree(
                treeUri, DocumentsContract.getTreeDocumentId(treeUri),
            )
            val doc = DocumentsContract.createDocument(
                resolver, parentDoc, "application/octet-stream", name,
            ) ?: throw StorageException("createDocument returned null")
            resolver.openOutputStream(doc)
                ?: throw StorageException("openOutputStream returned null")
        } catch (e: StorageException) {
            throw e
        } catch (e: Exception) {
            throw StorageException("cannot create $name: ${e.message}", e)
        }
    }

    override suspend fun rename(from: String, to: String) {
        withContext(Dispatchers.IO) {
            try {
                val fromUri = findChild(from)
                    ?: throw StorageException("file not found: $from")
                findChild(to)?.let { resolver.delete(it, null, null) }
                DocumentsContract.renameDocument(resolver, fromUri, to)
            } catch (e: StorageException) {
                throw e
            } catch (e: Exception) {
                throw StorageException("rename failed: ${e.message}", e)
            }
        }
    }

    override suspend fun remove(name: String) {
        withContext(Dispatchers.IO) {
            try {
                val doc = findChild(name) ?: return@withContext // missing = no-op
                resolver.delete(doc, null, null)
            } catch (e: Exception) {
                throw StorageException("remove failed: ${e.message}", e)
            }
        }
    }

    @Suppress("DEPRECATION") // getExternalStorageDirectory is still the
    // canonical /storage/emulated/0; StatFs needs a real path anyway.
    override fun freeSpace(): Long? {
        // StatFs needs a real path: derive it from the tree's document id
        // for the filesystem-backed providers (shared storage and the
        // media provider).  Anything else reports null and the engine
        // skips its low-space guard for the run.
        val docId = DocumentsContract.getTreeDocumentId(treeUri) ?: return null
        val volume = docId.substringBefore(':', "")
        val relative = docId.substringAfter(':', "")
        val base = when (volume) {
            "primary", "root" -> Environment.getExternalStorageDirectory()
            else -> File("/storage/$volume").takeIf { it.isDirectory } ?: return null
        }
        val dir = if (relative.isEmpty()) base else File(base, relative)
        if (!dir.isDirectory) return null
        return StatFs(dir.path).availableBytes
    }

    /** Children-document URI of the tree root. */
    private fun childUri(): Uri = DocumentsContract.buildChildDocumentsUriUsingTree(
        treeUri, DocumentsContract.getTreeDocumentId(treeUri),
    )

    /** Finds a direct child's document URI by display name, or null. */
    private fun findChild(name: String): Uri? {
        resolver.query(
            childUri(),
            arrayOf(
                DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            ),
            null, null, null,
        )?.use { c ->
            val idCol = c.getColumnIndex(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
            val nameCol = c.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
            while (c.moveToNext()) {
                if (nameCol >= 0 && name == c.getString(nameCol)) {
                    return DocumentsContract.buildDocumentUriUsingTree(treeUri, c.getString(idCol))
                }
            }
        }
        return null
    }

    /** Friendly name of the picked folder (its display name). */
    private fun treeName(): String {
        try {
            val root = DocumentsContract.buildDocumentUriUsingTree(
                treeUri, DocumentsContract.getTreeDocumentId(treeUri),
            )
            resolver.query(
                root, arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME),
                null, null, null,
            )?.use { c ->
                if (c.moveToFirst()) {
                    val i = c.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
                    if (i >= 0 && !c.isNull(i)) return c.getString(i)
                }
            }
        } catch (e: Exception) {
            // fall through to the document id
        }
        return try {
            Uri.decode(DocumentsContract.getTreeDocumentId(treeUri))
        } catch (e: Exception) {
            treeUri.toString()
        }
    }

    private companion object {
        const val DIR_MIME = "vnd.android.document/directory"
    }
}