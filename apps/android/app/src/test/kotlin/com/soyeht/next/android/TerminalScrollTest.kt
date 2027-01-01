package com.soyeht.next.android

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import com.soyeht.next.android.ui.ScrollTarget
import com.soyeht.next.android.ui.TerminalHistoryScroll
import com.soyeht.next.android.ui.TranscriptFollow
import com.soyeht.next.android.ui.cursorVisible
import com.soyeht.next.android.ui.postScrollTarget
import com.soyeht.next.android.ui.preScrollTarget
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.soyeht_android.TerminalScroll

class TerminalScrollTest {
    @Test
    fun preScrollTakesUpwardDragOnlyWhileShowingHistory() {
        assertEquals(ScrollTarget.Grid, preScrollTarget(deltaY = 20f, scrolledBack = false))
        assertEquals(ScrollTarget.Grid, preScrollTarget(deltaY = -20f, scrolledBack = false))
        assertEquals(ScrollTarget.Grid, preScrollTarget(deltaY = 20f, scrolledBack = true))
        assertEquals(ScrollTarget.History, preScrollTarget(deltaY = -20f, scrolledBack = true))
        assertEquals(ScrollTarget.Grid, preScrollTarget(deltaY = 0f, scrolledBack = true))
    }

    @Test
    fun postScrollSkipsUpwardPlainShellDragsAndAllProgramFlings() {
        assertEquals(ScrollTarget.Grid, postScrollTarget(availableY = 0f, takesWheel = false, fromFling = false))
        assertEquals(ScrollTarget.History, postScrollTarget(availableY = 12f, takesWheel = false, fromFling = false))
        assertEquals(ScrollTarget.History, postScrollTarget(availableY = 12f, takesWheel = false, fromFling = true))
        assertEquals(ScrollTarget.Grid, postScrollTarget(availableY = -12f, takesWheel = false, fromFling = false))
        assertEquals(ScrollTarget.Grid, postScrollTarget(availableY = -12f, takesWheel = false, fromFling = true))
        assertEquals(ScrollTarget.History, postScrollTarget(availableY = 12f, takesWheel = true, fromFling = false))
        assertEquals(ScrollTarget.History, postScrollTarget(availableY = -12f, takesWheel = true, fromFling = false))
        assertEquals(ScrollTarget.Grid, postScrollTarget(availableY = 12f, takesWheel = true, fromFling = true))
        assertEquals(ScrollTarget.Grid, postScrollTarget(availableY = -12f, takesWheel = true, fromFling = true))
    }

    @Test
    fun nestedScrollConsumesOnlyTakenLinesRestoresFollowAndNeverFlingsPrograms() {
        val follow = TranscriptFollow()
        var returnedToLive = 0
        val scroll = TerminalHistoryScroll(follow).apply {
            cellHeight = 20f
            onReturnToLive = {
                returnedToLive += 1
                follow.atEnd()
            }
        }
        val calls = mutableListOf<Pair<Float, Boolean>>()
        scroll.onScroll = { lines, allowProgram ->
            calls += lines to allowProgram
            if (lines > 0f) TerminalScroll(1f, true) else TerminalScroll(-1f, false)
        }

        // Dragging down while grid still has room: pre-scroll leaves it to the grid.
        assertEquals(Offset.Zero, scroll.onPreScroll(Offset(0f, 40f), NestedScrollSource.UserInput))
        assertTrue(calls.isEmpty())

        // Dragging up on a live plain shell: post-scroll does not call the core.
        assertEquals(Offset.Zero, scroll.onPostScroll(Offset.Zero, Offset(0f, -40f), NestedScrollSource.UserInput))
        assertTrue(calls.isEmpty())

        // Grid reaches top and leaves +100 px, history takes 1 line (+20 px): pauses follow and consumes only 20 px.
        assertEquals(Offset(0f, 20f), scroll.onPostScroll(Offset(0f, 20f), Offset(0f, 100f), NestedScrollSource.UserInput))
        assertEquals(listOf(5f to true), calls)
        assertTrue(scroll.scrolledBack)
        assertFalse(follow.follows)

        // Dragging up by 5 lines with 1 line in history: pre-scroll consumes only -20 px and restores follow.
        assertEquals(Offset(0f, -20f), scroll.onPreScroll(Offset(0f, -100f), NestedScrollSource.UserInput))
        assertEquals(listOf(5f to true, -5f to true), calls)
        assertFalse(scroll.scrolledBack)
        assertEquals(1, returnedToLive)
        assertTrue(follow.follows)

        // Now back at the live screen: next upward drag goes to the grid.
        assertEquals(Offset.Zero, scroll.onPreScroll(Offset(0f, -20f), NestedScrollSource.UserInput))
        assertEquals(2, calls.size)

        // Sideways drag is never taken by history.
        assertEquals(Offset.Zero, scroll.onPostScroll(Offset(30f, 0f), Offset(10f, 0f), NestedScrollSource.UserInput))
        assertEquals(2, calls.size)

        // Program taking the wheel: drag goes through, fling consumes nothing and never calls the core.
        scroll.takesWheel = true
        assertEquals(Offset.Zero, scroll.onPostScroll(Offset.Zero, Offset(0f, 40f), NestedScrollSource.SideEffect))
        assertEquals(Offset.Zero, scroll.onPostScroll(Offset.Zero, Offset(0f, -40f), NestedScrollSource.SideEffect))
        assertEquals(2, calls.size)
        scroll.onScroll = { lines, allowProgram ->
            calls += lines to allowProgram
            TerminalScroll(lines, false)
        }
        assertEquals(Offset(0f, -40f), scroll.onPostScroll(Offset.Zero, Offset(0f, -40f), NestedScrollSource.UserInput))
        assertEquals(3, calls.size)
        assertEquals(-2f to true, calls.last())
    }

