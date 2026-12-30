package com.soyeht.next.android

import android.view.KeyCharacterMap
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import com.soyeht.next.android.theme.Palettes
import com.soyeht.next.android.theme.resolve
import com.soyeht.next.android.ui.SOFT_INPUT_FILLER
import com.soyeht.next.android.ui.SOFT_INPUT_LIMIT
import com.soyeht.next.android.ui.SoftInputDiff
import com.soyeht.next.android.ui.SoftInputKind
import com.soyeht.next.android.ui.TerminalInput
import com.soyeht.next.android.ui.releasesArmedControl
import com.soyeht.next.android.ui.softBuffer
import com.soyeht.next.android.ui.softInputDiff
import com.soyeht.next.android.ui.softTerminalInput
import com.soyeht.next.android.ui.terminalKeyInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.soyeht_android.TermColor
import uniffi.soyeht_android.TerminalKey

class TerminalColorsTest {
    private val palette = Palettes.milk
    private val foreground = Color(palette.ink)
    private val background = Color(palette.well)

    private fun resolved(color: TermColor) = resolve(color, palette, foreground, background)

    @Test
    fun theSixteenIndexedColorsAreTheThemesAnsiSlots() {
        for (index in 0 until 16) {
            assertEquals(Color(palette.ansi[index]), resolved(TermColor.Indexed(index.toUByte())))
        }
    }

    @Test
    fun theDefaultsAreTheThemesInkAndWell() {
        assertEquals(foreground, resolved(TermColor.DefaultForeground))
        assertEquals(background, resolved(TermColor.DefaultBackground))
    }

    @Test
    fun anRgbColorIsItself() {
        assertEquals(Color(1, 2, 3), resolved(TermColor.Rgb(1u, 2u, 3u)))
    }

    @Test
    fun hardwareControlAndAltKeysUseTheUnmodifiedCharacterAndForwardNamedModifiers() {
        assertEquals(
            TerminalInput.Press(TerminalKey.Character("c"), control = true),
            terminalKeyInput(null, 0, 'c'.code, control = true, alt = false, shift = false),
        )
        assertEquals(
            TerminalInput.Press(TerminalKey.Character("b"), alt = true),
            terminalKeyInput(null, 0, 'b'.code, control = false, alt = true, shift = false),
        )
        assertEquals(
            TerminalInput.Press(TerminalKey.Tab, shift = true),
            terminalKeyInput(TerminalKey.Tab, 0, 0, control = false, alt = false, shift = true),
        )
        assertEquals(
            TerminalInput.Press(TerminalKey.Left, alt = true),
            terminalKeyInput(TerminalKey.Left, 0, 0, control = false, alt = true, shift = false),
        )
        assertEquals(
            TerminalInput.Press(TerminalKey.Backspace, alt = true),
            terminalKeyInput(
                TerminalKey.Backspace,
                0,
                0,
                control = false,
                alt = true,
                shift = false,
            ),
        )
    }

    @Test
    fun altGrCharactersAreTypedAndADeadKeyWaitsForItsCharacter() {
        assertEquals(
            TerminalInput.Type('a'.code),
            terminalKeyInput(null, 'a'.code, 'a'.code, control = false, alt = false, shift = false),
        )
        assertEquals(
            TerminalInput.Type('@'.code),
            terminalKeyInput(null, '@'.code, 'q'.code, control = true, alt = true, shift = false),
        )
        assertEquals(
            TerminalInput.Type('@'.code),
            terminalKeyInput(null, '@'.code, 'q'.code, control = false, alt = true, shift = false),
        )
        val dead = KeyCharacterMap.COMBINING_ACCENT or '^'.code
        assertEquals(
            TerminalInput.Accent('^'.code),
            terminalKeyInput(null, dead, dead, control = false, alt = false, shift = false),
        )
        assertEquals(
            TerminalInput.Accent('^'.code),
            terminalKeyInput(null, dead, '+'.code, control = true, alt = true, shift = false),
        )
        val ctrlCaret = TerminalInput.Press(TerminalKey.Character("^"), control = true)
        assertEquals(
            ctrlCaret,
            terminalKeyInput(null, dead, dead, control = true, alt = false, shift = false),
        )
        assertTrue(releasesArmedControl(ctrlCaret))
        assertEquals(
            ctrlCaret,
            terminalKeyInput(null, 0, dead, control = true, alt = false, shift = false),
        )
        assertEquals(
            TerminalInput.Press(TerminalKey.Character("^"), alt = true),
            terminalKeyInput(null, dead, dead, control = false, alt = true, shift = false),
        )
        assertNull(
            terminalKeyInput(
                null,
                0,
                KeyCharacterMap.COMBINING_ACCENT,
                control = true,
                alt = false,
                shift = false,
            ),
        )
    }

