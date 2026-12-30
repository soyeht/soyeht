package com.soyeht.next.android.ui

import android.view.KeyCharacterMap
import android.view.KeyEvent as AndroidKeyEvent
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.utf16CodePoint
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.*
import com.soyeht.next.android.AppModel
import com.soyeht.next.android.eink.ScreenRefresh
import com.soyeht.next.android.theme.LocalMetrics
import com.soyeht.next.android.theme.LocalRoles
import com.soyeht.next.android.theme.PaneInterior
import com.soyeht.next.android.theme.Radius
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import uniffi.soyeht_android.PaneRow
import uniffi.soyeht_android.TerminalKey

/**
 * The inside of a terminal pane: the computer's screen, and under it the keys a soft keyboard does not have. The
 * pane that has the focus takes the keyboard. On e-ink its output also drives the panel's refresh (ADR 0155).
 */
@Composable
fun TerminalBody(model: AppModel, row: PaneRow, focused: Boolean, modifier: Modifier = Modifier) {
    val roles = LocalRoles.current
    val metrics = LocalMetrics.current
    val view = LocalView.current
    val refresh = remember(view) { ScreenRefresh.forView(view) }
    val frame = model.data(row.paneId).terminal
    // The refresh follows the pane the person types in: two terminals would fight over the panel's mode.
    TerminalRefresh(if (focused) frame else null, refresh, metrics.eink && focused)
    var control by remember { mutableStateOf(false) }
    var keyboardRequests by remember { mutableIntStateOf(0) }
    // Forget armed Ctrl and old soft-keyboard taps once focus leaves this pane.
    LaunchedEffect(focused) {
        if (!focused) {
            control = false
            keyboardRequests = 0
        }
    }
    // Like the conversation of an agent: the end stays in view until the person scrolls back, and again once they type.
    val follow = remember(frame == null) { TranscriptFollow() }
    val vertical = rememberScrollState()
    val scope = rememberCoroutineScope()
    Column(modifier, verticalArrangement = Arrangement.spacedBy(PaneInterior.compactSpacing.dp)) {
        Box(
            Modifier
                .weight(1f)
                .fillMaxWidth()
                .panel(roles.terminalWell, RoundedCornerShape(Radius.compact.dp))
                .semantics(mergeDescendants = true) {
                    contentDescription = "Terminal"
                    onClick(label = "Show keyboard") {
                        model.focus(row.paneId)
                        keyboardRequests += 1
                        true
                    }
                }
                .pointerInput(row.paneId) {
                    detectTapGestures {
                        model.focus(row.paneId)
                        keyboardRequests += 1
                    }
                },
        ) {
            frame?.let {
                TerminalGrid(it, follow, vertical) { lines, cellRow, cellColumn, allowProgram ->
                    model.scrollTerminal(row.paneId, lines, cellRow, cellColumn, allowProgram = allowProgram)
                }
            }
            if (frame?.scrolledBack == true) {
                Pill(
                    label = "Latest",
                    onClick = {
                        scope.launch(start = CoroutineStart.UNDISPATCHED) { vertical.scrollTo(vertical.value) }
                        follow.atEnd()
                        model.scrollTerminal(row.paneId, 0f, toBottom = true)
                    },
                    modifier = Modifier
                        .align(Alignment.BottomCenter)
                        .padding(bottom = PaneInterior.compactSpacing.dp),
                    tone = Tone.Primary,
                    textSize = metrics.paneCaption,
                )
            }
            if (focused) {
                KeyCatcher(model, row.paneId, control, keyboardRequests, follow::atEnd) { control = false }
            }
        }
        if (focused) KeyRow(model, row.paneId, control, follow::atEnd) { control = it }
    }
}

/**
 * An invisible text field that holds the soft keyboard. What it receives is sent on at once and the
 * field stays empty, so the terminal is the only copy of what was typed.
 */
