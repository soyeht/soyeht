package com.soyeht.next.android

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.text.input.TextFieldValue
import androidx.lifecycle.SavedStateHandle
import com.soyeht.next.android.ui.Board
import com.soyeht.next.android.ui.TranscriptFollow
import com.soyeht.next.android.ui.workspaceSummary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.soyeht_android.HarnessChoices
import uniffi.soyeht_android.Link
import uniffi.soyeht_android.Overview
import uniffi.soyeht_android.PaneDot
import uniffi.soyeht_android.PaneKind
import uniffi.soyeht_android.PaneRow
import uniffi.soyeht_android.UsageGauge
import uniffi.soyeht_android.WorkspaceRow

class BoardTest {
    @Test
    fun the_tablet_layout_needs_the_width_and_the_height_of_a_pane() {
        assertTrue(Board.isTablet(width = Board.TABLET_WIDTH, screenHeight = Board.MIN_PANE_HEIGHT))
        assertFalse(Board.isTablet(width = 640f, screenHeight = 336f))
        assertFalse(Board.isTablet(width = 360f, screenHeight = 640f))
    }

    @Test
    fun a_question_takes_the_room_of_the_composer_in_a_low_pane_until_the_person_writes() {
        val low = Board.MIN_PANE_HEIGHT - 1f
        assertTrue(Board.showComposer(low, questionWaiting = false, writesAnyway = false))
        assertFalse(Board.showComposer(low, questionWaiting = true, writesAnyway = false))
        assertTrue(Board.showComposer(low, questionWaiting = true, writesAnyway = true))
        assertTrue(
            Board.showComposer(low, questionWaiting = true, writesAnyway = false, focused = true),
        )
        val tall = Board.MIN_PANE_HEIGHT
        assertTrue(Board.showComposer(tall, questionWaiting = true, writesAnyway = false))
    }

    @Test
    fun a_portrait_screen_stacks_the_panes() {
        val plan = Board.plan(count = 2, width = 900f, screenHeight = 1300f, portrait = true)
        assertEquals(1, plan.columns)
        assertEquals(2, plan.rows)
        assertFalse(plan.tabs)
    }

    @Test
    fun a_landscape_screen_puts_panes_side_by_side() {
        val plan = Board.plan(count = 2, width = 1200f, screenHeight = 820f, portrait = false)
        assertEquals(2, plan.columns)
        assertEquals(1, plan.rows)
        assertFalse(plan.tabs)
    }

    @Test
    fun panes_that_do_not_fit_at_a_readable_size_become_tabs() {
        assertTrue(Board.plan(count = 5, width = 700f, screenHeight = 820f, portrait = false).tabs)
        assertTrue(Board.plan(count = 2, width = 400f, screenHeight = 620f, portrait = true).tabs)
    }

    @Test
    fun one_pane_takes_the_whole_board() {
        val plan = Board.plan(count = 1, width = 400f, screenHeight = 620f, portrait = true)
        assertEquals(1, plan.columns)
        assertEquals(1, plan.rows)
        assertFalse(plan.tabs)
    }

    @Test
    fun a_tab_beyond_the_grid_is_a_tab_not_a_smaller_pane() {
        // Three panes on a landscape screen with room for two columns and one row.
        assertTrue(Board.plan(count = 3, width = 800f, screenHeight = 520f, portrait = false).tabs)
    }

    @Test
    fun only_a_connected_computer_invites_to_open_a_pane() {
        assertTrue(Board.invitesToOpenAPane(Link.Connected))
        for (link in listOf(null, Link.Connecting, Link.Disconnected("lost"), Link.AccessRefused("refused"))) {
            assertFalse(Board.invitesToOpenAPane(link))
        }
    }

    private fun pane(id: String, kind: PaneKind) = PaneRow(
        paneId = id,
        name = id,
        kind = kind,
        status = "",
        focused = false,
        dot = PaneDot.SECONDARY,
        stateTitle = "",
        needsYou = false,
    )