    @Test
    fun aCharacterWithAltAlreadySaysThatShiftIsHeld() {
        for (character in "B>") {
            assertEquals(
                TerminalInput.Press(TerminalKey.Character(character.toString()), alt = true),
                terminalKeyInput(null, 0, character.code, control = false, alt = true, shift = true),
            )
        }
        // A keyboard that gives the plain character with Control and Alt held is not AltGr.
        assertEquals(
            TerminalInput.Press(TerminalKey.Character(" "), control = true, alt = true),
            terminalKeyInput(null, 32, 32, control = true, alt = true, shift = false),
        )
    }

    @Test
    fun softKeyboardMultiCharTextIsTypedAndOnlyLineBreaksArePasted() {
        assertNull(softTerminalInput("", control = false))
        assertEquals(SoftInputKind.Type, softTerminalInput("a", control = false))
        assertEquals(SoftInputKind.ControlKey, softTerminalInput("c", control = true))
        assertEquals(SoftInputKind.Type, softTerminalInput("hello", control = false))
        assertEquals(SoftInputKind.Type, softTerminalInput("😀", control = false))
        assertEquals(SoftInputKind.Type, softTerminalInput("hello", control = true))
        assertEquals(SoftInputKind.Enter, softTerminalInput("\n", control = false))
        assertEquals(SoftInputKind.Paste, softTerminalInput("first\nsecond", control = false))
        assertEquals(SoftInputKind.Paste, softTerminalInput("first\rsecond", control = true))
    }

