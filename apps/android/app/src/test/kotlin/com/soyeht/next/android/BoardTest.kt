package com.soyeht.next.android

import androidx.compose.ui.text.input.TextFieldValue
import androidx.lifecycle.SavedStateHandle
import com.soyeht.next.android.ui.Board
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import com.soyeht.next.android.ui.TranscriptFollow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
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
        state.shown = setOf("p1")
        state.usageAsked = true
        state.data["p1"] = PaneData()
        state.drafts.set("p1", TextFieldValue("hello"))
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
        assertTrue(state.shown.isEmpty())
        assertFalse(state.usageAsked)
        assertTrue(state.data.isEmpty())
        assertEquals("", state.drafts["p1"].text)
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
        follow.sent("first")
        assertFalse(follow.follows)

        follow.atEnd()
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

        val restored = ComputerState(handle)
        assertEquals("w2", restored.workspaceId)
        assertEquals("w2", restored.phoneWorkspaceId)
        assertEquals("p2", restored.focusedPaneId)
        assertEquals(Destination.Terminal, restored.destination)
        assertFalse(restored.appBarOpen)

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
}