    @Test
    fun switching_to_a_destination_without_the_focused_pane_focuses_the_shown_one() {
        val agent = pane("agent", PaneKind.AGENT)
        val terminal = pane("term", PaneKind.TERMINAL)
        assertNull(Board.focusFor(listOf(agent, terminal), "agent"))
        assertEquals(terminal, Board.focusFor(listOf(terminal), "agent"))
        assertEquals(agent, Board.focusFor(listOf(terminal, agent), null))
        assertNull(Board.focusFor(emptyList(), "agent"))
    }

    @Test
    fun a_disconnect_keeps_selection_and_asks_for_usage_again_on_reconnect() {
        val state = ComputerState()
        val workspace = WorkspaceRow("w2", "Second", listOf(pane("p2", PaneKind.TERMINAL)))
        val connected = Overview(Link.Connected, listOf(workspace), problem = null)
        state.workspaceId = "w2"
        state.phoneWorkspaceId = "w2"
        state.focusedPaneId = "p2"
        assertTrue(state.applyOverview(connected))
        assertFalse(state.applyOverview(connected))

        assertFalse(state.applyOverview(Overview(Link.Disconnected("lost"), emptyList(), null)))
        assertEquals("w2", state.workspaceId)
        assertEquals("w2", state.phoneWorkspaceId)
        assertEquals("p2", state.focusedPaneId)

        assertTrue(state.applyOverview(connected))
        assertEquals("w2", state.workspaceId)
        assertEquals("w2", state.phoneWorkspaceId)
        assertEquals("p2", state.focusedPaneId)

        val gone = Overview(Link.Connected, emptyList(), problem = null)
        assertFalse(state.applyOverview(gone))
        assertNull(state.workspaceId)
        assertNull(state.phoneWorkspaceId)
        assertNull(state.focusedPaneId)
    }

    @Test
    fun clearing_computer_state_resets_every_field_belonging_to_the_computer() {
        val state = ComputerState()
        state.overview = Overview(Link.Connected, emptyList(), problem = null)
        state.rings = listOf(UsageGauge("Claude", "claude", 0.5, null, 1f, 1f, "50%"))
        state.workspaceId = "w1"
        state.phoneWorkspaceId = "w1"
        state.focusedPaneId = "p1"
        state.showingSettings = true
        state.confirmingForget = true
        state.keyboardWithheld = true
        state.shown = setOf("p1")
        state.usageAsked = true
        state.data["p1"] = PaneData()
        state.drafts.set("p1", TextFieldValue("hello"))
        state.transcript("p1").follow.paused()
        state.choosingHarness = "p1"
        state.harnessChoices = HarnessChoices(
            title = "Switch",
            handover = "",
            sections = emptyList(),
            moreTitle = "",
            more = emptyList(),
            loaded = true,
            problem = null,
            loadingText = "",
            noneText = "",
            rescanText = "",
            cancelText = "",
        )

        state.clear()

        assertNull(state.overview)
        assertTrue(state.rings.isEmpty())
        assertNull(state.workspaceId)
        assertNull(state.phoneWorkspaceId)
        assertNull(state.focusedPaneId)
        assertFalse(state.showingSettings)
        assertFalse(state.confirmingForget)
        assertFalse(state.keyboardWithheld)
        assertTrue(state.shown.isEmpty())
        assertFalse(state.usageAsked)
        assertTrue(state.data.isEmpty())
        assertEquals("", state.drafts["p1"].text)
        assertTrue(state.transcripts.isEmpty())
        assertNull(state.choosingHarness)
        assertNull(state.harnessChoices)
    }

