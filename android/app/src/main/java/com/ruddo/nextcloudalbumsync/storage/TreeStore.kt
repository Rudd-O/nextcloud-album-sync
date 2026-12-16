package com.ruddo.nextcloudalbumsync.storage

import android.content.Context
import android.net.Uri

/**
 * Persists the picked tree URI across app restarts (the persistable URI
 * permission itself is held by the system once
 * [android.content.ContentResolver.takePersistableUriPermission] accepted
 * it). Same store as the old Java `Safer` helper: prefs `saf`, key
 * `tree_uri`.
 */
object TreeStore {
    private const val PREFS = "saf"
    private const val KEY_TREE = "tree_uri"

    /** The persisted tree URI, or null when nothing was picked yet. */
    fun saved(context: Context): Uri? {
        val s = context.applicationContext
            .getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .getString(KEY_TREE, null)
        return s?.let { Uri.parse(it) }
    }

    /** Records a newly picked (or re-picked) tree. */
    fun save(context: Context, uri: Uri) {
        context.applicationContext
            .getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_TREE, uri.toString())
            .apply()
    }
}