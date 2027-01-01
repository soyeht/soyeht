package com.soyeht.next.android.ui

import android.content.Context
import android.graphics.Paint
import android.graphics.Typeface
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.soyeht.next.android.R
import com.soyeht.next.android.theme.LocalMetrics
import com.soyeht.next.android.theme.LocalRoles
import com.soyeht.next.android.theme.Palette
import com.soyeht.next.android.theme.legible
import com.soyeht.next.android.theme.resolve
import kotlin.math.ceil
import uniffi.soyeht_android.TermColor
import uniffi.soyeht_android.TermCursor
import uniffi.soyeht_android.TermRun
import uniffi.soyeht_android.TerminalFrame
import uniffi.soyeht_android.TerminalScroll

/** The runs of one row, equal when the runs are: a row that did not change is not drawn again. */
@Immutable
private class RowRuns(val runs: List<TermRun>) {
    override fun equals(other: Any?) = other is RowRuns && other.runs == runs

    override fun hashCode() = runs.hashCode()
}

/** Everything a row is painted with, so that a change of size or theme redraws every row and nothing else does. */
@Immutable
private data class GridStyle(
    val textSize: Float,
    val faces: List<Typeface>,
    val cellWidth: Float,
    val cellHeight: Float,
    val baseline: Float,
    val palette: Palette,
    val ink: Color,
    val page: Color,
    val ground: Color,
    val accent: Color,
    val onAccent: Color,
    val dimOpacity: Float,
    /** The ink of dimmed text where it is a lighter step and not an alpha; null elsewhere. */
    val dimInk: Color?,
    /** True colors are moved until they read on their ground. */
    val legible: Boolean,
)

/** The approved mono face in each style (regular, bold, italic, bold italic), indexed as `Typeface` numbers them. */
private fun monoFaces(context: Context): List<Typeface> {
    val regular = context.resources.getFont(R.font.jetbrainsmono_regular)
    val bold = context.resources.getFont(R.font.jetbrainsmono_bold)
    return listOf(regular, bold, Typeface.create(regular, Typeface.ITALIC), Typeface.create(bold, Typeface.BOLD_ITALIC))
}

private fun paintOf(size: Float, face: Typeface) = Paint(Paint.ANTI_ALIAS_FLAG).apply {
    typeface = face
    textSize = size
}

/** Who takes the vertical part of a drag: the grid (`verticalScroll`), or the terminal's history. */
internal enum class ScrollTarget { Grid, History }

/**
 * Before the grid scrolls: dragging up (`deltaY < 0`) comes back to the live screen first when
 * history is shown; everything else goes to the grid first.
 */
internal fun preScrollTarget(deltaY: Float, scrolledBack: Boolean): ScrollTarget =
    if (scrolledBack && deltaY < 0f) ScrollTarget.History else ScrollTarget.Grid

/**
 * After the grid has taken what it can: dragging down past the top goes to history (or to a
 * program that takes the wheel); dragging up while live goes to a program only when one takes
 * the wheel, and a fling never sends anything to a program.
 */
internal fun postScrollTarget(
    availableY: Float,
    takesWheel: Boolean,
    fromFling: Boolean,
): ScrollTarget = when {
    availableY > 0f && !(takesWheel && fromFling) -> ScrollTarget.History
    availableY < 0f && takesWheel && !fromFling -> ScrollTarget.History
    else -> ScrollTarget.Grid
}

internal fun cursorVisible(
    scrollY: Int,
    viewportHeight: Int,
    cursorTop: Int,
    cursorBottom: Int,
): Boolean =
    viewportHeight > 0 && scrollY <= cursorTop && scrollY + viewportHeight >= cursorBottom

private fun clampConsumed(consumed: Float, available: Float): Float =
    if (available >= 0f) consumed.coerceIn(0f, available) else consumed.coerceIn(available, 0f)

/**
 * Connects vertical drags and flings on the terminal grid to the core's history scroll: dragging
 * down past the top enters history, dragging up leaves history before moving the grid, and
 * flings carry over through nested scroll (on e-ink there is no fling).
 */
internal class TerminalHistoryScroll(private val follow: TranscriptFollow) : NestedScrollConnection {
    var scrolledBack: Boolean = false
    var takesWheel: Boolean = false
    var cellHeight: Float = 0f
    var lastTouch: Offset = Offset.Zero
    var onScroll: (lines: Float, allowProgram: Boolean) -> TerminalScroll = { _, _ -> TerminalScroll(0f, false) }
    var onReturnToLive: () -> Unit = {}
    private var wasAtBottom: Boolean = false
    private var wasCursorVisible: Boolean = false

    fun syncScrolledBack(scrolledBack: Boolean) {
        this.scrolledBack = scrolledBack
        if (scrolledBack) follow.paused()
    }