@Composable
private fun KeyCatcher(
    model: AppModel,
    paneId: String,
    control: Boolean,
    keyboardRequests: Int,
    typed: () -> Unit,
    release: () -> Unit,
) {
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    // The accent of a dead key, until the key it belongs to. This handler takes the keys before the
    // field does, so the field cannot join the two.
    var accent by remember { mutableIntStateOf(0) }
    val takeFocus = Board.shouldRequestTerminalFocus(model.keyboardWithheld, keyboardRequests)
    LaunchedEffect(takeFocus, keyboardRequests) {
        if (takeFocus) focus.requestFocus()
        if (keyboardRequests > 0) keyboard?.show()
    }
    BasicTextField(
        value = "",
        onValueChange = { text ->
            when (softTerminalInput(text, control)) {
                SoftInputKind.ControlKey -> model.press(paneId, TerminalKey.Character(text.lowercase()), control = true)
                SoftInputKind.Enter -> model.press(paneId, TerminalKey.Enter)
                SoftInputKind.Paste -> model.paste(paneId, text)
                SoftInputKind.Type -> model.type(paneId, text)
                null -> return@BasicTextField
            }
            typed()
            if (control) release()
        },
        // A password-type field (no suggestions) makes the keyboard commit each key at once,
        // with no composing text to reconcile.
        keyboardOptions = KeyboardOptions(
            keyboardType = KeyboardType.Password,
            imeAction = ImeAction.Send,
            autoCorrectEnabled = false,
        ),
        keyboardActions = KeyboardActions(onSend = {
            typed()
            model.press(paneId, TerminalKey.Enter)
        }),
        // The field is invisible, so its caret is too, and no brush means no blink: an idle
        // terminal draws no frames.
        cursorBrush = SolidColor(Color.Unspecified),
        modifier = Modifier
            .size(1.dp)
            .alpha(0f)
            .semantics { contentDescription = "Terminal keyboard input" }
            .focusRequester(focus)
            .onPreviewKeyEvent { event ->
                if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                val native = event.nativeKeyEvent
                val mask = AndroidKeyEvent.META_CTRL_MASK or AndroidKeyEvent.META_ALT_MASK
                val unmodified = native.getUnicodeChar(native.metaState and mask.inv())
                when (
                    val input = terminalKeyInput(
                        named = namedTerminalKey(event.key),
                        unicodeChar = event.utf16CodePoint,
                        unmodifiedChar = unmodified,
                        control = event.isCtrlPressed,
                        alt = event.isAltPressed,
                        shift = event.isShiftPressed,
                    )
                ) {
                    is TerminalInput.Press -> {
                        accent = 0
                        model.press(paneId, input.key, input.control, input.alt, input.shift)
                        true
                    }
                    is TerminalInput.Type -> {
                        model.type(paneId, withAccent(accent, input.codePoint))
                        accent = 0
                        true
                    }
                    is TerminalInput.Accent -> {
                        if (accent == 0) {
                            accent = input.mark
                        } else {
                            model.type(paneId, withAccent(accent, input.mark))
                            accent = 0
                        }
                        true
                    }
                    null -> false
                }.also { taken -> if (taken) typed() }
            },
    )
}

internal enum class SoftInputKind { Enter, ControlKey, Type, Paste }

/** How text from the soft keyboard is sent: a line break alone is Enter, Ctrl takes a single character, text with a line break in it is pasted, and the rest is typed. */
internal fun softTerminalInput(typed: String, control: Boolean): SoftInputKind? = when {
    typed.isEmpty() -> null
    typed == "\n" || typed == "\r" -> SoftInputKind.Enter
    control && typed.length == 1 -> SoftInputKind.ControlKey
    typed.any { it == '\n' || it == '\r' } -> SoftInputKind.Paste
    else -> SoftInputKind.Type
}

