package com.soyeht.next.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.SavedStateHandle
import kotlin.properties.ReadWriteProperty
import kotlin.reflect.KProperty
import com.soyeht.next.android.scan.CameraProblem
import com.soyeht.next.android.ui.TranscriptScroll
import uniffi.soyeht_android.HarnessChoices
import uniffi.soyeht_android.Link
import uniffi.soyeht_android.Overview
import uniffi.soyeht_android.UsageGauge

/**
 * Per-computer state: kept across brief disconnects and process death (in [saved]), and cleared
 * together when forgetting a computer or pairing another.
 */
internal class ComputerState(
    private val saved: SavedStateHandle = SavedStateHandle(),
    val drafts: ComposerDrafts = ComposerDrafts(),
) {
    private fun <T> persisted(
        key: String,
        read: (Any?) -> T,
        write: (T) -> Any? = { it },
    ): ReadWriteProperty<Any?, T> = object : ReadWriteProperty<Any?, T> {
        private var state by mutableStateOf(read(saved.get<Any?>(key)))

        override fun getValue(thisRef: Any?, property: KProperty<*>): T = state

        override fun setValue(thisRef: Any?, property: KProperty<*>, value: T) {
            state = value
            saved[key] = write(value)
        }
    }

    var overview: Overview? by mutableStateOf(null)
    val connected: Boolean
        get() = overview?.link == Link.Connected
    var rings: List<UsageGauge> by mutableStateOf(emptyList())
    var workspaceId: String? by persisted(KEY_WORKSPACE, { it as? String })
    var phoneWorkspaceId: String? by persisted(KEY_PHONE_WORKSPACE, { it as? String })
    var focusedPaneId: String? by persisted(KEY_FOCUSED_PANE, { it as? String })
    var destination: Destination by persisted(
        KEY_DESTINATION,
        { name -> Destination.entries.firstOrNull { it.name == name } ?: Destination.Agents },
        { it.name },
    )
    var appBarOpen: Boolean by persisted(KEY_APP_BAR_OPEN, { it as? Boolean ?: true })
    var showingSettings by mutableStateOf(false)
    var confirmingForget by mutableStateOf(false)
    var keyboardWithheld by mutableStateOf(false)
    var cameraProblem: CameraProblem? by mutableStateOf(null)
    var harnessChoices: HarnessChoices? by mutableStateOf(null)
    var choosingHarness: String? = null
    private val presented = LinkedHashMap<Any, Set<String>>()
    var shown: Set<String> = emptySet()
    var usageAsked = false
    private var resuming = false
    val data = HashMap<String, PaneData>()
    val transcripts = HashMap<String, TranscriptScroll>()

    fun transcript(paneId: String): TranscriptScroll =
        transcripts.getOrPut(paneId) { TranscriptScroll() }

    fun present(paneIds: Set<String>, owner: Any = this): Boolean {
        if (paneIds.isEmpty()) presented.remove(owner) else presented[owner] = paneIds
        val next = presented.values.flatten().toSet()
        val changed = next != shown
        shown = next
        // When one board takes the place of another the first leaves before the second says what it
        // shows, and the second already draws from this data.
        // While the app connects again nothing could fill them anew.
        if (shown.isNotEmpty() && !resuming) data.keys.retainAll(shown)
        return changed
    }

    fun setWritingNotice(paneId: String, notice: String?) {
        if (notice == null || paneId in shown) data[paneId]?.writingNotice = notice
    }

    fun selectWorkspace(id: String) {
        if (workspaceId == id) return
        workspaceId = id
        phoneWorkspaceId = id
        focusedPaneId = null
        keyboardWithheld = false
    }

    fun keepWhenNarrow(id: String) {
        if (workspaceId == null) workspaceId = id
        phoneWorkspaceId = id
    }

    fun enterWorkspace(id: String?) {
        phoneWorkspaceId = id
        if (id != null) workspaceId = id
        focusedPaneId = null
        keyboardWithheld = false
    }

    fun selectDestination(next: Destination) {
        destination = next
        keyboardWithheld = false
    }

    /** The person chose a pane: release any withheld keyboard and report whether focus moved. */
    fun chooseFocus(paneId: String): Boolean {
        keyboardWithheld = false
        return autoFocus(paneId)
    }

    /** Focus picked automatically after a board or overview change: keeps [keyboardWithheld]. */
    fun autoFocus(paneId: String): Boolean {
        if (focusedPaneId == paneId) return false
        focusedPaneId = paneId
        return true
    }

    fun closeSettings() {
        showingSettings = false
        cameraProblem = null
    }

    /**
     * The app let the connection go: what is on screen stays, and says that it is connecting, so
     * the person does not answer a question over a connection that is not there yet.
     */
    fun pause() {
        usageAsked = false
        overview?.let {
            overview = it.copy(link = Link.Connecting)
            resuming = true
        }
    }

    /**
     * Whether the core, which starts empty with each connection, has nothing to show yet: the
     * screen keeps what it had.
     */
    fun holdWhileResuming(current: Overview): Boolean {
        if (!resuming) return false
        if (current.link == Link.Connecting) return true
        resuming = false
        return false
    }

    fun clear() {
        overview = null
        rings = emptyList()
        workspaceId = null
        phoneWorkspaceId = null
        focusedPaneId = null
        destination = Destination.Agents
        appBarOpen = true
        closeSettings()
        confirmingForget = false
        keyboardWithheld = false
        presented.clear()
        shown = emptySet()
        usageAsked = false
        resuming = false
        data.clear()
        drafts.clearAll()
        transcripts.clear()
        harnessChoices = null
        choosingHarness = null
    }

    /**
     * Applies a new overview snapshot, keeping workspace and pane selection while disconnected
     * and requesting usage again after a disconnect. Returns true when usage should be loaded.
     */
    fun applyOverview(current: Overview): Boolean {
        overview = current
        val loadUsage = if (current.link != Link.Connected) {
            usageAsked = false
            false
        } else if (!usageAsked) {
            usageAsked = true
            true
        } else {
            false
        }
        val rows = current.workspaces.flatMap { it.panes }
        val paneIds = rows.map { it.paneId }.toSet()
        if (current.link == Link.Connected) {
            drafts.retain(paneIds)
            transcripts.keys.retainAll(paneIds)
            if (workspaceId != null && current.workspaces.none { it.workspaceId == workspaceId }) {
                workspaceId = null
            }
            val missingPhone = current.workspaces.none { it.workspaceId == phoneWorkspaceId }
            if (phoneWorkspaceId != null && missingPhone) {
                phoneWorkspaceId = null
            }
            val shownWorkspace = current.workspaces.firstOrNull { it.workspaceId == workspaceId }
                ?: current.workspaces.firstOrNull()
            // Hold the keyboard when another window closed or moved the focused pane.
            val focusLost = focusedPaneId != null &&
                (shownWorkspace == null || shownWorkspace.panes.none { it.paneId == focusedPaneId })
            if (focusLost) {
                focusedPaneId = null
                keyboardWithheld = true
            }
        }
        if (choosingHarness != null && rows.none { it.paneId == choosingHarness }) {
            choosingHarness = null
            harnessChoices = null
        }
        data.keys.retainAll(paneIds)
        return loadUsage
    }

    private companion object {
        const val KEY_WORKSPACE = "workspaceId"
        const val KEY_PHONE_WORKSPACE = "phoneWorkspaceId"
        const val KEY_FOCUSED_PANE = "focusedPaneId"
        const val KEY_DESTINATION = "destination"
        const val KEY_APP_BAR_OPEN = "appBarOpen"
    }
}
