package com.soyeht.next.android.ui

import androidx.compose.runtime.getValue
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.IntSize
import com.soyeht.next.android.eink.ScreenRefresh
import com.soyeht.next.android.ink.Handwriting
import com.soyeht.next.android.ink.InkOutcome
import com.soyeht.next.android.ink.InkPoint
import com.soyeht.next.android.ink.InkSession
import com.soyeht.next.android.ink.InkStroke
import com.soyeht.next.android.ink.TextEdits
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * The pen writing on the message field. A stylus touch on the field opens an ink area (the field grows to give room),
 * the strokes are drawn as they come, and after a pause they are recognized and inserted at the cursor. A scribble
 * over the writing takes it away, a scribble with nothing under it deletes the word before the cursor, and a tap
 * ends the writing. A finger is not read here: it scrolls and types as before. On a Boox the panel is in its fast
 * mode while the pen writes and takes one clean refresh when the writing ends (ADR 0155).
 */
class Writing(
    private val handwriting: Handwriting,
    private val refresh: ScreenRefresh,
    private val scope: CoroutineScope,
    unit: Float,
    private val read: () -> TextFieldValue,
    private val write: (TextFieldValue) -> Unit,
    private val focus: () -> Unit,
    private val showNotice: (String?) -> Unit,
) {
    private val session = InkSession(unit)
    private var live = mutableListOf<InkPoint>()
    private var timer: Job? = null
    private var reading: Job? = null
    private var wrote = false
    private var fast = false

    /** The ink area is open. */
    var active by mutableStateOf(false)
        private set

    /** Changes with every point, so the drawing redraws and nothing else does. */
    var drawn by mutableIntStateOf(0)
        private set

    /** The size of the writing surface in pixels. */
    var area = IntSize.Zero

    /**
     * Where the writing surface is in the window. The surface grows when the ink area opens, and the pen does not move
     * with it: the points are kept in window coordinates, which do not shift, and drawn relative to this.
     */
    var origin = Offset.Zero

    /** The pen writes: the model is installed and the platform does not do it itself. */
    val enabled get() = handwriting.ready

    /** The finished strokes and the one being drawn, for the drawing. */
    val paths: List<List<InkPoint>> get() = session.strokes.map { it.points } + listOfNotNull(live.takeIf { it.isNotEmpty() })

    /** A point of the surface in window coordinates. */
    fun point(local: Offset, time: Long) = InkPoint(local.x + origin.x, local.y + origin.y, time)

    fun down(point: InkPoint) {
        timer?.cancel()
        showNotice(null)
        if (!active) active = true
        if (!fast) {
            fast = true
            refresh.fastMode()
        }
        live = mutableListOf(point)
        drawn += 1
    }

    fun move(point: InkPoint) {
        if (live.isEmpty()) return
        live.add(point)
        drawn += 1
    }

    fun up(point: InkPoint) {
        if (live.isEmpty()) return
        live.add(point)
        finishLive()
    }

    /** The system took the stroke away (a palm, an edge gesture): it is kept like a lifted one, but it is no tap on the field. */
    fun cancel() = finishLive(lifted = false)

    private fun finishLive(lifted: Boolean = true) {
        if (live.isEmpty()) return
        val stroke = InkStroke(live.toList())
        live = mutableListOf()
        drawn += 1
        when (session.finish(stroke)) {
            InkOutcome.Written -> {
                wrote = true
                waitThenRecognize()
            }
            is InkOutcome.Erased -> {
                wrote = true
                waitThenRecognize()
            }
            InkOutcome.DeleteWord -> {
                wrote = true
                deleteWord()
                waitThenRecognize()
            }
            InkOutcome.Tapped -> {
                timer?.cancel()
                val work = readStrokes()
                val openKeyboard = lifted && !wrote
                timer = scope.launch {
                    work?.join()
                    end(openKeyboard)
                }
            }
        }
    }

    /** After a pause the writing is read; a longer one ends fast mode (and closes when empty). */
    private fun waitThenRecognize() {
        timer?.cancel()
        timer = scope.launch {
            delay(PAUSE_MILLIS)
            readStrokes()?.join()
            delay(IDLE_MILLIS)
            if (session.isEmpty) end(openKeyboard = false) else leaveFastMode(full = true)
        }
    }

    /** Takes the strokes written so far out of the session and reads them after those that came before. The last reading is returned. */
    private fun readStrokes(): Job? {
        val strokes = session.strokes.toList()
        if (strokes.isEmpty()) return reading
        session.clear()
        drawn += 1
        reading = scope.launch {
            handwriting.inTurn {
                val field = read()
                val before = field.text.substring(0, field.selection.min)
                val text = handwriting.recognize(
                    strokes,
                    before,
                    area.width.toFloat(),
                    area.height.toFloat(),
                )
                if (text != null) {
                    showNotice(null)
                    write(TextEdits.insert(read(), text))
                } else {
                    showNotice(UNREADABLE)
                    if (active) {
                        session.restore(strokes)
                        drawn += 1
                    }
                }
            }
        }
        return reading
    }

    private fun deleteWord() {
        reading = scope.launch {
            handwriting.inTurn { write(TextEdits.deleteWordBefore(read())) }
        }
    }

    private fun leaveFastMode(full: Boolean) {
        if (!fast) return
        fast = false
        refresh.textMode()
        if (full) refresh.fullRefresh()
    }

    private fun end(openKeyboard: Boolean) {
        timer?.cancel()
        session.clear()
        wrote = false
        active = false
        drawn += 1
        leaveFastMode(full = true)
        // A tap on an empty ink area is a tap on the field: it takes the keyboard.
        if (openKeyboard) focus()
    }

    /** The composer leaves the screen: the e-ink panel goes back to its text mode, and what was written is still read. */
    fun close() {
        if (!active) return
        timer?.cancel()
        // The pen may still be down.
        if (live.size > 1 && session.finish(InkStroke(live.toList())) == InkOutcome.DeleteWord) {
            deleteWord()
        }
        live = mutableListOf()
        readStrokes()
        wrote = false
        active = false
        leaveFastMode(full = false)
    }
}