    @Test
    fun a_workspace_selected_on_a_wide_screen_is_the_one_a_narrow_one_shows() {
        val state = ComputerState()
        state.enterWorkspace("w1")
        state.focusedPaneId = "p1"
        assertEquals("w1", state.workspaceId)
        assertEquals("w1", state.phoneWorkspaceId)

        state.selectWorkspace("w2")
        assertEquals("w2", state.workspaceId)
        assertEquals("w2", state.phoneWorkspaceId)
        assertNull(state.focusedPaneId)

        state.enterWorkspace(null)
        assertNull(state.phoneWorkspaceId)
        assertEquals("w2", state.workspaceId)
    }

    @Test
    fun the_end_stays_in_view_until_the_person_scrolls_back_and_again_after() {
        val follow = TranscriptFollow()
        fun scrolled(by: Float) =
            follow.onPostScroll(Offset(0f, by), Offset.Zero, NestedScrollSource.UserInput)

        follow.sent("first")
        scrolled(-20f)
        assertTrue(follow.follows)
        scrolled(20f)
        assertFalse(follow.follows)
        scrolled(-5f)
        follow.sent(null)
        follow.sent("first")
        assertFalse(follow.follows)

        follow.reachEnd(canScrollForward = false, hasItems = false)
        assertFalse(follow.follows)
        follow.reachEnd(canScrollForward = true, hasItems = true)
        assertFalse(follow.follows)
        follow.reachEnd(canScrollForward = false, hasItems = true)
        assertTrue(follow.follows)
        scrolled(20f)
        follow.sent("second")
        assertTrue(follow.follows)
    }

    @Test
    fun saved_state_restores_navigation_keeps_it_while_connecting_and_clears_with_computer() {
        val handle = SavedStateHandle()
        val first = ComputerState(handle)
        first.workspaceId = "w2"
        first.phoneWorkspaceId = "w2"
        first.focusedPaneId = "p2"
        first.destination = Destination.Terminal
        first.appBarOpen = false
        first.keyboardWithheld = true

        val restored = ComputerState(handle)
        assertEquals("w2", restored.workspaceId)
        assertEquals("w2", restored.phoneWorkspaceId)
        assertEquals("p2", restored.focusedPaneId)
        assertEquals(Destination.Terminal, restored.destination)
        assertFalse(restored.appBarOpen)
        assertFalse(restored.keyboardWithheld)

        assertFalse(restored.applyOverview(Overview(Link.Connecting, emptyList(), null)))
        assertEquals("w2", restored.workspaceId)
        assertEquals("w2", restored.phoneWorkspaceId)
        assertEquals("p2", restored.focusedPaneId)

        val destKey = handle.keys().single { handle.get<Any?>(it) == Destination.Terminal.name }
        handle[destKey] = "UnknownDestination"
        assertEquals(Destination.Agents, ComputerState(handle).destination)

        restored.clear()
        val afterClear = ComputerState(handle)
        assertNull(afterClear.workspaceId)
        assertNull(afterClear.phoneWorkspaceId)
        assertNull(afterClear.focusedPaneId)
        assertEquals(Destination.Agents, afterClear.destination)
        assertTrue(afterClear.appBarOpen)
    }

