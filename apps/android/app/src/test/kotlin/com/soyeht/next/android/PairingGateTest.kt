package com.soyeht.next.android

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PairingGateTest {
    @Test
    fun secondBeginWhileWorkingDoesNothing() {
        val gate = PairingGate()
        val first = gate.begin()
        assertNotNull(first)
        assertNull(gate.begin())
        assertTrue(gate.isWorking(first!!))
        assertTrue(gate.cancel())
        assertNotNull(gate.begin())
    }

    @Test
    fun cancelBeforeCommitWritesNothing() {
        val gate = PairingGate()
        val attempt = gate.begin()!!
        assertTrue(gate.cancel())
        var wrote = false
        assertFalse(gate.commit(attempt) { wrote = true })
        assertFalse(wrote)
    }

    @Test
    fun cancelDuringCommitDoesNotWaitForDiskAndFindsPairingDone() {
        val gate = PairingGate()
        val attempt = gate.begin()!!
        val entered = CountDownLatch(1)
        val release = CountDownLatch(1)
        val committed = AtomicBoolean(false)
        val writer = Thread {
            committed.set(gate.commit(attempt) {
                entered.countDown()
                assertTrue(release.await(5, TimeUnit.SECONDS))
            })
        }
        writer.start()
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        assertFalse(gate.cancel())
        release.countDown()
        writer.join(5000)
        assertTrue(committed.get())
    }
}
