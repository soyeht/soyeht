package com.soyeht.next.android

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ComposerDraftsTest {
    @Test
    fun eachPaneKeepsItsOwnDraftAndEmptyOnesAreNotKept() {
        val drafts = ComposerDrafts()
        assertEquals(TextFieldValue(), drafts["a"])

        drafts.set("a", TextFieldValue("hello", TextRange(2, 5)))
        drafts.set("b", TextFieldValue("world", TextRange(5)))
        assertEquals(TextFieldValue("hello", TextRange(2, 5)), drafts["a"])
        assertEquals(TextFieldValue("world", TextRange(5)), drafts["b"])

        drafts.set("a", TextFieldValue(""))
        assertEquals(TextFieldValue(), drafts["a"])
        assertEquals(listOf("b", "world", "5", "5"), drafts.save())

        drafts.clear("b")
        assertTrue(drafts.save().isEmpty())
    }

    @Test
    fun saveAndRestoreKeepEveryPaneAndSelection() {
        val drafts = ComposerDrafts()
        drafts.set("a", TextFieldValue("first", TextRange(1, 4)))
        drafts.set("b", TextFieldValue("second", TextRange(6)))

        val restored = ComposerDrafts()
        restored.restore(drafts.save())
        assertEquals(TextFieldValue("first", TextRange(1, 4)), restored["a"])
        assertEquals(TextFieldValue("second", TextRange(6)), restored["b"])

        restored.clearAll()
        assertTrue(restored.save().isEmpty())
    }

    @Test
    fun aMessageThatComesBackLeavesTheCursorAndTheCompositionOnTheirWords() {
        val typed = TextFieldValue("next", TextRange(2), TextRange(0, 4))
        val merged = ComposerDrafts.withTextBefore(typed, "sent\nnext")
        assertEquals(TextFieldValue("sent\nnext", TextRange(7), TextRange(5, 9)), merged)
        assertEquals(TextFieldValue("sent", TextRange(4)), ComposerDrafts.withTextBefore(TextFieldValue("      "), "sent"))
    }

    @Test
    fun restoreClampsOutOfRangeSelectionAndDropsEmptyEntries() {
        val drafts = ComposerDrafts()
        drafts.restore(listOf("a", "hi", "99", "-3", "b", "", "0", "0"))
        assertEquals(TextFieldValue("hi", TextRange(2, 0)), drafts["a"])
        assertEquals(TextFieldValue(), drafts["b"])
    }

    @Test
    fun retainKeepsOnlyOpenPanesWithoutBumpingGeneration() {
        val drafts = ComposerDrafts()
        drafts.set("a", TextFieldValue("keep"))
        drafts.set("b", TextFieldValue("drop"))
        drafts.set("c", TextFieldValue("also"))
        val generation = drafts.generation

        drafts.retain(setOf("a", "c"))

        assertEquals("keep", drafts["a"].text)
        assertEquals("", drafts["b"].text)
        assertEquals("also", drafts["c"].text)
        assertEquals(generation, drafts.generation)
    }

    @Test
    fun setIgnoresPanesPrunedByRetainUntilClearAll() {
        val drafts = ComposerDrafts()
        drafts.set("a", TextFieldValue("keep"))
        drafts.set("b", TextFieldValue("drop"))
        drafts.retain(setOf("a"))

        drafts.set("b", TextFieldValue("late handwriting"))
        assertEquals(TextFieldValue(), drafts["b"])
        assertEquals(listOf("a", "keep", "0", "0"), drafts.save())

        drafts.set("a", TextFieldValue("updated"))
        assertEquals("updated", drafts["a"].text)

        drafts.clearAll()
        drafts.set("b", TextFieldValue("new computer"))
        assertEquals("new computer", drafts["b"].text)
    }

    @Test
    fun saveBoundsTotalCharactersKeepingShorterWholeDraftsFirst() {
        val limit = ComposerDrafts.MAX_SAVED_CHARS
        val drafts = ComposerDrafts()
        drafts.set("huge", TextFieldValue("h".repeat(limit + 1)))
        drafts.set("small", TextFieldValue("short", TextRange(1, 4)))
        drafts.set("medium", TextFieldValue("m".repeat(limit - 5)))

        val restored = ComposerDrafts()
        restored.restore(drafts.save())

        assertEquals(TextFieldValue("short", TextRange(1, 4)), restored["small"])
        assertEquals("m".repeat(limit - 5), restored["medium"].text)
        assertEquals(TextFieldValue(), restored["huge"])
        assertEquals(limit + 1, drafts["huge"].text.length)
    }

    @Test
    fun saveDropsDraftThatWouldExceedLimitWithoutTruncating() {
        val half = ComposerDrafts.MAX_SAVED_CHARS / 2
        val drafts = ComposerDrafts()
        drafts.set("first", TextFieldValue("a".repeat(half)))
        drafts.set("second", TextFieldValue("b".repeat(half + 1)))

        val restored = ComposerDrafts()
        restored.restore(drafts.save())

        assertEquals("a".repeat(half), restored["first"].text)
        assertEquals(TextFieldValue(), restored["second"])
    }
}