    @Test
    fun closing_or_moving_the_focused_pane_withholds_keyboard_until_the_person_chooses() {
        val state = ComputerState()
        val term1 = pane("t1", PaneKind.TERMINAL)
        val term2 = pane("t2", PaneKind.TERMINAL)
        val term3 = pane("t3", PaneKind.TERMINAL)
        val agent = pane("a1", PaneKind.AGENT)
        state.workspaceId = "w1"
        state.phoneWorkspaceId = "w1"
        state.focusedPaneId = "t1"

        state.applyOverview(Overview(Link.Connected, listOf(WorkspaceRow("w1", "One", listOf(term1, term2))), null))
        assertFalse(state.keyboardWithheld)
        assertTrue(Board.shouldRequestTerminalFocus(state.keyboardWithheld, keyboardRequests = 0))

        // Another window closes t1: focus is cleared and the replacement terminal must not take the keyboard.
        state.applyOverview(Overview(Link.Connected, listOf(WorkspaceRow("w1", "One", listOf(term2))), null))
        assertNull(state.focusedPaneId)
        assertTrue(state.keyboardWithheld)
        assertTrue(state.autoFocus("t2"))
        assertEquals("t2", state.focusedPaneId)
        assertTrue(state.keyboardWithheld)
        assertFalse(Board.shouldRequestTerminalFocus(state.keyboardWithheld, keyboardRequests = 0))
        assertTrue(Board.shouldRequestTerminalFocus(state.keyboardWithheld, keyboardRequests = 1))

        // Tapping the already-focused terminal releases the withheld keyboard without re-focusing.
        assertFalse(state.chooseFocus("t2"))
        assertFalse(state.keyboardWithheld)
        assertTrue(Board.shouldRequestTerminalFocus(state.keyboardWithheld, keyboardRequests = 0))

        // Another window moves t2 out of the workspace on screen: keyboard is withheld again.
        val moved = Overview(
            Link.Connected,
            listOf(
                WorkspaceRow("w1", "One", listOf(term3)),
                WorkspaceRow("w2", "Two", listOf(agent, term2)),
            ),
            null,
        )
        state.applyOverview(moved)
        assertNull(state.focusedPaneId)
        assertTrue(state.keyboardWithheld)
        assertTrue(state.autoFocus("t3"))
        assertTrue(state.keyboardWithheld)

        // Choosing a destination on the rail, a workspace, or entering a workspace releases the hold.
        state.selectDestination(Destination.Terminal)
        assertFalse(state.keyboardWithheld)

        state.keyboardWithheld = true
        state.selectWorkspace("w2")
        assertFalse(state.keyboardWithheld)
        // Applying an overview with no focused pane yet does not withhold the keyboard.
        state.applyOverview(moved)
        assertFalse(state.keyboardWithheld)

        state.keyboardWithheld = true
        state.enterWorkspace("w1")
        assertFalse(state.keyboardWithheld)
    }

    @Test
    fun default_focus_prefers_an_agent_over_a_terminal() {
        val term = pane("t1", PaneKind.TERMINAL)
        val agent = pane("a1", PaneKind.AGENT)
        assertEquals(agent, Board.defaultFocus(listOf(term, agent)))
        assertEquals(term, Board.defaultFocus(listOf(term)))
        assertNull(Board.defaultFocus(emptyList()))
    }

    @Test
    fun empty_board_message_distinguishes_no_workspace_no_panes_and_empty_kind() {
        for (link in listOf(null, Link.Connecting, Link.Disconnected("lost"), Link.AccessRefused("refused"))) {
            assertNull(Board.emptyMessage(link, hasWorkspace = false, hasAnyPanes = false, destination = Destination.Agents))
        }
        assertEquals(
            Board.NO_WORKSPACES,
            Board.emptyMessage(Link.Connected, hasWorkspace = false, hasAnyPanes = false, destination = Destination.Terminal),
        )
        assertEquals(
            Board.NO_OPEN_PANES,
            Board.emptyMessage(Link.Connected, hasWorkspace = true, hasAnyPanes = false, destination = Destination.Terminal),
        )
        assertEquals(
            "No open editor panes.",
            Board.emptyMessage(Link.Connected, hasWorkspace = true, hasAnyPanes = true, destination = Destination.Editor),
        )
        assertEquals(
            "No open web panes.",
            Board.emptyMessage(Link.Connected, hasWorkspace = true, hasAnyPanes = true, destination = Destination.Web),
        )
        assertEquals(
            "No open terminal panes.",
            Board.emptyMessage(Link.Connected, hasWorkspace = true, hasAnyPanes = true, destination = Destination.Terminal),
        )
    }

