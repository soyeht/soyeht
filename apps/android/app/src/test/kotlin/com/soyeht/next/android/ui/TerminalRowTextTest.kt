package com.soyeht.next.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TerminalRowTextTest {
    @Test
    fun joinsRunsAndTrimsTrailingSpaces() {
        assertEquals("  ls -la", terminalRowText(listOf("  ls ", "-la   ")))
    }

    @Test
    fun blankOrEmptyRowIsNotAStop() {
        assertNull(terminalRowText(emptyList()))
        assertNull(terminalRowText(listOf("   ", "\t")))
    }
}
