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
}