    @Test
    fun scrollingDownPastUpperCursorPausesFollowUntilCursorReturns() {
        assertFalse(cursorVisible(0, viewportHeight = 0, cursorTop = 0, cursorBottom = 20))
        assertTrue(cursorVisible(0, viewportHeight = 400, cursorTop = 40, cursorBottom = 60))
        assertFalse(cursorVisible(100, viewportHeight = 400, cursorTop = 40, cursorBottom = 60))
        assertFalse(cursorVisible(0, viewportHeight = 400, cursorTop = 780, cursorBottom = 800))

        val follow = TranscriptFollow()
        val scroll = TerminalHistoryScroll(follow)
        scroll.onViewport(atBottom = false, cursorShown = true)

        scroll.onPostScroll(Offset(0f, -100f), Offset.Zero, NestedScrollSource.UserInput)
        assertFalse(follow.follows)
        scroll.onViewport(atBottom = false, cursorShown = false)
        assertFalse(follow.follows)

        // Reaching the bottom while an upper cursor is off-screen must not re-arm follow.
        scroll.onViewport(atBottom = true, cursorShown = false)
        assertFalse(follow.follows)

        // Scrolling back up until the cursor is visible re-arms follow.
        scroll.onViewport(atBottom = false, cursorShown = true)
        assertTrue(follow.follows)
    }

    @Test
    fun syncedScrollbackPausesFreshFollowUntilCursorIsShown() {
        val follow = TranscriptFollow()
        val scroll = TerminalHistoryScroll(follow).apply {
            cellHeight = 20f
            onScroll = { _, _ -> TerminalScroll(-1f, false) }
            onReturnToLive = {
                if (cursorVisible(0, viewportHeight = 400, cursorTop = 780, cursorBottom = 800)) {
                    follow.atEnd()
                }
            }
        }
        scroll.syncScrolledBack(true)
        assertTrue(scroll.scrolledBack)
        assertFalse(follow.follows)

        scroll.onPreScroll(Offset(0f, -20f), NestedScrollSource.UserInput)
        assertFalse(scroll.scrolledBack)
        assertFalse(follow.follows)
    }

    @Test
    fun shortUpwardScrollAndReturnToBottomRearmsFollow() {
        val follow = TranscriptFollow()
        val scroll = TerminalHistoryScroll(follow)
        scroll.onViewport(atBottom = true, cursorShown = true)

        scroll.onPostScroll(Offset(0f, 40f), Offset.Zero, NestedScrollSource.UserInput)
        scroll.onViewport(atBottom = false, cursorShown = true)
        assertFalse(follow.follows)

        scroll.onPostScroll(Offset(0f, -40f), Offset.Zero, NestedScrollSource.UserInput)
        scroll.onViewport(atBottom = true, cursorShown = true)
        assertTrue(follow.follows)
    }
}