    @Test
    fun softInputDiffHandlesTypingRapidEditsBackspacesWordReplacementEmojiAndCursorMoves() {
        val start = softBuffer()

        // A single letter, then a second edit containing the first.
        val first = softInputDiff(start, softBuffer("${SOFT_INPUT_FILLER}a"), control = false)
        assertEquals(
            SoftInputDiff(0, "a", SoftInputKind.Type, softBuffer("${SOFT_INPUT_FILLER}a")),
            first,
        )
        val second = softInputDiff(
            first.held,
            softBuffer("${SOFT_INPUT_FILLER}ab"),
            control = false,
        )
        assertEquals(
            SoftInputDiff(0, "b", SoftInputKind.Type, softBuffer("${SOFT_INPUT_FILLER}ab")),
            second,
        )

        // Backspace on typed text.
        val back = softInputDiff(
            second.held,
            softBuffer("${SOFT_INPUT_FILLER}a"),
            control = false,
        )
        assertEquals(
            SoftInputDiff(1, "", null, softBuffer("${SOFT_INPUT_FILLER}a")),
            back,
        )

        // Backspace on the filler alone sends one Backspace and restores the filler.
        val fillerBack = softInputDiff(start, TextFieldValue("", TextRange(0)), control = false)
        assertEquals(SoftInputDiff(1, "", null, start), fillerBack)

        // Backspace with Ctrl armed sends Ctrl+Backspace; a replacement with text does not.
        val ctrlFillerBack = softInputDiff(start, TextFieldValue("", TextRange(0)), control = true)
        assertEquals(
            SoftInputDiff(1, "", null, start, controlBackspace = true),
            ctrlFillerBack,
        )
        val ctrlCharBack = softInputDiff(
            second.held,
            softBuffer("${SOFT_INPUT_FILLER}a"),
            control = true,
        )
        assertEquals(
            SoftInputDiff(
                1,
                "",
                null,
                softBuffer("${SOFT_INPUT_FILLER}a"),
                controlBackspace = true,
            ),
            ctrlCharBack,
        )
        val ctrlReplaced = softInputDiff(
            softBuffer("${SOFT_INPUT_FILLER}teh"),
            softBuffer("${SOFT_INPUT_FILLER}the"),
            control = true,
        )
        assertFalse(ctrlReplaced.controlBackspace)

        // A word replaced sends Backspaces first, then the replacement suffix.
        val replaced = softInputDiff(
            softBuffer("${SOFT_INPUT_FILLER}teh"),
            softBuffer("${SOFT_INPUT_FILLER}the"),
            control = false,
        )
        assertEquals(
            SoftInputDiff(2, "he", SoftInputKind.Type, softBuffer("${SOFT_INPUT_FILLER}the")),
            replaced,
        )

        // Deleting a supplementary code point (emoji above U+FFFF) sends one Backspace.
        val emojiBack = softInputDiff(
            softBuffer("${SOFT_INPUT_FILLER}😀"),
            start,
            control = false,
        )
        assertEquals(SoftInputDiff(1, "", null, start), emojiBack)

        // Replacing an emoji sharing a high surrogate keeps surrogate pairs intact.
        val emojiSwap = softInputDiff(
            softBuffer("${SOFT_INPUT_FILLER}😀"),
            softBuffer("${SOFT_INPUT_FILLER}😁"),
            control = false,
        )
        assertEquals(
            SoftInputDiff(1, "😁", SoftInputKind.Type, softBuffer("${SOFT_INPUT_FILLER}😁")),
            emojiSwap,
        )

        // A line break, paste, or exceeding the buffer limit resets to the filler alone.
        val enter = softInputDiff(
            softBuffer("${SOFT_INPUT_FILLER}ls"),
            softBuffer("${SOFT_INPUT_FILLER}ls\n"),
            control = false,
        )
        assertEquals(SoftInputDiff(0, "\n", SoftInputKind.Enter, start), enter)

        val paste = softInputDiff(
            softBuffer("${SOFT_INPUT_FILLER}a"),
            softBuffer("${SOFT_INPUT_FILLER}a1\n2"),
            control = false,
        )
        assertEquals(SoftInputDiff(0, "1\n2", SoftInputKind.Paste, start), paste)

        val overLimit = softInputDiff(
            softBuffer(SOFT_INPUT_FILLER + "a".repeat(SOFT_INPUT_LIMIT - 1)),
            softBuffer(SOFT_INPUT_FILLER + "a".repeat(SOFT_INPUT_LIMIT)),
            control = false,
        )
        assertEquals(SoftInputDiff(0, "a", SoftInputKind.Type, start), overLimit)

        // Moving only the cursor sends nothing and puts the cursor back at the end.
        val cursorMoved = softInputDiff(
            second.held,
            second.held.copy(selection = TextRange(1)),
            control = false,
        )
        assertEquals(SoftInputDiff(0, "", null, second.held), cursorMoved)
    }

    @Test
    fun anAccentAndAnIgnoredKeyLeaveTheControlOfTheKeyRowOn() {
        assertTrue(releasesArmedControl(TerminalInput.Press(TerminalKey.Enter, control = true)))
        assertTrue(releasesArmedControl(TerminalInput.Type('@'.code)))
        assertFalse(releasesArmedControl(TerminalInput.Accent('^'.code)))
        assertFalse(releasesArmedControl(null))
    }
}
