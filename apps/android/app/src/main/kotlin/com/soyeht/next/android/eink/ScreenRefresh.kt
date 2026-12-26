package com.soyeht.next.android.eink

import android.os.Build
import android.util.Log
import android.view.View
import com.soyeht.next.android.R
import java.lang.reflect.InvocationTargetException

/**
 * Control of how an e-ink panel refreshes a view (ADR 0155). A Boox's firmware lets an app pick the waveform
 * a view is drawn with: a quick partial one that ghosts, or a slow full one that clears the ghosts.
 * Anywhere else there is nothing to control and every call does nothing.
 */
interface ScreenRefresh {
    /** The panel is one this adapter controls: the "Refresh screen" action is worth showing. */
    val available: Boolean

    /** The view's usual mode: partial, optimised for text pages, with the least ghosting for its speed. */
    fun textMode()

    /** Puts the view in its usual text mode when nothing else holds the fast mode. */
    fun ensureTextMode() = textMode()

    /** Output is streaming: the fastest mode, which draws in black and white and leaves ghosts. */
    fun fastMode()

    /** One full-screen refresh in the clean mode: it flashes, and clears what the fast modes left. */
    fun fullRefresh()

    companion object {
        /**
         * The adapter of [view] on [manufacturer]'s device: a Boox's, or one that does nothing. The view keeps it, so
         * the terminal and the pen, which draw on the same view, share one.
         */
        fun forView(view: View, manufacturer: String = Build.MANUFACTURER): ScreenRefresh {
            if (!manufacturer.equals(BOOX_MANUFACTURER, ignoreCase = true)) return NoRefresh
            (view.getTag(R.id.screen_refresh) as? ScreenRefresh)?.let { return it }
            val boox = BooxRefresh.of(view) ?: return NoRefresh
            return SharedRefresh(boox).also { view.setTag(R.id.screen_refresh, it) }
        }
    }
}

/**
 * Coordinates the shared panel mode of one view so a terminal losing focus does not undo the fast mode
 * the pen has just asked for.
 */
internal class SharedRefresh(private val inner: ScreenRefresh) : ScreenRefresh {
    private var fastHolders = 0

    /** A full refresh was asked for while the fast mode was held: it is made when that ends. */
    private var owed = false

    override val available get() = inner.available

    override fun ensureTextMode() {
        if (fastHolders == 0) inner.textMode()
    }

    override fun fastMode() {
        if (fastHolders == 0) inner.fastMode()
        fastHolders += 1
    }

    override fun textMode() {
        if (fastHolders > 0) fastHolders -= 1
        if (fastHolders > 0) return
        inner.textMode()
        if (owed) fullRefresh()
    }

    override fun fullRefresh() {
        owed = fastHolders > 0
        if (!owed) inner.fullRefresh()
    }
}

private const val BOOX_MANUFACTURER = "ONYX"

/** A device with no e-ink panel to control. */
object NoRefresh : ScreenRefresh {
    override val available = false

    override fun textMode() = Unit

    override fun fastMode() = Unit

    override fun fullRefresh() = Unit
}

/**
 * A Boox's firmware adds two public methods to `android.view.View` (they are in its SDK listing, so no
 * hidden API is used): `setDefaultUpdateMode(int)`, the waveform a view is drawn with, and `refreshScreen(int)`,
 * which redraws the screen once in a waveform. They are looked up by reflection, so the app has no
 * compile-time dependency on the vendor: a firmware without them gives [NoRefresh], and a call that fails
 * turns the adapter off rather than disturbing the app.
 *
 * The mode numbers are the firmware's `UI_*_MODE` constants (the `ViewUpdateHelper` class of its framework,
 * read from the Note Air 3 C firmware); they name the modes of the vendor's EPD documentation:
 * REGAL (optimised partial update for text), ANIMATION (the fast black-and-white mode) and GC (full 16-grey refresh).
 */
class BooxRefresh private constructor(
    private val view: View,
    private val setDefault: java.lang.reflect.Method,
    private val refresh: java.lang.reflect.Method,
) : ScreenRefresh {
    private var working = true

    override val available get() = working

    override fun textMode() = call(setDefault, REGAL)

    override fun fastMode() = call(setDefault, ANIMATION)

    override fun fullRefresh() = call(refresh, GC)

    private fun call(method: java.lang.reflect.Method, mode: Int) {
        if (!working) return
        try {
            method.invoke(view, mode)
        } catch (failure: InvocationTargetException) {
            // The firmware refused the call: it is not one this adapter can drive, so it stops trying.
            stop(failure)
        } catch (failure: IllegalAccessException) {
            stop(failure)
        }
    }

    /** Says which kind of failure ended the adapter, never its message. */
    private fun stop(failure: Exception) {
        working = false
        Log.w(TAG, "the refresh adapter is off: ${failure.javaClass.simpleName}")
    }

    companion object {
        private const val TAG = "BooxRefresh"
        const val REGAL = 6
        const val ANIMATION = 4
        const val GC = 98

        /** The adapter, or null when the firmware has no such methods. */
        fun of(view: View): BooxRefresh? = try {
            val int = Int::class.javaPrimitiveType
            BooxRefresh(
                view,
                View::class.java.getMethod("setDefaultUpdateMode", int),
                View::class.java.getMethod("refreshScreen", int),
            )
        } catch (missing: NoSuchMethodException) {
            null
        }
    }
}