internal sealed interface TerminalInput {
    data class Press(
        val key: TerminalKey,
        val control: Boolean = false,
        val alt: Boolean = false,
        val shift: Boolean = false,
    ) : TerminalInput

    data class Type(val codePoint: Int) : TerminalInput

    /** A dead key: its accent goes over the next character. */
    data class Accent(val mark: Int) : TerminalInput
}

/** Decides whether a hardware key event sends a terminal key press, types text, or is ignored. */
internal fun terminalKeyInput(
    named: TerminalKey?,
    unicodeChar: Int,
    unmodifiedChar: Int,
    control: Boolean,
    alt: Boolean,
    shift: Boolean,
): TerminalInput? {
    if (named != null) {
        return TerminalInput.Press(named, control = control, alt = alt, shift = shift)
    }
    if (isAccent(unicodeChar)) {
        return TerminalInput.Accent(unicodeChar and KeyCharacterMap.COMBINING_ACCENT_MASK)
    }
    if (control || alt) {
        // AltGr (Ctrl+Alt or Alt mapping to a new glyph, as @ on a German layout) types text.
        if (alt && unicodeChar >= SPACE && unicodeChar != unmodifiedChar) {
            return TerminalInput.Type(unicodeChar)
        }
        // The character already says that Shift is held ("B", ">").
        if (unmodifiedChar < SPACE) return null
        return TerminalInput.Press(
            TerminalKey.Character(String(Character.toChars(unmodifiedChar))),
            control = control,
            alt = alt,
        )
    }
    return if (unicodeChar >= SPACE) TerminalInput.Type(unicodeChar) else null
}

private fun namedTerminalKey(key: Key): TerminalKey? = when (key) {
    Key.Enter -> TerminalKey.Enter
    Key.Backspace -> TerminalKey.Backspace
    Key.Tab -> TerminalKey.Tab
    Key.Escape -> TerminalKey.Escape
    Key.DirectionUp -> TerminalKey.Up
    Key.DirectionDown -> TerminalKey.Down
    Key.DirectionLeft -> TerminalKey.Left
    Key.DirectionRight -> TerminalKey.Right
    else -> null
}

private fun isAccent(codePoint: Int): Boolean =
    (codePoint and KeyCharacterMap.COMBINING_ACCENT) != 0

/** `codePoint` under `accent` (0 for none), or both when no character joins them. */
private fun withAccent(accent: Int, codePoint: Int): String {
    val joined = if (accent == 0) codePoint else KeyCharacterMap.getDeadChar(accent, codePoint)
    if (joined != 0) return String(Character.toChars(joined))
    return String(Character.toChars(accent)) + String(Character.toChars(codePoint))
}

/** The keys a soft keyboard does not have: Esc, Tab, Ctrl, arrows, Backspace. */
@Composable
private fun KeyRow(model: AppModel, paneId: String, control: Boolean, typed: () -> Unit, setControl: (Boolean) -> Unit) {
    val keys = listOf(
        "Esc" to TerminalKey.Escape, "Tab" to TerminalKey.Tab, "↑" to TerminalKey.Up, "↓" to TerminalKey.Down,
        "←" to TerminalKey.Left, "→" to TerminalKey.Right, "⌫" to TerminalKey.Backspace, "⏎" to TerminalKey.Enter,
    )
    Row(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(PaneInterior.tightSpacing.dp),
    ) {
        val fit = Modifier.weight(1f)
        val size = LocalMetrics.current.paneMonoSmall
        Pill(
            "Ctrl",
            { setControl(!control) },
            fit.semantics { toggleableState = ToggleableState(control) },
            tone = if (control) Tone.Primary else Tone.Neutral,
            padding = 0f,
            textSize = size,
        )
        keys.forEach { (label, key) ->
            val press = {
                typed()
                model.press(paneId, key, control = control)
                if (control) setControl(false)
            }
            Pill(label, press, fit, padding = 0f, textSize = size)
        }
    }
}

private const val SPACE = 0x20
