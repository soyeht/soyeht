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
import androidx.compose.ui.semantics.password
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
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
 * An invisible text field that holds the soft keyboard. It keeps the last characters
 * typed, after a filler, so that a keyboard that deletes by editing text has something to delete and
 * each edit is told from the one before; the terminal gets the difference. A password can be among
 * them, so the field says that it is one to whoever reads the screen.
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
    var field by remember(paneId) { mutableStateOf(softBuffer()) }
    // The accent of a dead key, until the key it belongs to. This handler takes the keys before the
    // field does, so the field cannot join the two.
    var accent by remember { mutableIntStateOf(0) }
    val takeFocus = Board.shouldRequestTerminalFocus(model.keyboardWithheld, keyboardRequests)
    LaunchedEffect(takeFocus, keyboardRequests) {
        if (takeFocus) focus.requestFocus()
        if (keyboardRequests > 0) keyboard?.show()
    }
    BasicTextField(
        value = field,
        onValueChange = { next ->
            val diff = softInputDiff(field, next, control)
            field = diff.held
            if (diff.backspaces == 0 && diff.kind == null) return@BasicTextField
            repeat(diff.backspaces) {
                model.press(paneId, TerminalKey.Backspace, control = diff.controlBackspace)
            }
            when (diff.kind) {
                SoftInputKind.ControlKey -> model.press(
                    paneId,
                    TerminalKey.Character(diff.text.lowercase()),
                    control = true,
                )
                SoftInputKind.Enter -> model.press(paneId, TerminalKey.Enter, control = control)
                SoftInputKind.Paste -> model.paste(paneId, diff.text)
                SoftInputKind.Type -> model.type(paneId, diff.text)
                null -> Unit
            }
            typed()
            if (control) release()
        },
        // A password-type field (no suggestions) makes keyboards send each Latin key at once;
        // text conversion (Japanese, Chinese) is not offered here for that reason.
        keyboardOptions = KeyboardOptions(
            keyboardType = KeyboardType.Password,
            imeAction = ImeAction.Send,
            autoCorrectEnabled = false,
        ),
        keyboardActions = KeyboardActions(onSend = {
            field = softBuffer()
            typed()
            model.press(paneId, TerminalKey.Enter, control = control)
            if (control) release()
        }),
        // The field is invisible, so its caret is too, and no brush means no blink: an idle
        // terminal draws no frames.
        cursorBrush = SolidColor(Color.Unspecified),
        modifier = Modifier
            .size(1.dp)
            .alpha(0f)
            .semantics {
                contentDescription = "Terminal keyboard input"
                password()
            }
            .focusRequester(focus)
            .onPreviewKeyEvent { event ->
                if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                val native = event.nativeKeyEvent
                val mask = AndroidKeyEvent.META_CTRL_MASK or AndroidKeyEvent.META_ALT_MASK
                val unmodified = native.getUnicodeChar(native.metaState and mask.inv())
                val input = terminalKeyInput(
                    named = namedTerminalKey(event.key),
                    unicodeChar = event.utf16CodePoint,
                    unmodifiedChar = unmodified,
                    control = event.isCtrlPressed || control,
                    alt = event.isAltPressed,
                    shift = event.isShiftPressed,
                )
                val taken = when (input) {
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
                }
                if (taken) typed()
                if (control && releasesArmedControl(input)) release()
                taken
            },
    )
}

/** What the keyboard finds to delete when nothing was typed. */
internal const val SOFT_INPUT_FILLER = "\u200B"
/** The most characters the field holds before it starts again. */
internal const val SOFT_INPUT_LIMIT = 64

internal fun softBuffer(text: String = SOFT_INPUT_FILLER): TextFieldValue =
    TextFieldValue(text, TextRange(text.length))

internal enum class SoftInputKind { Enter, ControlKey, Type, Paste }

internal data class SoftInputDiff(
    val backspaces: Int,
    val text: String,
    val kind: SoftInputKind?,
    val held: TextFieldValue,
    val controlBackspace: Boolean = false,
)

/**
 * Compares a soft-keyboard edit against the held buffer: removed code points become Backspaces,
 * added text goes through [softTerminalInput], and [SoftInputDiff.held] puts the cursor at the end.
 */
internal fun softInputDiff(
    previous: TextFieldValue,
    current: TextFieldValue,
    control: Boolean,
): SoftInputDiff {
    val prev = previous.text
    val curr = current.text
    var prefix = 0
    val limit = minOf(prev.length, curr.length)
    while (prefix < limit) {
        val prevCp = prev.codePointAt(prefix)
        val currCp = curr.codePointAt(prefix)
        if (prevCp != currCp) break
        prefix += Character.charCount(prevCp)
    }
    val backspaces = prev.codePointCount(prefix, prev.length)
    val added = curr.substring(prefix)
    val kind = softTerminalInput(added, control)
    val reset = kind == SoftInputKind.Enter ||
        kind == SoftInputKind.Paste ||
        !curr.startsWith(SOFT_INPUT_FILLER) ||
        curr.length > SOFT_INPUT_LIMIT
    val nextHeld = if (reset) SOFT_INPUT_FILLER else curr
    val controlBackspace = control && backspaces > 0 && kind == null
    return SoftInputDiff(backspaces, added, kind, softBuffer(nextHeld), controlBackspace)
}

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
    if (control || alt) {
        // AltGr (Ctrl+Alt or Alt mapping to a new glyph, as @ on a German layout) types text.
        if (alt && unicodeChar != unmodifiedChar) {
            if (isAccent(unicodeChar)) return TerminalInput.Accent(accentMark(unicodeChar))
            if (unicodeChar >= SPACE) return TerminalInput.Type(unicodeChar)
        }
        val keyChar = if (isAccent(unmodifiedChar)) accentMark(unmodifiedChar) else unmodifiedChar
        // The character already says that Shift is held ("B", ">").
        if (keyChar < SPACE) return null
        return TerminalInput.Press(
            TerminalKey.Character(String(Character.toChars(keyChar))),
            control = control,
            alt = alt,
        )
    }
    if (isAccent(unicodeChar)) return TerminalInput.Accent(accentMark(unicodeChar))
    return if (unicodeChar >= SPACE) TerminalInput.Type(unicodeChar) else null
}

/** Whether a key uses up the Ctrl of the key row: an accent waits for its letter. */
internal fun releasesArmedControl(input: TerminalInput?): Boolean =
    input != null && input !is TerminalInput.Accent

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

private fun accentMark(codePoint: Int): Int =
    codePoint and KeyCharacterMap.COMBINING_ACCENT_MASK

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
            maxLines = 1,
        )
        keys.forEach { (label, key) ->
            val press = {
                typed()
                model.press(paneId, key, control = control)
                if (control) setControl(false)
            }
            Pill(label, press, fit, padding = 0f, textSize = size, maxLines = 1)
        }
    }
}

private const val SPACE = 0x20
