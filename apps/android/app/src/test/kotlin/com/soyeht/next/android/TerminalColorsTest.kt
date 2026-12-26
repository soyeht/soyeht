package com.soyeht.next.android

import android.view.KeyCharacterMap
import androidx.compose.ui.graphics.Color
import com.soyeht.next.android.theme.Palettes
import com.soyeht.next.android.theme.resolve
import com.soyeht.next.android.ui.SoftInputKind
import com.soyeht.next.android.ui.TerminalInput
import com.soyeht.next.android.ui.softTerminalInput
import com.soyeht.next.android.ui.terminalKeyInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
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
        assertNull(terminalKeyInput(null, 0, dead, control = true, alt = false, shift = false))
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
}
