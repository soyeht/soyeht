package com.soyeht.next.android

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import com.soyeht.next.android.eink.ScreenRefresh
import com.soyeht.next.android.ink.Handwriting
import com.soyeht.next.android.ink.HandwritingChoice
import com.soyeht.next.android.ink.HandwritingLanguage
import com.soyeht.next.android.ink.InkEngine
import com.soyeht.next.android.ink.InkModel
import com.soyeht.next.android.ink.InkOutcome
import com.soyeht.next.android.ink.InkPoint
import com.soyeht.next.android.ink.InkReader
import com.soyeht.next.android.ink.InkSession
import com.soyeht.next.android.ink.InkStroke
import com.soyeht.next.android.ink.StrokeShapes
import com.soyeht.next.android.ink.TextEdits
import com.soyeht.next.android.ui.Writing
import java.util.Locale
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.resume
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Delay
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.InternalCoroutinesApi
import kotlinx.coroutines.Runnable
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class InkTest {
    private fun stroke(vararg xy: Pair<Float, Float>, start: Long = 0L, step: Long = 10L) =
        InkStroke(xy.mapIndexed { i, (x, y) -> InkPoint(x, y, start + i * step) })

    /** A scribble: back and forth across [width], [turns] times, in a band [height] tall. */
    private fun scribble(x: Float, y: Float, width: Float, turns: Int, height: Float = 10f): InkStroke {
        val points = (0..turns).map { if (it % 2 == 0) x to y else x + width to y + height }
        return stroke(*points.toTypedArray())
    }

    /** A slanted zigzag: back and forth across [span], drifting right by [drift] each pass. */
    private fun slantedZigzag(span: Float, drift: Float, passes: Int): InkStroke {
        val points = (0..passes).map { i -> (i * drift + if (i % 2 == 0) 0f else span) to (i * 2f) }
        return stroke(*points.toTypedArray())
    }

    /** Advancing cursive loops ("ee", "see", "hello"): each loop moves forward [step] and backs [loop]. */
    private fun advancingLoops(count: Int, step: Float, loop: Float): InkStroke {
        val pts = mutableListOf(0f to 20f)
        for (i in 0 until count) {
            val base = i * step
            pts += (base + step) to 0f
            pts += (base + step - loop) to 20f
        }
        pts += (count * step + step) to 20f
        return stroke(*pts.toTypedArray())
    }

    @Test
    fun cursiveLoopsAndLettersMovingRightAreNotScratchOutsWhileZigzagsAre() {
        assertFalse(StrokeShapes.isScratchOut(advancingLoops(4, step = 40f, loop = 15f), unit = 2f))
        assertFalse(StrokeShapes.isScratchOut(stroke(0f to 0f, 100f to 0f, 0f to 60f, 100f to 60f), unit = 2f)) // z
        assertFalse(StrokeShapes.isScratchOut(stroke(0f to 40f, 20f to 0f, 40f to 40f, 60f to 0f, 80f to 40f), unit = 2f)) // m/w
        assertTrue(StrokeShapes.isScratchOut(slantedZigzag(span = 100f, drift = 0f, passes = 4), unit = 2f))
        assertTrue(StrokeShapes.isScratchOut(slantedZigzag(span = 80f, drift = 5f, passes = 5), unit = 2f))
    }

    @Test
    fun aScribbleErasesADotAndStraightLines() {
        val session = InkSession(unit = 2f)
        assertEquals(InkOutcome.Written, session.finish(stroke(60f to 5f, 60f to 35f))) // vertical line
        assertEquals(InkOutcome.Written, session.finish(stroke(40f to 20f, 40f to 20f))) // dot beside writing
        assertEquals(InkOutcome.Written, session.finish(stroke(10f to 20f, 90f to 20f))) // horizontal line
        assertEquals(InkOutcome.Erased(3), session.finish(scribble(0f, 0f, 110f, turns = 6, height = 40f)))
        assertTrue(session.isEmpty)
    }

    @Test
    fun aShortQuickTouchIsATapAndAStrokeIsNot() {
        assertTrue(StrokeShapes.isTap(stroke(10f to 10f, 11f to 11f), slop = 12f))
        assertFalse(StrokeShapes.isTap(stroke(10f to 10f, 80f to 10f), slop = 12f))
        // A touch that stays but takes long is not a tap.
        assertFalse(StrokeShapes.isTap(stroke(10f to 10f, 11f to 10f, start = 0L, step = 400L), slop = 12f))
    }

    @Test
    fun aBackAndForthScribbleIsAScratchOutAndWritingIsNot() {
        assertTrue(StrokeShapes.isScratchOut(scribble(0f, 0f, 120f, turns = 6), unit = 2f))
        // A straight line, a loop and a short wiggle are writing.
        assertFalse(StrokeShapes.isScratchOut(stroke(0f to 0f, 120f to 0f), unit = 2f))
        assertFalse(StrokeShapes.isScratchOut(stroke(0f to 0f, 60f to 40f, 120f to 0f, 60f to -40f, 0f to 0f), unit = 2f))
        assertFalse(StrokeShapes.isScratchOut(scribble(0f, 0f, 8f, turns = 6), unit = 2f))
    }

    @Test
    fun aScribbleOverTheWritingTakesItAwayAndOneOverNothingDeletesAWord() {
        val session = InkSession(unit = 2f)
        assertEquals(InkOutcome.Written, session.finish(stroke(0f to 0f, 40f to 30f)))
        assertEquals(InkOutcome.Written, session.finish(stroke(50f to 0f, 90f to 30f)))
        assertEquals(InkOutcome.Written, session.finish(stroke(400f to 0f, 440f to 30f)))
        val erased = session.finish(scribble(-10f, -5f, 120f, turns = 6, height = 45f))
        assertEquals(InkOutcome.Erased(2), erased)
        assertEquals(1, session.strokes.size)
        session.clear()
        assertEquals(InkOutcome.DeleteWord, session.finish(scribble(0f, 0f, 120f, turns = 6)))
    }

    @Test
    fun aTapEndsTheWritingWhetherOrNotThereIsInk() {
        val session = InkSession(unit = 2f)
        assertEquals(InkOutcome.Tapped, session.finish(stroke(5f to 5f, 6f to 5f)))
        session.finish(stroke(0f to 0f, 40f to 30f))
        // Far from the writing a touch is a tap, and the writing before it is still there for the recognizer.
        assertEquals(InkOutcome.Tapped, session.finish(stroke(900f to 500f, 901f to 500f)))
        assertEquals(1, session.strokes.size)
    }

    @Test
    fun aShortTouchBesideTheWritingIsADotAndPartOfIt() {
        val session = InkSession(unit = 2f)
        session.finish(stroke(100f to 40f, 100f to 120f))
        assertEquals(InkOutcome.Written, session.finish(stroke(100f to 5f, 101f to 5f)))
        assertEquals(2, session.strokes.size)
    }

    @Test
    fun theWrittenTextGoesAtTheCursorWithASpaceAfterAWord() {
        val field = TextFieldValue("hello", TextRange(5))
        assertEquals("hello world", TextEdits.insert(field, "world").text)
        assertEquals(TextRange(11), TextEdits.insert(field, "world").selection)
        assertEquals("hi", TextEdits.insert(TextFieldValue(""), "hi").text)
        // After a space there is no second one, and the rest of the text stays.
        assertEquals("a xb", TextEdits.insert(TextFieldValue("a b", TextRange(2)), "x").text)
        // A selection is replaced.
        assertEquals("h ello", TextEdits.insert(TextFieldValue("hxxxo", TextRange(1, 4)), "ell").text)
    }

    @Test
    fun scratchingOutDeletesTheWordBeforeTheCursor() {
        assertEquals("one two ", TextEdits.deleteWordBefore(TextFieldValue("one two three", TextRange(13))).text)
        assertEquals("one ", TextEdits.deleteWordBefore(TextFieldValue("one two", TextRange(7))).text)
        assertEquals("", TextEdits.deleteWordBefore(TextFieldValue("word", TextRange(4))).text)
        assertEquals("one two", TextEdits.deleteWordBefore(TextFieldValue("one two three ", TextRange(14))).text.trimEnd())
        assertEquals(TextRange(4), TextEdits.deleteWordBefore(TextFieldValue("one two", TextRange(7))).selection)
    }

    @Test
    fun scratchingOutStopsAtNewlinesAndOtherWhitespace() {
        assertEquals("hello\n", TextEdits.deleteWordBefore(TextFieldValue("hello\nworld", TextRange(11))).text)
        assertEquals(TextRange(6), TextEdits.deleteWordBefore(TextFieldValue("hello\nworld", TextRange(11))).selection)
        assertEquals("first line\n", TextEdits.deleteWordBefore(TextFieldValue("first line\nsecond", TextRange(17))).text)
        assertEquals("hello\t", TextEdits.deleteWordBefore(TextFieldValue("hello\tworld", TextRange(11))).text)
    }

    @Test
    fun theModelFollowsTheSystemLanguageThenItsBaseThenEnglish() {
        assertEquals(listOf("pt-PT", "pt", "en"), HandwritingLanguage.tags(Locale.forLanguageTag("pt-PT")))
        assertEquals(listOf("en-US", "en"), HandwritingLanguage.tags(Locale.forLanguageTag("en-US")))
        assertEquals(listOf("pt", "en"), HandwritingLanguage.tags(Locale.forLanguageTag("pt")))
    }

    private class GatedReader : InkReader {
        private val started = ArrayDeque<CompletableDeferred<Unit>>()
        private val gates = ArrayDeque<CompletableDeferred<String?>>()
        val befores = mutableListOf<String>()
        var calls = 0

        fun next(): Pair<CompletableDeferred<Unit>, CompletableDeferred<String?>> {
            val entered = CompletableDeferred<Unit>()
            val gate = CompletableDeferred<String?>()
            started.addLast(entered)
            gates.addLast(gate)
            return entered to gate
        }

        override suspend fun read(strokes: List<InkStroke>, before: String, width: Float, height: Float): String? {
            calls += 1
            befores += before
            started.removeFirstOrNull()?.complete(Unit)
            return gates.removeFirst().await()
        }

        override fun close() = Unit
    }

    private class ReadyEngine(private val reader: InkReader) : InkEngine {
        override fun start() = Unit
        override fun modelFor(tag: String) = InkModel(tag)
        override suspend fun isDownloaded(model: InkModel) = true
        override suspend fun download(model: InkModel) = Unit
        override suspend fun delete(model: InkModel) = Unit
        override fun reader(model: InkModel) = reader
    }

    /** What the pane shows under its composer. */
    private var notice: String? = null

    private fun writing(
        scope: CoroutineScope,
        reader: InkReader,
        refresh: ScreenRefresh,
        read: () -> TextFieldValue,
        write: (TextFieldValue) -> Unit,
        focus: () -> Unit,
    ): Writing {
        val choice = object : HandwritingChoice {
            var on = false
            override fun saved() = on
            override fun save(on: Boolean) { this.on = on }
        }
        val handwriting = Handwriting(choice, ReadyEngine(reader), { Locale.US }, sdk = 32, CoroutineScope(Dispatchers.Unconfined), Dispatchers.Unconfined)
        handwriting.enable(true)
        return Writing(handwriting, refresh, scope, unit = 1f, read = read, write = write, focus = focus, showNotice = { notice = it })
    }

    @Test
    fun aTapWhileTimedRecognitionRunsDoesNotRecognizeTheSameStrokesTwice() = runBlocking {
        val reader = GatedReader()
        val refresh = Recorder()
        var field = TextFieldValue()
        var focused = false
        val w = writing(this, reader, refresh, read = { field }, write = { field = it }, focus = { focused = true })
        val (entered, gate) = reader.next()
        w.down(InkPoint(0f, 0f, 0L))
        w.up(InkPoint(60f, 20f, 100L))
        entered.await()
        // Tap far from the writing while the timed recognition is still running.
        w.down(InkPoint(500f, 500f, 1500L))
        w.up(InkPoint(501f, 500f, 1510L))
        yield()
        assertEquals(1, reader.calls)
        gate.complete("hello")
        while (w.active) yield()
        assertEquals("hello", field.text)
        assertEquals(1, reader.calls)
        assertFalse(w.active)
        assertFalse(focused)
        assertEquals(listOf("fast", "text", "full"), refresh.calls)
    }

    @Test
    fun strokesWrittenWhileRecognizingAreKeptAndRecognizedInOrder() = runBlocking {
        val scope = this
        suspend fun runTwo(firstResult: String?, secondResult: String?, afterFirst: (String, GatedReader) -> Unit): Pair<String, GatedReader> {
            val reader = GatedReader()
            var field = TextFieldValue()
            var focused = false
            val w = writing(scope, reader, Recorder(), read = { field }, write = { field = it }, focus = { focused = true })
            val (firstEntered, firstGate) = reader.next()
            val (secondEntered, secondGate) = reader.next()
            w.down(InkPoint(0f, 0f, 0L))
            w.up(InkPoint(60f, 20f, 100L))
            firstEntered.await()
            // Write a second stroke and tap while the first recognition is still running.
            w.down(InkPoint(100f, 0f, 1500L))
            w.up(InkPoint(160f, 20f, 1600L))
            w.down(InkPoint(500f, 500f, 1700L))
            w.up(InkPoint(501f, 500f, 1710L))
            yield()
            assertEquals(1, reader.calls)
            firstGate.complete(firstResult)
            secondEntered.await()
            afterFirst(field.text, reader)
            secondGate.complete(secondResult)
            while (w.active) yield()
            assertFalse(focused)
            return field.text to reader
        }

        val (both, firstReader) = runTwo("first", "second") { text, reader ->
            assertEquals("first", text)
            assertEquals(listOf("", "first"), reader.befores)
        }
        assertEquals("first second", both)
        assertEquals(2, firstReader.calls)

        // When the first recognition gives nothing, newer strokes are still kept and recognized.
        val (kept, _) = runTwo(null, "kept") { text, _ -> assertEquals("", text) }
        assertEquals("kept", kept)
    }

    @Test
    fun aCancelledStrokeEndsLikeALiftedOneAndOnlyAnEmptyTapOpensTheKeyboard() = runBlocking {
        val reader = GatedReader()
        var written = ""
        var focused = false
        val w = writing(this, reader, Recorder(), read = { TextFieldValue() }, write = { written = it.text }, focus = { focused = true })

        // A tap on an empty ink area ends writing and opens the keyboard.
        w.down(InkPoint(10f, 10f, 0L))
        w.up(InkPoint(10f, 10f, 10L))
        while (w.active) yield()
        assertTrue(focused)

        // One the system took away ends the writing too, and opens nothing.
        focused = false
        w.down(InkPoint(10f, 10f, 20L))
        w.cancel()
        while (w.active) yield()
        assertFalse(focused)

        // A cancelled stroke with movement is kept and recognized, and a tap after it closes without opening the keyboard.
        val (_, gate) = reader.next()
        gate.complete("word")
        w.down(InkPoint(0f, 0f, 100L))
        w.move(InkPoint(60f, 20f, 150L))
        w.cancel()
        assertTrue(w.active)
        w.down(InkPoint(500f, 500f, 200L))
        w.up(InkPoint(501f, 500f, 210L))
        while (w.active) yield()
        assertEquals("word", written)
        assertFalse(focused)
    }

    @Test
    fun leavingTheComposerRestoresTextModeAndStillReadsWhatWasWritten() = runBlocking {
        val refresh = Recorder()
        val reader = GatedReader()
        val (_, gate) = reader.next()
        gate.complete("hello")
        val written = CompletableDeferred<TextFieldValue>()
        val w = writing(this, reader, refresh, read = { TextFieldValue() }, write = { written.complete(it) }, focus = {})
        w.down(InkPoint(0f, 0f, 0L))
        w.up(InkPoint(60f, 20f, 100L))
        assertTrue(w.active)
        w.close()
        assertFalse(w.active)
        assertEquals(listOf("fast", "text"), refresh.calls)
        assertEquals("hello", written.await().text)
        assertEquals(1, reader.calls)
    }

    @Test
    fun scratchingOutWithSelectionDeletesTheSelection() {
        val forward = TextEdits.deleteWordBefore(TextFieldValue("one two three", TextRange(4, 7)))
        assertEquals("one  three", forward.text)
        assertEquals(TextRange(4), forward.selection)
        val reversed = TextEdits.deleteWordBefore(TextFieldValue("one two three", TextRange(7, 4)))
        assertEquals("one  three", reversed.text)
        assertEquals(TextRange(4), reversed.selection)
    }

    @OptIn(InternalCoroutinesApi::class)
    private class TestClock : CoroutineDispatcher(), Delay {
        private var now = 0L
        private val ready = ArrayDeque<Runnable>()
        private val timers = mutableListOf<Pair<Long, CancellableContinuation<Unit>>>()

        override fun dispatch(context: CoroutineContext, block: Runnable) {
            ready.addLast(block)
        }

        override fun scheduleResumeAfterDelay(
            timeMillis: Long,
            continuation: CancellableContinuation<Unit>,
        ) {
            val entry = (now + timeMillis) to continuation
            timers += entry
            continuation.invokeOnCancellation { timers.remove(entry) }
        }

        fun runCurrent() {
            while (ready.isNotEmpty()) ready.removeFirst().run()
        }

        fun advanceBy(millis: Long) {
            val target = now + millis
            advanceTo(target)
            now = target
            runCurrent()
        }

        fun advanceUntilIdle() = advanceTo(Long.MAX_VALUE)

        private fun advanceTo(limit: Long) {
            while (true) {
                runCurrent()
                val next = timers.filter { it.first <= limit }.minByOrNull { it.first } ?: break
                timers.remove(next)
                now = next.first
                if (next.second.isActive) next.second.resume(Unit)
            }
        }
    }

    @Test
    fun closingWhilePenIsDownIgnoresTheRestOfThatGesture() {
        val clock = TestClock()
        val refresh = Recorder()
        val reader = GatedReader()
        var focused = false
        val w = writing(
            CoroutineScope(clock),
            reader,
            refresh,
            read = { TextFieldValue() },
            write = {},
            focus = { focused = true },
        )
        w.down(InkPoint(0f, 0f, 0L))
        w.close()
        w.cancel()
        assertFalse(w.active)
        assertTrue(w.paths.isEmpty())

        w.down(InkPoint(0f, 0f, 10L))
        w.close()
        w.move(InkPoint(50f, 10f, 20L))
        w.up(InkPoint(60f, 10f, 30L))
        clock.advanceUntilIdle()
        assertFalse(w.active)
        assertTrue(w.paths.isEmpty())
        assertFalse(focused)
        assertEquals(0, reader.calls)
        assertEquals(listOf("fast", "text", "fast", "text"), refresh.calls)
    }

    @Test
    fun scratchingOutDuringRecognitionWaitsForItAndBeforeEnding() {
        val clock = TestClock()
        val reader = GatedReader()
        val refresh = Recorder()
        var field = TextFieldValue("one", TextRange(3))
        val w = writing(CoroutineScope(clock), reader, refresh, { field }, { field = it }, {})
        val (entered, gate) = reader.next()
        w.down(InkPoint(0f, 0f, 0L))
        w.up(InkPoint(60f, 20f, 100L))
        clock.advanceBy(1200L)
        assertTrue(entered.isCompleted)

        val scratch = scribble(0f, 0f, 120f, turns = 6).points
        w.down(scratch.first())
        for (p in scratch.drop(1).dropLast(1)) w.move(p)
        w.up(scratch.last())
        w.down(InkPoint(500f, 500f, 2000L))
        w.up(InkPoint(501f, 500f, 2010L))
        clock.runCurrent()
        assertEquals("one", field.text)
        assertTrue(w.active)

        gate.complete("two")
        clock.advanceUntilIdle()
        assertEquals("one ", field.text)
        assertFalse(w.active)
    }

    @Test
    fun failedRecognitionRestoresStrokesShowsNoticeAndTapStillCloses() {
        val clock = TestClock()
        val reader = GatedReader()
        val refresh = Recorder()
        var field = TextFieldValue()
        val w = writing(CoroutineScope(clock), reader, refresh, { field }, { field = it }, {})
        val (_, firstGate) = reader.next()
        w.down(InkPoint(0f, 0f, 0L))
        w.up(InkPoint(60f, 20f, 100L))
        clock.advanceBy(1200L)
        assertEquals(1, reader.calls)

        w.down(InkPoint(100f, 0f, 1300L))
        w.up(InkPoint(160f, 20f, 1400L))
        firstGate.complete(null)
        clock.runCurrent()
        assertEquals(2, w.paths.size)
        assertEquals(0f, w.paths[0].first().x)
        assertEquals(100f, w.paths[1].first().x)
        assertEquals("The writing could not be read.", notice)
        assertTrue(w.active)

        val (_, secondGate) = reader.next()
        clock.advanceBy(1200L)
        secondGate.complete(null)
        clock.advanceBy(60_000L)
        assertEquals(2, reader.calls)
        assertEquals(2, w.paths.size)
        assertEquals("The writing could not be read.", notice)
        assertTrue(w.active)
        assertEquals(listOf("fast", "text", "full"), refresh.calls)

        val (_, tapGate) = reader.next()
        w.down(InkPoint(500f, 500f, 70_000L))
        assertNull(notice)
        w.up(InkPoint(501f, 500f, 70_010L))
        tapGate.complete(null)
        clock.advanceUntilIdle()
        assertFalse(w.active)
        // The strokes are gone with the area: the person is told until they write or type again.
        assertEquals("The writing could not be read.", notice)
        assertEquals(3, reader.calls)
        assertEquals(listOf("fast", "text", "full", "fast", "text", "full"), refresh.calls)
    }

    @Test
    fun closingWhileScratchingOutDeletesTheWordBeforeCursor() {
        val clock = TestClock()
        var field = TextFieldValue("one two", TextRange(7))
        val w = writing(
            CoroutineScope(clock),
            GatedReader(),
            Recorder(),
            { field },
            { field = it },
            {},
        )
        val scratch = scribble(0f, 0f, 120f, turns = 6).points
        w.down(scratch.first())
        for (p in scratch.drop(1)) w.move(p)
        w.close()
        clock.advanceUntilIdle()
        assertFalse(w.active)
        assertEquals("one ", field.text)
    }

    @Test
    fun failedRecognitionAtCloseLeavesNoticeWithoutRestoringStrokes() {
        val clock = TestClock()
        val reader = GatedReader()
        val w = writing(
            CoroutineScope(clock),
            reader,
            Recorder(),
            { TextFieldValue() },
            {},
            {},
        )
        val (_, gate) = reader.next()
        w.down(InkPoint(0f, 0f, 0L))
        w.up(InkPoint(60f, 20f, 100L))
        w.close()
        gate.complete(null)
        clock.advanceUntilIdle()
        assertFalse(w.active)
        assertTrue(w.paths.isEmpty())
        assertEquals("The writing could not be read.", notice)
    }

    @Test
    fun closingAfterFailedRecognitionIdleDoesNotReleaseTextModeTwice() {
        val clock = TestClock()
        val reader = GatedReader()
        val refresh = Recorder()
        val w = writing(CoroutineScope(clock), reader, refresh, { TextFieldValue() }, {}, {})
        val (_, gate) = reader.next()
        w.down(InkPoint(0f, 0f, 0L))
        w.up(InkPoint(60f, 20f, 100L))
        clock.advanceBy(1200L)
        gate.complete(null)
        clock.advanceBy(4000L)
        assertEquals(listOf("fast", "text", "full"), refresh.calls)
        assertTrue(w.active)

        val (_, closeGate) = reader.next()
        closeGate.complete(null)
        w.close()
        assertFalse(w.active)
        assertEquals(listOf("fast", "text", "full"), refresh.calls)
    }
}