    fun onViewport(atBottom: Boolean, cursorShown: Boolean) {
        if (cursorShown && (!wasCursorVisible || (atBottom && !wasAtBottom))) {
            follow.atEnd()
        }
        wasAtBottom = atBottom
        wasCursorVisible = cursorShown
    }

    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
        if (cellHeight <= 0f || preScrollTarget(available.y, scrolledBack) != ScrollTarget.History) {
            return Offset.Zero
        }
        val wasScrolledBack = scrolledBack
        val result = onScroll(available.y / cellHeight, source != NestedScrollSource.SideEffect)
        scrolledBack = result.scrolledBack
        if (wasScrolledBack && !scrolledBack) onReturnToLive()
        return Offset(0f, clampConsumed(result.consumed * cellHeight, available.y))
    }

    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        if (consumed.y != 0f) follow.paused()
        val fromFling = source == NestedScrollSource.SideEffect
        if (cellHeight <= 0f || postScrollTarget(available.y, takesWheel, fromFling) != ScrollTarget.History) {
            return Offset.Zero
        }
        val result = onScroll(available.y / cellHeight, !fromFling)
        scrolledBack = result.scrolledBack
        if (scrolledBack) follow.paused()
        return Offset(0f, clampConsumed(result.consumed * cellHeight, available.y))
    }
}

/**
 * The grid the computer has, painted run by run. The phone never resizes it (ADR 0013): on e-ink the font grows
 * until the columns fill the pane's width, and a grid still wider than the pane scrolls sideways. Each row is a layer
 * of its own that is drawn again only when its runs change, so a line of output marks one row of the screen as
 * changed and not the whole text block.
 */
@Composable
internal fun TerminalGrid(
    frame: TerminalFrame,
    follow: TranscriptFollow,
    vertical: ScrollState,
    onScroll: (lines: Float, row: Int, column: Int, allowProgram: Boolean) -> TerminalScroll,
) {
    val roles = LocalRoles.current
    val metrics = LocalMetrics.current
    val density = LocalDensity.current
    val context = LocalContext.current
    val faces = remember(context) { monoFaces(context) }
    val horizontal = rememberScrollState()
    val historyScroll = remember(follow) { TerminalHistoryScroll(follow) }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val basePx = with(density) { metrics.terminalFont.sp.toPx() }
        val maxPx = with(density) { metrics.terminalFontMaximum.sp.toPx() }
        val columns = frame.columns.toInt()
        val baseCellWidth = remember(basePx, faces) { paintOf(basePx, faces[0]).measureText("M") }
        val size = fitTextSize(columns, constraints.maxWidth.toFloat(), basePx, maxPx, baseCellWidth)
        val style = remember(size, roles, frame.dimOpacity, faces) {
            val paint = paintOf(size, faces[0])
            val font = paint.fontMetrics
            GridStyle(
                textSize = size,
                faces = faces,
                cellWidth = paint.measureText("M"),
                cellHeight = ceil(font.descent - font.ascent),
                baseline = -font.ascent,
                palette = roles.palette,
                ink = roles.ink,
                page = roles.screen,
                ground = roles.terminalWell,
                accent = roles.accent,
                onAccent = roles.onAccent,
                dimOpacity = frame.dimOpacity,
                dimInk = roles.dim,
                legible = roles.border != null,
            )
        }
        LaunchedEffect(frame.scrolledBack) {
            historyScroll.syncScrolledBack(frame.scrolledBack)
        }
        historyScroll.takesWheel = frame.takesWheel
        historyScroll.cellHeight = style.cellHeight
        val cursorRow = frame.cursor?.row?.toInt() ?: (frame.rows.toInt() - 1)
        val cursorTop = (cursorRow * style.cellHeight).toInt()
        val cursorBottom = ((cursorRow + 1) * style.cellHeight).toInt()
        historyScroll.onScroll = { lines, allowProgram ->
            val maxRow = (frame.rows.toInt() - 1).coerceAtLeast(0)
            val maxCol = (columns - 1).coerceAtLeast(0)
            val row = ((historyScroll.lastTouch.y + vertical.value) / style.cellHeight).toInt().coerceIn(0, maxRow)
            val column = ((historyScroll.lastTouch.x + horizontal.value) / style.cellWidth).toInt().coerceIn(0, maxCol)
            onScroll(lines, row, column, allowProgram)
        }
        historyScroll.onReturnToLive = {
            if (cursorVisible(vertical.value, vertical.viewportSize, cursorTop, cursorBottom)) {
                follow.atEnd()
            }
        }
        val latestCursorTop by rememberUpdatedState(cursorTop)
        val latestCursorBottom by rememberUpdatedState(cursorBottom)
        LaunchedEffect(vertical, follow, frame.scrolledBack) {
            if (frame.scrolledBack) return@LaunchedEffect
            snapshotFlow {
                !vertical.canScrollForward to cursorVisible(
                    vertical.value,
                    vertical.viewportSize,
                    latestCursorTop,
                    latestCursorBottom,
                )
            }.collect { (atBottom, cursorShown) ->
                historyScroll.onViewport(atBottom, cursorShown)
            }
        }
        LaunchedEffect(cursorTop, cursorBottom, vertical.viewportSize, follow.follows, frame.scrolledBack) {
            // Keep the line being typed in view, unless the person has scrolled away from it or reads the history.
            if (frame.scrolledBack || !follow.follows || vertical.viewportSize == 0) return@LaunchedEffect
            if (cursorBottom > vertical.value + vertical.viewportSize) {
                vertical.scrollTo(cursorBottom - vertical.viewportSize)
            } else if (cursorTop < vertical.value) {
                vertical.scrollTo(cursorTop)
            }
        }
        val fling = flingBehavior()
        Box(
            Modifier
                .fillMaxSize()
                .pointerInput(historyScroll) {
                    awaitPointerEventScope {
                        while (true) {
                            val event = awaitPointerEvent(PointerEventPass.Initial)
                            event.changes.firstOrNull()?.position?.let { historyScroll.lastTouch = it }
                        }
                    }
                }
                .nestedScroll(historyScroll)
                .verticalScroll(vertical, flingBehavior = fling)
                .horizontalScroll(horizontal, flingBehavior = fling),
        ) {
            val width = with(density) { (style.cellWidth * columns).toDp() }
            val height = with(density) { style.cellHeight.toDp() }
            Column(Modifier.width(width)) {
                frame.lines.forEachIndexed { row, runs ->
                    key(row) { TerminalRow(RowRuns(runs), style, width, height) }
                }
            }
            frame.cursor?.let { Cursor(it, style, height) }
        }
    }
}

