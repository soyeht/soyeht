package com.soyeht.next.android

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import org.junit.Assert.assertEquals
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
        assertEquals(first, gate.cancel())
        assertNotNull(gate.begin())
    }

    @Test
    fun cancelBeforeCommitWritesNothing() {
        val gate = PairingGate()
        val attempt = gate.begin()!!
        assertEquals(attempt, gate.cancel())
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
        assertNull(gate.cancel())
        release.countDown()
        writer.join(5000)
        assertTrue(committed.get())
    }

    private class FakeCore : AutoCloseable {
        var closes = 0

        fun ping(): String {
            check(closes == 0) { "closed" }
            return "ok"
        }

        override fun close() {
            closes += 1
        }
    }

    @Test
    fun coreHandleIgnoresCallsAfterClose() {
        val fake = FakeCore()
        val handle = CoreHandle(fake)
        assertEquals("ok", handle.use { it.ping() })
        handle.close()
        handle.close()
        assertTrue(handle.isClosed)
        assertEquals(1, fake.closes)
        assertNull(handle.use { it.ping() })
    }

    @Test
    fun coreHandleWaitsForInFlightCallBeforeClosing() {
        val fake = FakeCore()
        val handle = CoreHandle(fake)
        val entered = CountDownLatch(1)
        val release = CountDownLatch(1)
        var result: String? = null
        val worker = Thread {
            result = handle.use {
                entered.countDown()
                assertTrue(release.await(1, TimeUnit.SECONDS))
                it.ping()
            }
        }
        worker.start()
        assertTrue(entered.await(1, TimeUnit.SECONDS))
        handle.close()
        assertTrue(handle.isClosed)
        assertEquals(0, fake.closes)
        assertNull(handle.use { it.ping() })
        release.countDown()
        worker.join(1000)
        assertEquals("ok", result)
        assertEquals(1, fake.closes)
    }

    @Test
    fun accessFailureReplacesIdleOrFailedButKeepsOpenPairing() {
        assertEquals(
            Pairing.Failed("lost"),
            pairingAfterAccessFailure(Pairing.Idle, "lost"),
        )
        assertEquals(
            Pairing.Failed("lost"),
            pairingAfterAccessFailure(Pairing.Failed("old"), "lost"),
        )
        val confirm = Pairing.Confirm("soyeht-next://pair?x", "host", replaces = true)
        assertEquals(confirm, pairingAfterAccessFailure(confirm, "lost"))
        val working = Pairing.Working("fp", waiting = true)
        assertEquals(working, pairingAfterAccessFailure(working, "lost"))
    }
}
