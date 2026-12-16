package com.ruddo.nextcloudalbumsync;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.provider.DocumentsContract;

import org.json.JSONArray;
import org.json.JSONObject;

import java.io.OutputStream;
import java.util.HashMap;
import java.util.Map;

/**
 * Java helper layer for the Rust side (called over JNI): wraps the Android
 * Storage Access Framework operations the sync needs on the tree the user
 * picked, plus the tree-picker plumbing. The app holds no storage
 * permission at all — the picker grant (a persistable URI permission) is
 * what authorizes every access.
 *
 * Compiled by scripts/build-android.sh (ECJ -> d8 -> classes.dex) and
 * driven from Rust through the jni crate (src/storage/saf.rs).
 */
public final class Safer {
    private static final String PREFS = "saf";
    private static final String KEY_TREE = "tree_uri";
    private static final String DIR_MIME = "vnd.android.document/directory";

    private static Context ctx;
    private static Uri tree;
    /** Open output streams, keyed by document URI (the "handle" Rust holds). */
    private static final Map<String, OutputStream> streams = new HashMap<>();

    private Safer() {}

    /**
     * Called at app start (and before {@link #setTree}): caches the
     * application context and loads the persisted tree URI.
     */
    public static synchronized void init(Context context) {
        ctx = context.getApplicationContext();
        String saved = savedTree();
        tree = saved != null ? Uri.parse(saved) : null;
    }

    /** Launches the transparent picker activity (the system SAF folder picker). */
    public static void launchPicker(Activity activity) {
        activity.startActivity(new Intent(activity, PickerActivity.class));
    }

    /** The persisted tree URI ("" when nothing was picked yet). */
    public static String savedTree() {
        if (ctx == null) return "";
        String saved = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .getString(KEY_TREE, null);
        return saved != null ? saved : "";
    }

    /**
     * Records a newly picked tree. The persistable permission was already
     * taken by {@link PickerActivity}; this persists the URI and adopts it.
     */
    public static synchronized void setTree(String uriStr) {
        tree = Uri.parse(uriStr);
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
                .putString(KEY_TREE, uriStr).apply();
    }

    /** True when a tree is set and still accessible (the grant is held). */
    public static boolean savedTreeAccessible() {
        Uri t = tree;
        if (t == null || ctx == null) return false;
        try {
            Cursor c = ctx.getContentResolver().query(
                    DocumentsContract.buildChildDocumentsUriUsingTree(
                            t, DocumentsContract.getTreeDocumentId(t)),
                    new String[] { DocumentsContract.Document.COLUMN_DOCUMENT_ID },
                    null, null, null);
            if (c != null) c.close();
            return true;
        } catch (Exception e) {
            return false;
        }
    }

