package com.soyeht.next.android.ink

import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min

/** A point of a pen stroke: where, and when (the event's time in milliseconds). */
data class InkPoint(val x: Float, val y: Float, val time: Long)

/** The box a set of points lies in. */
data class Bounds(val left: Float, val top: Float, val right: Float, val bottom: Float) {
    val width get() = right - left
    val height get() = bottom - top

    fun intersects(other: Bounds) = left < other.right && other.left < right && top < other.bottom && other.top < bottom

    /** The share of this box's area that [other] covers. A dot or straight line gets a smallest side of 1 px. */
    fun coveredBy(other: Bounds): Float {
        val l = if (width < 1f) (left + right - 1f) / 2f else left
        val r = if (width < 1f) l + 1f else right
        val t = if (height < 1f) (top + bottom - 1f) / 2f else top
        val b = if (height < 1f) t + 1f else bottom
        val w = min(r, other.right) - max(l, other.left)
        val h = min(b, other.bottom) - max(t, other.top)
        if (w <= 0f || h <= 0f) return 0f
        return (w * h) / ((r - l) * (b - t))
    }
}

/** One stroke: the pen down, its moves, and the pen up. */
class InkStroke(val points: List<InkPoint>) {
    val bounds: Bounds
        get() = Bounds(points.minOf { it.x }, points.minOf { it.y }, points.maxOf { it.x }, points.maxOf { it.y })

    val length: Float
        get() = points.zipWithNext { a, b -> hypot(b.x - a.x, b.y - a.y) }.sum()

    val duration: Long get() = points.last().time - points.first().time

    /** The horizontal span of each pass between turns along the x axis, ignoring moves shorter than [slop]. */
    fun horizontalPasses(slop: Float): List<Float> {
        val passes = mutableListOf<Float>()
        var direction = 0
        var start = points.first().x
        var extreme = start
        for (point in points) {
            val x = point.x
            if (direction == 0) {
                val delta = x - start
                if (abs(delta) >= slop) {
                    direction = if (delta > 0f) 1 else -1
                    extreme = x
                }
            } else if ((x - extreme) * direction > 0f) {
                extreme = x
            } else if ((extreme - x) * direction >= slop) {
                passes += abs(extreme - start)
                start = extreme
                extreme = x
                direction = -direction
            }
        }
        if (direction != 0) passes += abs(extreme - start)
        return passes
    }
}

/**
 * What a stroke means, the way iPad Scribble's basics read it: a short touch is a tap, a back-and-forth scribble is a
 * scratch-out, anything else is writing. The sizes are in pixels the caller scales from dp.
 */
object StrokeShapes {
    /** A touch no longer than [slop] of travel and [maxMillis] of time is a tap. */
    fun isTap(stroke: InkStroke, slop: Float, maxMillis: Long = TAP_MILLIS) = stroke.length <= slop && stroke.duration <= maxMillis

    /**
     * A scribble: wide for its height, turning back at least [MIN_REVERSALS] times, with each pass between two
     * reversals covering at least [PASS_SHARE] of the stroke's width.
     */
    fun isScratchOut(stroke: InkStroke, unit: Float): Boolean {
        val bounds = stroke.bounds
        if (bounds.width < SCRATCH_WIDTH * unit || bounds.height > bounds.width) return false
        val passes = stroke.horizontalPasses(slop = SCRATCH_SLOP * unit)
        if (passes.size - 1 < MIN_REVERSALS) return false
        val minSpan = bounds.width * PASS_SHARE
        return passes.subList(1, passes.lastIndex).all { it >= minSpan }
    }

    const val TAP_MILLIS = 300L
    const val MIN_REVERSALS = 3
    private const val SCRATCH_WIDTH = 6f
    private const val SCRATCH_SLOP = 1.5f
    private const val PASS_SHARE = 0.5f
}
