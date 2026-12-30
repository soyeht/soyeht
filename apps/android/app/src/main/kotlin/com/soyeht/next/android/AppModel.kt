package com.soyeht.next.android

import android.app.Application
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.viewModelScope
import java.io.IOException
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.properties.ReadWriteProperty
import kotlin.reflect.KProperty
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import com.soyeht.next.android.ink.Handwriting
import com.soyeht.next.android.ink.MlKitInkEngine
import com.soyeht.next.android.ink.StoredHandwritingChoice
import com.soyeht.next.android.scan.CameraProblem
import com.soyeht.next.android.theme.Eink
import uniffi.soyeht_android.ComposerControls
import uniffi.soyeht_android.Conversation
import uniffi.soyeht_android.Core
import uniffi.soyeht_android.CoreException
import uniffi.soyeht_android.HarnessChoices
import uniffi.soyeht_android.KeyPress
import uniffi.soyeht_android.Listener
import uniffi.soyeht_android.PairingListener
import uniffi.soyeht_android.ApprovalCode
import uniffi.soyeht_android.Link
import uniffi.soyeht_android.Overview
import uniffi.soyeht_android.PaneKind
import uniffi.soyeht_android.WorkspaceRow
import uniffi.soyeht_android.TerminalKey
import uniffi.soyeht_android.TerminalScroll
import uniffi.soyeht_android.UsageGauge
import uniffi.soyeht_android.deviceName
import uniffi.soyeht_android.pairingOffer
import uniffi.soyeht_android.returnedText

/** What the core says went wrong, in words for the person. */
private fun CoreException.reason(): String = when (this) {
    is CoreException.PairAgain -> reason
    is CoreException.Failed -> reason
    is CoreException.Cancelled -> "Pairing was cancelled."
}

/** Where the person is in a pairing. */
sealed interface Pairing {
    data object Idle : Pairing

    /** A link reached the app from outside it: pairing replaces the computer this phone controls, so it asks first. */
    data class Confirm(val link: String, val address: String, val replaces: Boolean) : Pairing

    data class Working(val fingerprint: String?, val waiting: Boolean, val code: ApprovalCode? = null) : Pairing

    data class Failed(val message: String) : Pairing
}

/**
 * Serializes pairing start, cancellation, and credential commit without blocking the main thread
 * on disk I/O: once a pairing commits, a later cancel sees it done so disk and screen agree.
 */
internal class PairingGate {
    private enum class Phase { Idle, Working, Committing }

    private var phase = Phase.Idle
    private var current = 0

    @Synchronized
    fun begin(): Int? {
        if (phase != Phase.Idle) return null
        current += 1
        phase = Phase.Working
        return current
    }

    @Synchronized
    fun isWorking(attempt: Int): Boolean = phase == Phase.Working && current == attempt

    @Synchronized
    fun cancel(): Boolean {
        if (phase != Phase.Working) return false
        phase = Phase.Idle
        return true
    }

    @Synchronized
    fun finish(attempt: Int): Boolean {
        if (phase != Phase.Working || current != attempt) return false
        phase = Phase.Idle
        return true
    }

    fun commit(attempt: Int, write: () -> Unit): Boolean {
        synchronized(this) {
            if (phase != Phase.Working || current != attempt) return false
            phase = Phase.Committing
        }
        try {
            write()
        } finally {
            synchronized(this) {
                if (phase == Phase.Committing && current == attempt) phase = Phase.Idle
            }
        }
        return true
    }
}

/** What loading the saved access file means for the pairing screen. */
internal data class SavedAccessOutcome(
    val credential: String? = null,
    val failure: String? = null,
    val unreadable: Boolean = false,
)

internal fun savedAccessState(result: SealedLoad): SavedAccessOutcome = when (result) {
    is SealedLoad.Loaded -> SavedAccessOutcome(credential = result.text)
    SealedLoad.None -> SavedAccessOutcome()
    SealedLoad.Lost -> SavedAccessOutcome(failure = "This phone can no longer read its saved access. Pair again.")
    SealedLoad.Unreadable -> SavedAccessOutcome(unreadable = true)
}

/**
 * Per-computer state: kept across brief disconnects and process death (in [saved]), and cleared
 * together when forgetting a computer or pairing another.
 */
