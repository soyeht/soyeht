package com.soyeht.next.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue

/**
 * The unsent message of each agent pane, held outside the composer so a pane change, a lost
 * connection, or a recreated screen does not lose what the person typed. Empty drafts are not kept.
 */
class ComposerDrafts {
    private val values = mutableStateMapOf<String, TextFieldValue>()
    private var openPanes: Set<String>? = null

    /** Changes when every draft goes, so that writing still being read for another computer is not put here. */
    var generation by mutableIntStateOf(0)
        private set

    operator fun get(paneId: String): TextFieldValue = values[paneId] ?: EMPTY

    fun set(paneId: String, value: TextFieldValue) {
        val open = openPanes
        if (open != null && paneId !in open) return
        if (value.text.isEmpty()) values.remove(paneId) else values[paneId] = value
    }

    fun clear(paneId: String) {
        values.remove(paneId)
    }

    fun retain(paneIds: Set<String>) {
        openPanes = paneIds.toSet()
        values.keys.retainAll(paneIds)
    }

    fun clearAll() {
        openPanes = null
        values.clear()
        generation += 1
    }

    /**
     * Flat `(paneId, text, start, end)` tuples for saved instance state.
     *
     * Android caps saved instance state transactions at roughly 1 MB across the whole app;
     * saving unbounded drafts can crash the process. Keep whole drafts only so a restored
     * message is never silently truncated, taking shorter drafts first so one huge paste
     * does not crowd out the rest.
     */
    fun save(): List<String> = buildList {
        var used = 0
        for ((paneId, value) in values.entries.sortedBy { it.value.text.length }) {
            val length = value.text.length
            if (length > MAX_SAVED_CHARS - used) break
            used += length
            add(paneId)
            add(value.text)
            add(value.selection.start.toString())
            add(value.selection.end.toString())
        }
    }

    fun restore(saved: List<String>) {
        var index = 0
        while (index + FIELDS <= saved.size) {
            val paneId = saved[index]
            val text = saved[index + 1]
            val start = saved[index + 2].toIntOrNull()?.coerceIn(0, text.length) ?: text.length
            val end = saved[index + 3].toIntOrNull()?.coerceIn(0, text.length) ?: start
            set(paneId, TextFieldValue(text, TextRange(start, end)))
            index += FIELDS
        }
    }

    companion object {
        private val EMPTY = TextFieldValue()
        private const val FIELDS = 4
        internal const val MAX_SAVED_CHARS = 100_000

        /** [text] is what [typed] holds with more before it: the cursor and what the keyboard composes stay on their words. */
        fun withTextBefore(typed: TextFieldValue, text: String): TextFieldValue {
            if (typed.text.isBlank()) return TextFieldValue(text, TextRange(text.length))
            val by = text.length - typed.text.length
            fun moved(range: TextRange) = TextRange(range.start + by, range.end + by)
            return TextFieldValue(text, moved(typed.selection), typed.composition?.let(::moved))
        }
    }
}