    @Test
    fun keeping_the_shown_workspace_stops_an_earlier_one_from_taking_focus() {
        val state = ComputerState()
        val second = WorkspaceRow("w2", "Second", listOf(pane("p2", PaneKind.AGENT)))
        state.applyOverview(Overview(Link.Connected, listOf(second), problem = null))
        state.keepWhenNarrow("w2")
        state.autoFocus("p2")

        val first = WorkspaceRow("w1", "First", listOf(pane("p1", PaneKind.TERMINAL)))
        state.applyOverview(Overview(Link.Connected, listOf(first, second), problem = null))

        assertEquals("w2", state.workspaceId)
        assertEquals("w2", state.phoneWorkspaceId)
        assertEquals("p2", state.focusedPaneId)
        assertFalse(state.keyboardWithheld)
    }

    @Test
    fun selecting_the_open_workspace_keeps_focus_and_withheld_keyboard() {
        val state = ComputerState()
        state.selectWorkspace("w1")
        state.focusedPaneId = "p1"
        state.keyboardWithheld = true

        state.selectWorkspace("w1")

        assertEquals("w1", state.workspaceId)
        assertEquals("p1", state.focusedPaneId)
        assertTrue(state.keyboardWithheld)
    }

    @Test
    fun workspace_summary_uses_singular_at_one() {
        assertEquals("0 panes", workspaceSummary(panes = 0, waiting = 0))
        assertEquals("1 pane", workspaceSummary(panes = 1, waiting = 0))
        assertEquals("1 pane · 1 needs you", workspaceSummary(panes = 1, waiting = 1))
        assertEquals("2 panes · 1 needs you", workspaceSummary(panes = 2, waiting = 1))
        assertEquals("3 panes · 2 need you", workspaceSummary(panes = 3, waiting = 2))
    }

    @Test
    fun presenting_panes_drops_hidden_data_and_ignores_a_late_clear_from_an_older_board() {
        val state = ComputerState()
        val first = Any()
        val second = Any()
        state.data["p1"] = PaneData()
        state.data["p2"] = PaneData()

        assertTrue(state.present(setOf("p1"), first))
        assertEquals(setOf("p1"), state.shown)
        assertEquals(setOf("p1"), state.data.keys)

        state.data["p2"] = PaneData()
        assertTrue(state.present(setOf("p1", "p2"), second))
        assertEquals(setOf("p1", "p2"), state.shown)
        assertEquals(setOf("p1", "p2"), state.data.keys)

        assertFalse(state.present(emptySet(), first))
        assertEquals(setOf("p1", "p2"), state.shown)
        assertEquals(setOf("p1", "p2"), state.data.keys)

        assertTrue(state.present(emptySet(), second))
        assertTrue(state.shown.isEmpty())
        val drawn = state.data["p2"]
        assertTrue(state.present(setOf("p2"), Any()))
        assertSame(drawn, state.data["p2"])
        assertEquals(setOf("p2"), state.data.keys)
    }

    @Test
    fun drafts_and_places_of_closed_panes_are_dropped_only_when_connected() {
        val state = ComputerState()
        state.drafts.set("p1", TextFieldValue("still open"))
        state.drafts.set("p2", TextFieldValue("will close"))
        val first = state.transcript("p1")
        state.transcript("p2")

        for (link in listOf(Link.Connecting, Link.Disconnected("lost"), Link.AccessRefused("no"))) {
            state.applyOverview(Overview(link, emptyList(), null))
            assertEquals("still open", state.drafts["p1"].text)
            assertEquals("will close", state.drafts["p2"].text)
            assertEquals(setOf("p1", "p2"), state.transcripts.keys)
        }

        val open = WorkspaceRow("w1", "One", listOf(pane("p1", PaneKind.AGENT)))
        state.applyOverview(Overview(Link.Connected, listOf(open), null))
        assertEquals("still open", state.drafts["p1"].text)
        assertEquals("", state.drafts["p2"].text)
        assertEquals(mapOf("p1" to first), state.transcripts)

        state.applyOverview(Overview(Link.Connected, emptyList(), null))
        assertEquals("", state.drafts["p1"].text)
        assertTrue(state.transcripts.isEmpty())
    }