@OptIn(ExperimentalComposeUiApi::class)
/** Reads the stylus (and only the stylus) on this area as writing when [Writing.enabled]; touch goes on to the field. */
fun Modifier.stylusWriting(writing: Writing): Modifier = pointerInput(writing) {
    awaitPointerEventScope {
        while (true) {
            val first = awaitPointerEvent(PointerEventPass.Initial)
            val down = first.changes.firstOrNull { it.type == PointerType.Stylus && it.pressed && !it.previousPressed }
            if (down == null || (!writing.enabled && !writing.active)) continue
            down.consume()
            writing.down(writing.point(down.position, down.uptimeMillis))
            while (true) {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                val change = event.changes.firstOrNull { it.id == down.id }
                // The system takes a touch away as a lift that is already consumed.
                if (change == null || change.isConsumed) {
                    writing.cancel()
                    break
                }
                change.consume()
                for (past in change.historical) writing.move(writing.point(past.position, past.uptimeMillis))
                if (change.pressed) {
                    writing.move(writing.point(change.position, change.uptimeMillis))
                } else {
                    writing.up(writing.point(change.position, change.uptimeMillis))
                    break
                }
            }
        }
    }
}

/** Draws the strokes over the content, in [color], [width] pixels wide. */
fun Modifier.inkStrokes(writing: Writing, color: Color, width: Float): Modifier = drawWithContent {
    drawContent()
    // Read so that a point redraws this layer and nothing above it.
    writing.drawn
    for (points in writing.paths) {
        if (points.size < 2) continue
        val path = Path().apply {
            moveTo(points.first().x - writing.origin.x, points.first().y - writing.origin.y)
            for (point in points.drop(1)) lineTo(point.x - writing.origin.x, point.y - writing.origin.y)
        }
        drawPath(path, color, style = Stroke(width, cap = StrokeCap.Round, join = StrokeJoin.Round))
    }
}

/** The least pause with the pen up before the writing is read, and how long the ink area waits for more. */
private const val PAUSE_MILLIS = 1200L
private const val IDLE_MILLIS = 4000L
private const val UNREADABLE = "The writing could not be read."
