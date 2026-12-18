package com.ruddo.nextcloudalbumsync.ui

import android.app.Application
import android.net.Uri
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.ruddo.nextcloudalbumsync.data.MemoriesClient
import com.ruddo.nextcloudalbumsync.data.ShareLink
import com.ruddo.nextcloudalbumsync.data.parseShareLink
import com.ruddo.nextcloudalbumsync.storage.SafStorage
import com.ruddo.nextcloudalbumsync.storage.TargetStorage
import com.ruddo.nextcloudalbumsync.storage.TreeStore
import com.ruddo.nextcloudalbumsync.sync.Outcome
import com.ruddo.nextcloudalbumsync.sync.Phase
import com.ruddo.nextcloudalbumsync.sync.ProgressSnapshot
import com.ruddo.nextcloudalbumsync.sync.SyncEngine
import com.ruddo.nextcloudalbumsync.sync.SyncProgress
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** How often the UI samples the (atomic) progress state, in milliseconds. */
const val SAMPLE_MS = 150L

/** Everything the sync screen renders. */
data class UiState(
    val shareInput: String = "",
    val linkError: String? = null,
    /** Display name of the selected folder; null when none is picked. */
    val folderName: String? = null,
    /** Why the selected folder could not be used (pick it again). */
    val folderError: String? = null,
    val busy: Boolean = false,
    val progress: ProgressSnapshot? = null,
    /** Result of the last finished run (null while running / before any). */
    val outcome: Outcome? = null,
    /** Live transfer rate in bytes per second. */
    val rateBps: Double = 0.0,
    /** Estimated seconds until the run completes (null when unknown). */
    val etaSeconds: Long? = null,
    /** Errors of the current/last run (from the progress state). */
    val errors: List<String> = emptyList(),
)

/**
 * Holds the sync screen's state and runs the syncs. The engine mutates a
 * [SyncProgress] off the main thread; a sampler coroutine copies snapshots
 * (plus a transfer rate and ETA computed from them) into the [UiState] the
 * UI observes.
 */
class SyncViewModel(app: Application) : AndroidViewModel(app) {
    private val _state = MutableStateFlow(UiState())
    val state: StateFlow<UiState> = _state.asStateFlow()

    private var storage: TargetStorage? = null
    private var syncJob: Job? = null

    init {
        // Re-adopt the persisted tree URI, if any, and check it still works.
        viewModelScope.launch {
            val uri = withContext(Dispatchers.IO) { TreeStore.saved(getApplication()) }
            uri?.let { adoptFolder(SafStorage(getApplication(), it)) }
        }
    }

    /** Adopts a freshly picked (or restored) folder after validation. */
    private suspend fun adoptFolder(candidate: SafStorage) {
        val error = candidate.validate()
        if (error == null) {
            storage = candidate
            _state.update {
                it.copy(folderName = candidate.describe(), folderError = null).stale()
            }
        } else {
            storage = null
            _state.update { it.copy(folderName = null, folderError = error).stale() }
        }
    }

    /** Called by the Activity after the system picker returned a tree. */
    fun onFolderPicked(uri: Uri) {
        viewModelScope.launch {
            withContext(Dispatchers.IO) { TreeStore.save(getApplication(), uri) }
            adoptFolder(SafStorage(getApplication(), uri))
        }
    }

    fun onShareInputChange(text: String) {
        _state.update { it.copy(shareInput = text, linkError = null).stale() }
    }

    /** Validates the inputs and starts a sync run. */
    fun startSync() {
        val st = _state.value
        if (st.busy) return
        val link: ShareLink = try {
            parseShareLink(st.shareInput).getOrThrow()
        } catch (e: Exception) {
            _state.update { it.copy(linkError = e.message) }
            return
        }
        val target = storage
        if (target == null) {
            _state.update { it.copy(folderError = "choose a folder first") }
            return
        }
        // Backstop (desktop parity): the folder may have been removed or
        // its grant revoked since it was picked.
        viewModelScope.launch {
            val err = target.validate()
            if (err != null) {
                storage = null
                _state.update { it.copy(folderName = null, folderError = err).stale() }
                return@launch
            }
            runSync(link, target)
        }
    }

    /** Cancels the running sync (if any); in-flight downloads abort. */
    fun cancel() {
        syncJob?.cancel()
    }

    /** The fields describing the last finished run. They describe the last
     *  run for the inputs at that time, so an input change clears them —
     *  a stale result row must never outlive the configuration it came
     *  from. */
    private fun UiState.stale(): UiState = copy(
        progress = null,
        outcome = null,
        rateBps = 0.0,
        etaSeconds = null,
        errors = emptyList(),
    )

    private fun runSync(link: ShareLink, target: TargetStorage) {
        val progress = SyncProgress()
        _state.update {
            it.copy(
                busy = true,
                progress = null,
                outcome = null,
                linkError = null,
                rateBps = 0.0,
                etaSeconds = null,
                errors = emptyList(),
            )
        }
        syncJob = viewModelScope.launch {
            // Sample the progress state for the UI; the engine updates it
            // atomically from the worker dispatcher.
            val sampler = launch {
                var lastNanos = 0L
                var lastBytes = 0L
                while (isActive) {
                    delay(SAMPLE_MS)
                    val snap = progress.snapshot()
                    val live = snap.doneBytes + snap.inflightBytes
                    val now = System.nanoTime()
                    val rate =
                        if (lastNanos > 0) (live - lastBytes) / ((now - lastNanos) / 1_000_000_000.0)
                        else 0.0
                    lastNanos = now
                    lastBytes = live
                    val eta =
                        if (rate > 1.0 && snap.totalBytes > live) {
                            ((snap.totalBytes - live) / rate).toLong()
                        } else {
                            null
                        }
                    _state.update {
                        it.copy(progress = snap, rateBps = rate, etaSeconds = eta, errors = snap.errors)
                    }
                }
            }
            try {
                // The engine does blocking-free but heavy work: keep it off
                // the main thread.
                val outcome = withContext(Dispatchers.Default) {
                    SyncEngine(MemoriesClient(link.baseUrl, link.token), target).run(progress)
                }
                _state.update { it.copy(busy = false, outcome = outcome) }
            } catch (e: CancellationException) {
                // Expected on cancel; the engine marked the phase.
                _state.update { it.copy(busy = false) }
            } catch (e: Exception) {
                // Fatal errors (listing / local scan) are already logged
                // into the progress state and marked failed by the engine.
                _state.update { it.copy(busy = false) }
            }
            sampler.cancel()
            // Final snapshot so the UI shows the last known state.
            val snap = progress.snapshot()
            _state.update { it.copy(progress = snap, errors = snap.errors) }
        }
    }
}