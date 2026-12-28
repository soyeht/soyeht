package com.soyeht.next.android

import com.soyeht.next.android.ui.ApprovalGuard
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ApprovalGuardTest {
    @Test
    fun ignoresPressBeforeArmingWindowAndAcceptsOnceArmed() {
        val guard = ApprovalGuard(ARMS_MS)
        guard.shown("req-1", 1000L)
        assertFalse(guard.accepts("req-1", answered = false, nowMs = 1000L))
        assertFalse(guard.accepts("req-1", answered = false, nowMs = 1000L + ARMS_MS - 1L))
        assertTrue(guard.accepts("req-1", answered = false, nowMs = 1000L + ARMS_MS))
    }

    @Test
    fun redrawingSameRequestDoesNotRestartArmingWindow() {
        val guard = ApprovalGuard(ARMS_MS)
        guard.shown("req-1", 1000L)
        guard.shown("req-1", 1000L + ARMS_MS - 50L)
        assertTrue(guard.accepts("req-1", answered = false, nowMs = 1000L + ARMS_MS))
    }

    @Test
    fun replacingRequestResetsArmingWindowAndRejectsPreviousRequestId() {
        val guard = ApprovalGuard(ARMS_MS)
        guard.shown("req-1", 1000L)
        guard.shown("req-2", 2000L)
        assertFalse(guard.accepts("req-1", answered = false, nowMs = 3000L))
        assertFalse(guard.accepts("req-2", answered = false, nowMs = 2000L + ARMS_MS - 1L))
        assertTrue(guard.accepts("req-2", answered = false, nowMs = 2000L + ARMS_MS))
    }

    @Test
    fun rejectsPressWhileAnsweredAndAcceptsAgainAfterFailure() {
        val guard = ApprovalGuard(ARMS_MS)
        guard.shown("req-1", 1000L)
        val armedAt = 1000L + ARMS_MS
        assertFalse(guard.accepts("req-1", answered = true, nowMs = armedAt))
        assertTrue(guard.accepts("req-1", answered = false, nowMs = armedAt))
    }

    @Test
    fun returningToOldRequestOnFreshCardArmsAgain() {
        val first = ApprovalGuard(ARMS_MS)
        first.shown("req-1", 1000L)
        assertTrue(first.accepts("req-1", answered = false, nowMs = 1000L + ARMS_MS))
        val returned = ApprovalGuard(ARMS_MS)
        returned.shown("req-1", 5000L)
        assertFalse(returned.accepts("req-1", answered = false, nowMs = 5000L + ARMS_MS - 1L))
        assertTrue(returned.accepts("req-1", answered = false, nowMs = 5000L + ARMS_MS))
    }

    @Test
    fun rejectsPressBeforeCardIsShownOrBeforeShownTimestamp() {
        val guard = ApprovalGuard(ARMS_MS)
        assertFalse(guard.accepts("req-1", answered = false, nowMs = 5000L))
        guard.shown("req-1", 2000L)
        assertFalse(guard.accepts("req-1", answered = false, nowMs = 1999L))
    }

    private companion object {
        const val ARMS_MS = 300L
    }
}
