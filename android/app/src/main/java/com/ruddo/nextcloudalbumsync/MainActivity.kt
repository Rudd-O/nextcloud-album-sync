package com.ruddo.nextcloudalbumsync

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import com.ruddo.nextcloudalbumsync.ui.NextcloudAlbumSyncTheme
import com.ruddo.nextcloudalbumsync.ui.SyncScreen
import com.ruddo.nextcloudalbumsync.ui.SyncViewModel

/**
 * The app's single activity: hosts the Compose sync screen and the system
 * SAF folder picker. The picker grant is taken as a persistable URI
 * permission and the tree URI persisted, so the app needs no storage
 * permission at all.
 */
class MainActivity : ComponentActivity() {
    private val viewModel: SyncViewModel by viewModels()

    /** The system Storage Access Framework folder picker. */
    private val pickFolder = registerForActivityResult(
        ActivityResultContracts.OpenDocumentTree(),
    ) { uri ->
        if (uri != null) {
            // Keep the grant across restarts (read + write for the tree).
            contentResolver.takePersistableUriPermission(
                uri,
                Intent.FLAG_GRANT_READ_URI_PERMISSION or
                    Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
            )
            // The ViewModel persists the URI (off the main thread) and
            // adopts the folder.
            viewModel.onFolderPicked(uri)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            NextcloudAlbumSyncTheme {
                val state by viewModel.state.collectAsState()
                SyncScreen(
                    state = state,
                    onShareChange = viewModel::onShareInputChange,
                    onChooseFolder = { pickFolder.launch(null) },
                    onSync = viewModel::startSync,
                    onCancel = viewModel::cancel,
                )
            }
        }
    }
}