/** Spoken text of one terminal row, or null when the row is blank so TalkBack skips it. */
internal fun terminalRowText(runs: List<String>): String? =
    runs.joinToString("").trimEnd().takeIf { it.isNotBlank() }

@Composable
private fun TerminalRow(row: RowRuns, style: GridStyle, width: Dp, height: Dp) {
    val paint = remember(style.textSize, style.faces) { paintOf(style.textSize, style.faces[0]) }
    val spoken = remember(row) { terminalRowText(row.runs.map { it.text }) }
    val accessibility = if (spoken != null) {
        Modifier.semantics(mergeDescendants = true) { text = AnnotatedString(spoken) }
    } else {
        Modifier
    }
    Canvas(Modifier.size(width, height).then(accessibility).graphicsLayer()) {
        drawIntoCanvas { canvas ->
            row.runs.forEach { run ->
                val left = run.column.toInt() * style.cellWidth
                val background = color(run.background, style)
                if (run.background !is TermColor.DefaultBackground) {
                    drawRect(background, Offset(left, 0f), Size(run.columns.toInt() * style.cellWidth, style.cellHeight))
                }
                var foreground = color(run.foreground, style)
                if (style.legible) foreground = legible(foreground, background, style.ink, style.page)
                val ink = when {
                    !run.dim -> foreground
                    // Dimmed text is a lighter step of ink where the palette has one, and a fainter ink elsewhere.
                    style.dimInk != null -> style.dimInk
                    else -> foreground.copy(alpha = style.dimOpacity)
                }
                paint.color = ink.toArgb()
                paint.typeface = style.faces[(if (run.bold) Typeface.BOLD else 0) or (if (run.italic) Typeface.ITALIC else 0)]
                paint.isUnderlineText = run.underline
                canvas.nativeCanvas.drawText(run.text, left, style.baseline, paint)
            }
        }
    }
}

private fun color(color: TermColor, style: GridStyle): Color = resolve(color, style.palette, style.ink, style.ground)

/** A static block, as the desktop draws a focused cursor: an accent cell with the glyph in the on-accent color. */
@Composable
private fun Cursor(cursor: TermCursor, style: GridStyle, height: Dp) {
    val paint = remember(style.textSize, style.faces) { paintOf(style.textSize, style.faces[0]) }
    val width = with(LocalDensity.current) { style.cellWidth.toDp() }
    Canvas(
        Modifier
            .offset { IntOffset((cursor.column.toInt() * style.cellWidth).toInt(), (cursor.row.toInt() * style.cellHeight).toInt()) }
            .size(width, height)
            .graphicsLayer(),
    ) {
        drawRect(style.accent, Offset.Zero, Size(style.cellWidth, style.cellHeight))
        drawIntoCanvas { canvas ->
            paint.color = style.onAccent.toArgb()
            paint.typeface = style.faces[0]
            canvas.nativeCanvas.drawText(cursor.glyph, 0f, style.baseline, paint)
        }
    }
}
