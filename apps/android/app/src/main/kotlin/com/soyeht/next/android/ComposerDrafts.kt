package com.soyeht.next.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import java.io.IOException

/**
 * The unsent message of each agent pane, held outside the composer so a pane change, a lost
 * connection, or a recreated screen does not lose what the person typed. Empty drafts are not kept.
 */
class ComposerDrafts internal constructor(
    private val file: SealedFile?,
    private val io: (() -> Unit) -> Unit,
) {
    constructor() : this(null, { it() })

    private val values = mutableStateMapOf<String, TextFieldValue>()
    private var openPanes: Set<String>? = null
    private var lastPersisted: List<String>? = null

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
        lastPersisted = emptyList()
        file?.let { store -> io { store.forget() } }
    }

    internal fun load(post: (() -> Unit) -> Unit) {
        val store = file ?: return
        val token = generation
        io {
            val loaded = when (val result = store.load()) {
                is SealedLoad.Loaded -> unpack(result.text)
                else -> emptyList()
            }
            post {
                if (generation != token) return@post
                lastPersisted = loaded
                restore(loaded, overwrite = false)
            }
        }
    }

    internal fun persist() {
        val store = file ?: return
        val snapshot = save()
        if (snapshot == lastPersisted) return
        lastPersisted = snapshot
        io {
            if (snapshot.isEmpty()) {
                store.forget()
            } else {
                try {
                    store.save(pack(snapshot))
                } catch (_: IOException) {
                    // ignored: drafts stay in memory and are written on the next flush
                }
            }
        }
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

    fun restore(saved: List<String>) = restore(saved, overwrite = true)

    private fun restore(saved: List<String>, overwrite: Boolean) {
        var index = 0
        while (index + FIELDS <= saved.size) {
            val paneId = saved[index]
            val text = saved[index + 1]
            val start = saved[index + 2].toIntOrNull()?.coerceIn(0, text.length) ?: text.length
            val end = saved[index + 3].toIntOrNull()?.coerceIn(0, text.length) ?: start
            if (overwrite || paneId !in values) {
                set(paneId, TextFieldValue(text, TextRange(start, end)))
            }
            index += FIELDS
        }
    }

    companion object {
        private val EMPTY = TextFieldValue()
        private const val FIELDS = 4
        internal const val MAX_SAVED_CHARS = 100_000

        internal fun pack(saved: List<String>): String =
            saved.joinToString("") { "${it.length}:$it" }

        internal fun unpack(text: String): List<String> = buildList {
            var index = 0
            while (index < text.length) {
                val sep = text.indexOf(':', index)
                if (sep < 0) return emptyList()
                val len = text.substring(index, sep).toIntOrNull() ?: return emptyList()
                if (len < 0 || len > text.length - sep - 1) return emptyList()
                val end = sep + 1 + len
                add(text.substring(sep + 1, end))
                index = end
            }
        }

        /** [text] is what [typed] holds with more before it: the cursor and what the keyboard composes stay on their words. */
        fun withTextBefore(typed: TextFieldValue, text: String): TextFieldValue {
            if (typed.text.isBlank()) return TextFieldValue(text, TextRange(text.length))
            val by = text.length - typed.text.length
            fun moved(range: TextRange) = TextRange(range.start + by, range.end + by)
            return TextFieldValue(text, moved(typed.selection), typed.composition?.let(::moved))
        }
    }
}
