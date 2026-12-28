package com.soyeht.next.android.ui

import android.os.SystemClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.remember

/**
 * Decides whether a press on an approval card may answer its request: the card must still show that
 * request, have been on screen for [armsMillis] on a monotonic clock, and not already have an answer in flight.
 */
internal class ApprovalGuard(private val armsMillis: Long) {
    private var shownId: String? = null
    private var shownAtMs: Long = 0L

    /** Records when [requestId] first appeared; redrawing the same request keeps its start time. */
    fun shown(requestId: String, nowMs: Long) {
        if (shownId != requestId) {
            shownId = requestId
            shownAtMs = nowMs
        }
    }

    /** Whether a press for [requestId] at [nowMs] may send an answer. */
    fun accepts(requestId: String, answered: Boolean, nowMs: Long): Boolean =
        !answered && shownId == requestId && nowMs - shownAtMs >= armsMillis
}

/**
 * Shared guard for any card that answers a request, a folder or a device. Keys the card by [requestId]
 * so a press started on one request never answers another, and ignores presses until [armsMillis] has
 * passed on screen without disabling buttons or redrawing when the window ends.
 */
@Composable
internal fun ApprovalCard(
    requestId: String,
    armsMillis: Long,
    answered: Boolean,
    content: @Composable (onAnswer: (() -> Unit) -> Unit) -> Unit,
) {
    key(requestId) {
        val guard = remember(requestId, armsMillis) { ApprovalGuard(armsMillis) }
        SideEffect { guard.shown(requestId, SystemClock.uptimeMillis()) }
        content { action ->
            if (guard.accepts(requestId, answered, SystemClock.uptimeMillis())) {
                action()
            }
        }
    }
}