internal class ComputerState(private val saved: SavedStateHandle = SavedStateHandle()) {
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
    val data = HashMap<String, PaneData>()
    val drafts = ComposerDrafts()

    fun present(paneIds: Set<String>, owner: Any = this): Boolean {
        if (paneIds.isEmpty()) presented.remove(owner) else presented[owner] = paneIds
        val next = presented.values.flatten().toSet()
        val changed = next != shown
        shown = next
        // When one board takes the place of another the first leaves before the second says what it
        // shows, and the second already draws from this data.
        if (shown.isNotEmpty()) data.keys.retainAll(shown)
        return changed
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

    /** Focus picked automatically after a board or overview change: keeps [keyboardWithheld] untouched. */
    fun autoFocus(paneId: String): Boolean {
        if (focusedPaneId == paneId) return false
        focusedPaneId = paneId
        return true
    }

    fun closeSettings() {
        showingSettings = false
        cameraProblem = null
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
        data.clear()
        drafts.clearAll()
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
            if (workspaceId != null && current.workspaces.none { it.workspaceId == workspaceId }) {
                workspaceId = null
            }
            val missingPhone = current.workspaces.none { it.workspaceId == phoneWorkspaceId }
            if (phoneWorkspaceId != null && missingPhone) {
                phoneWorkspaceId = null
            }
            val shownWorkspace = current.workspaces.firstOrNull { it.workspaceId == workspaceId }
                ?: current.workspaces.firstOrNull()
            // Hold the keyboard when another window closed the focused pane or moved it out of the workspace on screen.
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

/**
 * Guards a closeable native handle so calls after [close] do nothing and an in-flight call finishes
 * before the handle is destroyed.
 */
internal class CoreHandle<T : AutoCloseable>(private val value: T) {
    private var closed = false
    private var active = 0

    val isClosed: Boolean
        @Synchronized get() = closed

    fun <R> use(block: (T) -> R): R? {
        synchronized(this) {
            if (closed) return null
            active += 1
        }
        return try {
            block(value)
        } finally {
            val shouldClose = synchronized(this) {
                active -= 1
                closed && active == 0
            }
            if (shouldClose) value.close()
        }
    }

    fun close() {
        val shouldClose = synchronized(this) {
            if (closed) return
            closed = true
            active == 0
        }
        if (shouldClose) value.close()
    }
}

/**
 * What the views read. The rules are the core's; this holds the screen the person is on, redraws
 * when the core says the replica changed, and forwards what the person does.
 */
class AppModel(application: Application, savedState: SavedStateHandle) : AndroidViewModel(application) {
    private val credentials = CredentialStore(application)
    private val main = Handler(Looper.getMainLooper())
    private val pending = AtomicBoolean(false)
    // Keeps pairing start, cancel, and save atomic so a late cancel never diverges screen and disk.
    private val pairingGate = PairingGate()
    private val computer = ComputerState(savedState)

    /** Handwriting on the message field, below Android 14 (ADR 0157). */
    val handwriting = Handwriting(StoredHandwritingChoice(application), MlKitInkEngine(application))

    private val display = DisplaySettings(application)

    /** The e-ink mode: the palette and sizes of a Boox's screen, no animation, and output batched into few redraws. */
    var eink by mutableStateOf(einkEnabled(display.saved(), Build.MANUFACTURER))
        private set

    var paired by mutableStateOf(false)
        private set

    /** The saved access file could not be read right now, so the pairing screen offers to try again. */
    var accessUnreadable by mutableStateOf(false)
        private set

    var pairing: Pairing by mutableStateOf(Pairing.Idle)
        private set
    val overview: Overview?
        get() = computer.overview

    /** The usage ring of every provider the engine meters: the rings of the app rail. */
    val rings: List<UsageGauge>
        get() = computer.rings

    /** The workspace of the tab on screen; the first one until the person chooses. */
    val workspaceId: String?
        get() = computer.workspaceId

    /** What the rail shows of the workspace: the agents (every kind of pane), or one kind. */
    val destination: Destination
        get() = computer.destination

    /** The rail is on screen (a large screen); the toggle of the top bar hides it. */
    val appBarOpen: Boolean
        get() = computer.appBarOpen

    /** The pane that has the keyboard and the outline: the one the person touched last. */
    val focusedPaneId: String?
        get() = computer.focusedPaneId

    /** The focused pane was replaced after another window closed or moved it: wait for the person before taking the keyboard. */
    val keyboardWithheld: Boolean
        get() = computer.keyboardWithheld

    /** A phone: the workspace the person went into from the list, or null at the list. */
    val phoneWorkspaceId: String?
        get() = computer.phoneWorkspaceId

    /** The settings sheet: the display mode, and the computer this device controls. */
    val showingSettings: Boolean
        get() = computer.showingSettings

    /** Unsent messages of agent panes, kept across pane switches, reconnects and saved state. */
    val drafts: ComposerDrafts
        get() = computer.drafts
    private var draftsLoaded = false

    /** The pane whose harness menu is open, kept current while it is open. */
    val harnessChoices: HarnessChoices?
        get() = computer.harnessChoices

    /** The camera is looking for the pairing code. */
    var scanning by mutableStateOf(false)
        private set

    /** Why the last thing the camera read is not a pairing link, in words for the person. */
    var scanProblem: String? by mutableStateOf(null)
        private set

    /** The camera cannot be used (refused, or it failed to start): the screen says where else to pair. */
    val cameraProblem: CameraProblem?
        get() = computer.cameraProblem

    /** "Forget this computer" waits for the person to say yes: it cannot be undone from the phone. */
    val confirmingForget: Boolean
        get() = computer.confirmingForget

    private val core = CoreHandle(
        Core(object : Listener { override fun changed() = refreshSoon() }),
    )

    private fun useCore(block: (Core) -> Unit) {
        core.use(block)
    }

    init {
        loadSavedAccess()
        handwriting.refresh()
    }

    /** Tries reading the saved access file again after a temporary failure. */
    fun retrySavedAccess() {
        if (paired) return
        loadSavedAccess()
    }

    private fun loadSavedAccess() {
        val outcome = savedAccessState(credentials.load())
        accessUnreadable = outcome.unreadable
        outcome.failure?.let { pairing = Pairing.Failed(it) }
        val credential = outcome.credential ?: return
        paired = true
        connect(credential)
    }

    private fun connect(credential: String) {
        try {
            core.use { it.connect(credential) }
        } catch (failure: CoreException) {
            credentials.forget()
            paired = false
            pairing = Pairing.Failed(failure.reason())
        }
    }

    fun toggleEink() {
        eink = !eink
        display.save(eink)
    }

    /** At most one redraw is queued, however fast the core reports: a terminal can change a hundred times a second. */
    private fun refreshSoon() {
        if (core.isClosed) return
        if (pending.compareAndSet(false, true)) {
            main.postDelayed({
                pending.set(false)
                refresh()
            }, if (eink) Eink.redrawIntervalMs.toLong() else REDRAW_MS)
        }
    }

    private fun refresh() {
        core.use { core ->
            for (returned in core.takeReturnedPrompts()) {
                val typed = drafts[returned.paneId]
                val merged = returnedText(returned.text, typed.text)
                drafts.set(returned.paneId, ComposerDrafts.withTextBefore(typed, merged))
            }
            val current = core.overview()
            if (computer.applyOverview(current)) {
                core.loadUsage()
                // The core starts empty with each connection: it learns again where the person is.
                computer.focusedPaneId?.let { core.focus(it) }
            }
            computer.rings = core.usageGauges()
            val rows = current.workspaces.flatMap { it.panes }
            for (row in rows) {
                if (row.paneId !in computer.shown) continue
                val pane = data(row.paneId)
                when (row.kind) {
                    PaneKind.TERMINAL -> pane.terminal = core.terminal(row.paneId)
                    PaneKind.AGENT -> {
                        pane.conversation = core.conversation(row.paneId)
                        pane.usage = core.usageGauge(row.paneId)
                        pane.composer = core.composer(row.paneId)
                    }
                    else -> Unit
                }
            }
            computer.choosingHarness?.let { computer.harnessChoices = core.harnessChoices(it) }
        }
    }

    /** What a pane on screen shows of itself. */
    fun data(paneId: String): PaneData = computer.data.getOrPut(paneId) { PaneData() }

    /** The panes the shell draws now: only they are read from the core, which is every redraw's work. */
    fun present(paneIds: Set<String>, owner: Any = computer) {
        if (!computer.present(paneIds, owner)) return
        if (computer.shown.isNotEmpty()) refresh()
    }

    /** The workspace on screen: the person's choice, else the first. */
    val workspace: WorkspaceRow?
        get() = overview?.workspaces?.let { all -> all.firstOrNull { it.workspaceId == workspaceId } ?: all.firstOrNull() }

    fun selectWorkspace(id: String) = computer.selectWorkspace(id)

    /** The workspace a wide screen shows is the one a phone is in once it is turned. */
    fun keepWhenNarrow(id: String) = computer.keepWhenNarrow(id)

    fun selectDestination(next: Destination) = computer.selectDestination(next)

    fun toggleAppBar() {
        computer.appBarOpen = !computer.appBarOpen
    }

    /** The phone goes into a workspace from the list, or back to the list with null. */
    fun enterWorkspace(id: String?) = computer.enterWorkspace(id)

    fun openSettings() {
        computer.showingSettings = true
    }

    fun closeSettings() = computer.closeSettings()

    /** The person touched a pane: it takes the keyboard here and on the computer. */
    fun focus(paneId: String) {
        if (computer.chooseFocus(paneId)) core.use { it.focus(paneId) }
    }

    /** Focus chosen automatically by the board: does not release a withheld keyboard. */
    fun autoFocus(paneId: String) {
        if (computer.autoFocus(paneId)) core.use { it.focus(paneId) }
    }

    /**
     * Asks the person whether to pair with the computer a link names. The core's parser reads it,
     * the one every way in uses; null is a link it took, else the words for what it refused.
     */
    private fun ask(link: String): String? = try {
        val text = link.trim()
        pairing = Pairing.Confirm(text, pairingOffer(text).address, replaces = paired)
        computer.closeSettings()
        null
    } catch (failure: CoreException) {
        failure.reason()
    }

    /** A pairing link reached the app (a tapped link). */
    fun offer(link: String) {
        cancelPairing()
        stopScanning()
        computer.closeSettings()
        computer.confirmingForget = false
        ask(link)?.let { pairing = Pairing.Failed(it) }
    }

    /** The person asked to scan, and the camera is allowed. */
    fun startScanning() {
        computer.cameraProblem = null
        scanProblem = null
        scanning = true
    }

    fun stopScanning() {
        scanning = false
        scanProblem = null
    }

    fun cameraRefused() {
        computer.cameraProblem = CameraProblem.Denied
    }

    /** The camera did not start (none on this device, or it is in use): leave the scan and say so, never crash. */
    fun cameraFailed() {
        scanning = false
        scanProblem = null
        computer.cameraProblem = CameraProblem.Failed
    }

    /** The camera read a code: a pairing link is asked about as a tapped one is, anything else is said and the camera keeps looking. */
    fun scanned(text: String) {
        val refusal = ask(text)
        scanProblem = refusal
        if (refusal == null) scanning = false
    }

    fun pair(link: String) {
        val attempt = pairingGate.begin() ?: return
        pairing = Pairing.Working(null, waiting = false)
        viewModelScope.launch(Dispatchers.IO) {
            if (!pairingGate.isWorking(attempt)) return@launch
            val name = deviceName(Build.MANUFACTURER, Build.MODEL)
            try {
                val credential = core.use {
                    it.pair(link.trim(), name, PairingSteps(attempt))
                } ?: run {
                    pairingGate.finish(attempt)
                    return@launch
                }
                val committed = try {
                    pairingGate.commit(attempt) { credentials.save(credential) }
                } catch (failure: IOException) {
                    // The computer allowed this phone but it cannot keep the access: say so.
                    main.post {
                        if (core.isClosed) return@post
                        if (pairing is Pairing.Working) {
                            pairing = Pairing.Failed(
                                "This phone could not save the access. Pair again.",
                            )
                        }
                    }
                    return@launch
                }
                if (!committed) return@launch
                main.post {
                    if (core.isClosed) return@post
                    accessUnreadable = false
                    paired = true
                    pairing = when (val current = pairing) {
                        is Pairing.Working -> Pairing.Idle
                        is Pairing.Confirm -> current.copy(replaces = true)
                        else -> current
                    }
                    computer.clear()
                    connect(credential)
                }
            } catch (failure: CoreException.Cancelled) {
                // The person stopped it: nothing to tell.
                pairingGate.finish(attempt)
            } catch (failure: CoreException) {
                if (pairingGate.finish(attempt)) {
                    main.post {
                        if (core.isClosed) return@post
                        if (pairing is Pairing.Working) pairing = Pairing.Failed(failure.reason())
                    }
                }
            }
        }
    }

    /** Shows how far a pairing is, while it is the one the person waits for. */
    private inner class PairingSteps(private val attempt: Int) : PairingListener {
        override fun fingerprint(fingerprint: String) = show { Pairing.Working(fingerprint, waiting = false) }

        override fun approvalCode(code: ApprovalCode) = show { it.copy(code = code) }

        override fun waitingForApproval() = show { it.copy(waiting = true) }

        private fun show(next: (Pairing.Working) -> Pairing.Working) {
            if (core.isClosed) return
            main.post {
                if (core.isClosed) return@post
                val current = pairing
                if (pairingGate.isWorking(attempt) && current is Pairing.Working) {
                    pairing = next(current)
                }
            }
        }
    }

    fun cancelPairing() {
        if (!pairingGate.cancel()) return
        core.use { it.cancelPairing() }
        pairing = Pairing.Idle
    }

    fun dismissPairing() {
        pairing = Pairing.Idle
    }

    fun askToForget() {
        computer.confirmingForget = true
    }

    fun keepComputer() {
        computer.confirmingForget = false
    }

    /** "Forget this computer": the credential goes, and so does the connection. */
    fun forget() {
        core.use { it.disconnect() }
        credentials.forget()
        accessUnreadable = false
        paired = false
        computer.clear()
    }

    /** The harness menu of a pane opens: it lists what the engine has now and is kept current while it is open. */
    fun openHarnessMenu(paneId: String) {
        computer.choosingHarness = paneId
        core.use {
            it.loadHarnesses(false)
            computer.harnessChoices = it.harnessChoices(paneId)
        }
    }

    /** The menu closes; what it listed stays for the confirmation of a switch, which reads its words. */
    fun closeHarnessMenu() {
        computer.choosingHarness = null
    }

    /** "Check agents again": the engine reads the machine's environment afresh. */
    fun rescanHarnesses() = useCore { it.loadHarnesses(true) }

    /** Chooses a value of the model, effort or permission menu. */
    fun choose(paneId: String, configId: String, value: String) =
        useCore { it.chooseOption(paneId, configId, value) }

    /** Restarts the pane on another harness, handing the conversation over. The core refuses a switch that may not start. */
    fun switchHarness(paneId: String, harnessId: String) =
        useCore { it.switchHarness(paneId, harnessId) }

    fun type(paneId: String, text: String) = useCore { it.typeText(paneId, text) }

    fun paste(paneId: String, text: String) = useCore { it.paste(paneId, text) }

    fun press(
        paneId: String,
        key: TerminalKey,
        control: Boolean = false,
        alt: Boolean = false,
        shift: Boolean = false,
    ) = useCore { it.pressKey(paneId, KeyPress(key, control, alt, shift)) }

    fun scrollTerminal(
        paneId: String,
        lines: Float,
        row: Int = 0,
        column: Int = 0,
        toBottom: Boolean = false,
        allowProgram: Boolean = true,
    ): TerminalScroll = core.use {
        it.scrollTerminal(
            paneId,
            lines,
            row.coerceAtLeast(0).toUInt(),
            column.coerceAtLeast(0).toUInt(),
            toBottom,
            allowProgram,
        )
    } ?: TerminalScroll(0f, false)

    fun markDraftsLoaded() {
        draftsLoaded = true
    }

    fun restoreDrafts(saved: List<String>) {
        if (draftsLoaded) return
        draftsLoaded = true
        drafts.restore(saved)
    }

    fun prompt(paneId: String) {
        val text = drafts[paneId].text
        if (text.isNotBlank() && core.use { it.sendPrompt(paneId, text) } == true) {
            drafts.clear(paneId)
        }
    }

    fun answer(paneId: String, requestId: String, optionId: String) {
        core.use { it.answerPermission(paneId, requestId, optionId) } ?: return
        // The question is shown as answered at once, before the computer says anything.
        refresh()
    }

    /** The phone stops being a client of the computer when the app's state goes. */
    override fun onCleared() {
        cancelPairing()
        core.use { it.disconnect() }
        core.close()
        main.removeCallbacksAndMessages(null)
        handwriting.close()
    }

    private companion object {
        const val REDRAW_MS = 16L
    }
}