    /** Friendly name of the picked folder (its display name). */
    public static String treeName() {
        Uri t = tree;
        if (t == null || ctx == null) return "";
        try {
            String docId = DocumentsContract.getTreeDocumentId(t);
            Uri root = DocumentsContract.buildDocumentUriUsingTree(t, docId);
            Cursor c = ctx.getContentResolver().query(
                    root,
                    new String[] { DocumentsContract.Document.COLUMN_DISPLAY_NAME },
                    null, null, null);
            if (c != null) {
                try {
                    if (c.moveToFirst()) {
                        int i = c.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME);
                        if (i >= 0 && !c.isNull(i)) return c.getString(i);
                    }
                } finally {
                    c.close();
                }
            }
        } catch (Exception ignored) {
            // fall through to the document id
        }
        try {
            return Uri.decode(DocumentsContract.getTreeDocumentId(t));
        } catch (Exception e) {
            return t.toString();
        }
    }

    private static Uri requireTree() {
        if (tree == null) throw new IllegalStateException("no folder selected");
        return tree;
    }

    /** Finds a direct child's document URI by display name, or null. */
    private static Uri findChild(Uri parent, String name) {
        Cursor c = ctx.getContentResolver().query(
                DocumentsContract.buildChildDocumentsUriUsingTree(
                        parent, DocumentsContract.getTreeDocumentId(parent)),
                new String[] {
                        DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                        DocumentsContract.Document.COLUMN_DISPLAY_NAME },
                null, null, null);
        if (c == null) return null;
        try {
            int idCol = c.getColumnIndex(DocumentsContract.Document.COLUMN_DOCUMENT_ID);
            int nameCol = c.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME);
            while (c.moveToNext()) {
                if (nameCol >= 0 && name.equals(c.getString(nameCol))) {
                    return DocumentsContract.buildDocumentUriUsingTree(parent, c.getString(idCol));
                }
            }
        } finally {
            c.close();
        }
        return null;
    }

    /**
     * Children as JSON: [{"name":…,"size":…}, …] — files only (no
     * directories; the album is flat, and no `.part` temp files of our
     * own aborted runs).
     */
    public static String list() {
        Uri t = requireTree();
        JSONArray arr = new JSONArray();
        try {
            Cursor c = ctx.getContentResolver().query(
                    DocumentsContract.buildChildDocumentsUriUsingTree(
                            t, DocumentsContract.getTreeDocumentId(t)),
                    new String[] {
                            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                            DocumentsContract.Document.COLUMN_SIZE,
                            DocumentsContract.Document.COLUMN_MIME_TYPE },
                    null, null, null);
            if (c == null) return arr.toString();
            try {
                int nameCol = c.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME);
                int sizeCol = c.getColumnIndex(DocumentsContract.Document.COLUMN_SIZE);
                int mimeCol = c.getColumnIndex(DocumentsContract.Document.COLUMN_MIME_TYPE);
                while (c.moveToNext()) {
                    String mime = mimeCol >= 0 ? c.getString(mimeCol) : null;
                    if (DIR_MIME.equals(mime)) continue;
                    String name = nameCol >= 0 ? c.getString(nameCol) : null;
                    if (name == null) continue;
                    if (name.startsWith(".") && name.endsWith(".part")) continue;
                    long size = sizeCol >= 0 ? c.getLong(sizeCol) : 0L;
                    JSONObject o = new JSONObject();
                    o.put("name", name);
                    o.put("size", size);
                    arr.put(o);
                }
            } finally {
                c.close();
            }
        } catch (Exception e) {
            throw new RuntimeException("list failed: " + e, e);
        }
        return arr.toString();
    }

    /**
     * Creates `name` (replacing an existing file, so the provider cannot
     * auto-suffix it) and opens its output stream. Returns the document
     * URI — the handle the Rust side passes to write/close.
     */
    public static synchronized String create(String name) {
        Uri t = requireTree();
        try {
            Uri existing = findChild(t, name);
            if (existing != null) {
                OutputStream old = streams.remove(existing.toString());
                if (old != null) {
                    try {
                        old.close();
                    } catch (Exception ignored) {
                    }
                }
                ctx.getContentResolver().delete(existing, null, null);
            }
            Uri doc = DocumentsContract.createDocument(
                    ctx.getContentResolver(), t, "application/octet-stream", name);
            if (doc == null) throw new IllegalStateException("createDocument returned null");
            OutputStream out = ctx.getContentResolver().openOutputStream(doc);
            if (out == null) throw new IllegalStateException("openOutputStream returned null");
            streams.put(doc.toString(), out);
            return doc.toString();
        } catch (Exception e) {
            throw new RuntimeException("create failed: " + e, e);
        }
    }

    /** Writes into the open stream for `uriStr`. */
    public static synchronized void write(String uriStr, byte[] data) {
        OutputStream out = streams.get(uriStr);
        if (out == null) throw new IllegalStateException("no open stream for " + uriStr);
        try {
            out.write(data);
        } catch (Exception e) {
            throw new RuntimeException("write failed: " + e, e);
        }
    }

    /** Flushes and closes the stream for `uriStr` (idempotent). */
    public static synchronized void close(String uriStr) {
        OutputStream out = streams.remove(uriStr);
        if (out == null) return;
        try {
            out.flush();
            out.close();
        } catch (Exception e) {
            // Best effort: the temp-file guard removes the document.
        }
    }

    /** Renames `from` to `to` (display names), replacing an existing `to`. */
    public static synchronized void rename(String from, String to) {
        Uri t = requireTree();
        try {
            Uri fromUri = findChild(t, from);
            if (fromUri == null) throw new IllegalStateException("file not found: " + from);
            Uri toUri = findChild(t, to);
            if (toUri != null) {
                ctx.getContentResolver().delete(toUri, null, null);
            }
            DocumentsContract.renameDocument(ctx.getContentResolver(), fromUri, to);
        } catch (Exception e) {
            throw new RuntimeException("rename failed: " + e, e);
        }
    }

    /**
     * Deletes the file `name` (a no-op when missing); closes a still-open
     * stream for it first.
     */
    public static synchronized void remove(String name) {
        Uri t = tree;
        if (t == null) return;
        try {
            Uri doc = findChild(t, name);
            if (doc == null) return;
            OutputStream out = streams.remove(doc.toString());
            if (out != null) {
                try {
                    out.close();
                } catch (Exception ignored) {
                }
            }
            ctx.getContentResolver().delete(doc, null, null);
        } catch (Exception e) {
            throw new RuntimeException("remove failed: " + e, e);
        }
    }
}