    @Test
    fun a_connection_is_made_again_only_after_it_was_let_go() {
        val link = ActivityLink()
        assertFalse(link.stop(changingConfigurations = true))
        assertFalse(link.stopped)

        // Back before the connection was let go: it is still there.
        assertTrue(link.stop(changingConfigurations = false))
        assertFalse(link.stop(changingConfigurations = false))
        assertFalse(link.start())
        assertFalse(link.stopped)

        assertTrue(link.stop(changingConfigurations = false))
        link.rest()
        assertTrue(link.rested)
        assertTrue(link.start())
        assertFalse(link.stopped)
        assertFalse(link.start())
    }

    @Test
    fun pause_keeps_the_screen_while_reconnecting_and_reloads_usage_when_connected() {
        val state = ComputerState()
        val workspace = WorkspaceRow("w1", "One", listOf(pane("p1", PaneKind.AGENT)))
        val connected = Overview(Link.Connected, listOf(workspace), problem = null)
        state.applyOverview(connected)
        state.data["p1"] = PaneData()
        state.drafts.set("p1", TextFieldValue("draft"))

        state.pause()
        assertFalse(state.usageAsked)
        // The workspaces stay on screen, which says that it is connecting.
        assertTrue(state.holdWhileResuming(Overview(Link.Connecting, emptyList(), null)))
        assertEquals(connected.copy(link = Link.Connecting), state.overview)
        // A pane that is left meanwhile keeps what it showed: nothing could fill it anew.
        state.present(setOf("p2"))
        assertTrue("p1" in state.data)
        assertEquals("draft", state.drafts["p1"].text)

        // Connected ends the hold and asks for usage again.
        assertFalse(state.holdWhileResuming(connected))
        assertTrue(state.applyOverview(connected))
        assertEquals("draft", state.drafts["p1"].text)

        // A real failure after pause is not hidden.
        state.pause()
        val failed = Overview(Link.Disconnected("unreachable"), emptyList(), null)
        assertFalse(state.holdWhileResuming(failed))
        state.applyOverview(failed)
        assertEquals(failed, state.overview)
        assertEquals("draft", state.drafts["p1"].text)

        // Clearing (forget / pair another) drops the resuming hold.
        state.pause()
        state.clear()
        assertFalse(state.holdWhileResuming(Overview(Link.Connecting, emptyList(), null)))
    }

    @Test
    fun connected_is_true_only_when_the_link_is_connected_and_false_while_paused() {
        val state = ComputerState()
        assertFalse(state.connected)
        val workspace = WorkspaceRow("w1", "One", listOf(pane("p1", PaneKind.AGENT)))
        val connected = Overview(Link.Connected, listOf(workspace), problem = null)
        state.applyOverview(connected)
        assertTrue(state.connected)

        state.pause()
        assertFalse(state.connected)

        state.applyOverview(Overview(Link.Disconnected("lost"), emptyList(), null))
        assertFalse(state.connected)
    }

    @Test
    fun writing_notice_stays_while_the_pane_is_shown_and_is_ignored_when_hidden() {
        val state = ComputerState()
        state.data["p1"] = PaneData()
        state.present(setOf("p1"))
        state.setWritingNotice("p1", "The writing could not be read.")
        assertEquals("The writing could not be read.", state.data["p1"]?.writingNotice)

        // Clearing always works; setting a notice for a pane off screen does nothing.
        state.setWritingNotice("p1", null)
        assertNull(state.data["p1"]?.writingNotice)
        state.present(emptySet())
        state.setWritingNotice("p1", "The writing could not be read.")
        assertNull(state.data["p1"]?.writingNotice)
    }

    @Test
    fun the_place_in_a_conversation_survives_a_change_of_pane() {
        val state = ComputerState()
        val first = state.transcript("p1")
        first.follow.paused()

        state.present(setOf("p1"))
        state.present(setOf("p2"))
        assertSame(first, state.transcript("p1"))
        assertFalse(first.follow.follows)
    }
}
