package com.ruddo.nextcloudalbumsync.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.ruddo.nextcloudalbumsync.sync.Phase
import com.ruddo.nextcloudalbumsync.sync.ProgressSnapshot

/**
 * The single sync screen (Material Design 3): share link, destination
 * folder, run controls, live progress and the error log.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SyncScreen(
    state: UiState,
    onShareChange: (String) -> Unit,
    onChooseFolder: () -> Unit,
    onSync: () -> Unit,
    onCancel: () -> Unit,
) {
    Scaffold(
        topBar = { CenterAlignedTopAppBar(title = { Text("Album Sync") }) },
    ) { innerPadding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
                .verticalScroll(rememberScrollState())
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            // ---- Source ----
            Text("Source", style = MaterialTheme.typography.titleSmall)
            OutlinedTextField(
                value = state.shareInput,
                onValueChange = onShareChange,
                label = { Text("Memories album share link") },
                placeholder = { Text("https://cloud.example.com/apps/memories/a/…") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
                isError = state.linkError != null,
                supportingText = state.linkError?.let { err ->
                    { Text(err, color = MaterialTheme.colorScheme.error) }
                },
            )

            // ---- Destination ----
            Text("Destination", style = MaterialTheme.typography.titleSmall)
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Column(Modifier.weight(1f)) {
                    Text(
                        state.folderName ?: "No folder selected",
                        style = MaterialTheme.typography.bodyMedium,
                        color = if (state.folderName == null) {
                            MaterialTheme.colorScheme.onSurfaceVariant
                        } else {
                            MaterialTheme.colorScheme.onSurface
                        },
                    )
                    state.folderError?.let {
                        Text(
                            it,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                }
                Button(onClick = onChooseFolder, enabled = !state.busy) {
                    Text(if (state.folderName == null) "Choose" else "Change")
                }
            }

            // ---- Run controls ----
            val canSync =
                !state.busy && state.shareInput.isNotBlank() && state.folderName != null
            Button(
                onClick = onSync,
                enabled = canSync,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(if (state.busy) "Synchronizing…" else "Synchronize")
            }
            if (state.busy) {
                OutlinedButton(
                    onClick = onCancel,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text("Cancel")
                }
                Text(
                    "Do not exit the app while synchronizing — exiting " +
                        "interrupts the transfer.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                hintFor(state)?.let {
                    Text(
                        it,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }

            // ---- Progress + status ----
            state.progress?.let { snap ->
                HorizontalDivider()
                ProgressSection(state, snap)
            }

            // ---- Error log ----
            if (state.errors.isNotEmpty()) {
                Text(
                    "Errors (${state.errors.size})",
                    style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.error,
                )
                // Bounded, scrollable list: every error stays reachable
                // (the desktop shows the same in its scrollable box).
                Column(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(max = 220.dp)
                        .verticalScroll(rememberScrollState()),
                ) {
                    state.errors.forEach {
                        Text("• $it", style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }
    }
}

@Composable
private fun ProgressSection(state: UiState, snap: ProgressSnapshot) {
    val total = snap.totalBytes
    val live = snap.doneBytes + snap.inflightBytes
    // Progress fraction: bytes when the server reported sizes, else file
    // counts (the desktop fallback); an empty album counts as done.
    val fraction = when {
        total > 0 -> live.toFloat() / total
        snap.totalFiles > 0 -> snap.doneFiles.toFloat() / snap.totalFiles
        else -> 1f
    }
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (snap.phase != Phase.Listing) {
            LinearProgressIndicator(
                progress = { fraction.coerceIn(0f, 1f) },
                modifier = Modifier.fillMaxWidth(),
            )
        } else {
            // Indeterminate while listing.
            LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
        }
        val body = MaterialTheme.typography.bodyMedium
        if (snap.phase == Phase.Listing) {
            Text("Listing album files…", style = body)
        } else {
            Text("${snap.doneFiles} of ${snap.totalFiles} files", style = body)
            Text("${Format.bytes(live)} of ${Format.bytes(total)}", style = body)
        }
        if (state.busy) {
            val rateEta = buildString {
                append("${Format.bytes(state.rateBps.toLong())}/s")
                state.etaSeconds?.let { append(" · ${Format.duration(it)} left") }
            }
            Text(rateEta, style = body, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        when (snap.phase) {
            Phase.Finished -> {
                val o = state.outcome
                val synced = o?.downloadedFiles ?: 0L
                val errCount = snap.errors.size
                val text = when {
                    synced > 0 && errCount == 0 ->
                        "Synced $synced file(s) · ${Format.bytes(o?.downloadedBytes ?: 0L)}"
                    synced > 0 ->
                        "Synced $synced file(s) · $errCount error(s) — see the log below"
                    errCount > 0 -> "Finished with $errCount error(s) — see the log below"
                    else -> "Album is up to date"
                }
                Text(text, style = body, color = MaterialTheme.colorScheme.primary)
            }
            Phase.Failed -> Text(
                "Sync failed — see errors above",
                style = body,
                color = MaterialTheme.colorScheme.error,
            )
            Phase.Cancelled -> Text(
                "Cancelled",
                style = body,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            else -> {}
        }
    }
}

/** Why [SyncScreen]'s Synchronize button is disabled, or null. */
private fun hintFor(state: UiState): String? = when {
    state.shareInput.isBlank() && state.folderName == null ->
        "Paste the album's share link and choose a folder."
    state.shareInput.isBlank() -> "Paste the album's share link."
    state.folderName == null -> "Choose a folder to sync into."
    else -> null
}