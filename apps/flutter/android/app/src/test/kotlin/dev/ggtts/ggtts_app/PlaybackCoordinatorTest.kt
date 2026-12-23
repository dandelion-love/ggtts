package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test

class PlaybackCoordinatorTest {
    private class Focus : PlaybackFocus {
        var callback: ((Boolean) -> Unit)? = null
        var releases = 0
        override fun acquire(onLoss: (Boolean) -> Unit): Boolean { callback = onLoss; return true }
        override fun release() { releases++ }
    }
    private class Sink : ControlledPcmSink {
        var released = 0
        var position = 0L
        var presentationOk = true
        var revision = 0L
        var ready = true
        var adaptiveRoute: RouteBaseline? = null
        var headHook: (() -> Unit)? = null
        var writeLimit = Int.MAX_VALUE
        var failWrite = false
        var probe: RecoveryProbe? = null
        var resetOnFlush = false
        var failFlush = false
        var start = 0
        override fun startFrames() = start
        override fun play() {}
        override fun pause() {}
        override fun write(samples: FloatArray, offset: Int, count: Int): Int {
            check(!failWrite)
            return minOf(count, writeLimit)
        }
        override fun head(): Long { headHook?.invoke(); return position }
        override fun presentationValid() = presentationOk
        override fun routeRevision() = revision
        override fun routeReady() = ready
        override fun adaptiveObservation() = adaptiveRoute?.adaptiveObservation()
            ?: longArrayOf(revision, if (presentationOk) 1 else 0, if (ready) 1 else 0)
        override fun recoveryRoute() = probe?.routeId
        override fun recoveryProbe() = probe
        override fun flush() { check(!failFlush); if (resetOnFlush) position = 0 }
        override fun release() { released++ }
    }

    @Test fun flushKeepsTheStateAndCountsOnlyWhatPlayed() {
        val sink = Sink().also { it.resetOnFlush = true }
        val c = PlaybackCoordinator(Focus()) { _, _ -> sink }
        val id = c.reserve()
        assertEquals(-1L, c.flush(id)) // not initialized
        assertEquals(0, c.init(id, 24000))
        assertEquals(10, c.push(id, FloatArray(10)))
        sink.position = 3
        assertEquals(3L, c.flush(id))
        assertEquals(1, c.status(id)) // still playing
        assertEquals(3L, c.head(id))
        assertEquals(3L, c.submitted(id))
        assertEquals(2, c.push(id, FloatArray(2)))
        sink.position = 1 // the track counts from the flush
        assertEquals(4L, c.head(id))
        assertEquals(5L, c.submitted(id))
        assertEquals(0, c.pause(id))
        sink.position = 2
        assertEquals(5L, c.flush(id))
        assertEquals(2, c.status(id)) // still paused
        assertEquals(-2, c.push(id, FloatArray(1)))
        assertEquals(0, c.resume(id))
        assertEquals(1, c.push(id, FloatArray(1)))
        assertEquals(6L, c.submitted(id))
        sink.failFlush = true
        assertEquals(-1L, c.flush(id))
        assertEquals(-2, c.status(id)) // a failed flush fails the session, as a failed write does
        assertEquals(-1, c.release(id))
        assertEquals(-1L, c.flush(id))
    }
    @Test fun theStartThresholdAndTheLastHeadReachTheCaller() {
        val sink = Sink().also { it.start = 2420 }
        val c = PlaybackCoordinator(Focus()) { _, _ -> sink }
        val id = c.reserve()
        assertEquals(-1L, c.startFrames(id)) // not initialized
        assertEquals(-1L, c.lastHead(id))
        assertEquals(0, c.init(id, 24000))
        assertEquals(2420L, c.startFrames(id))
        assertEquals(10, c.push(id, FloatArray(10)))
        sink.position = 4
        assertEquals(4L, c.head(id))
        // The last head is what the read last checked: the track is not asked.
        sink.position = 7
        assertEquals(4L, c.lastHead(id))
        // So a device that has just changed cannot end the read through it.
        sink.headHook = { throw IllegalStateException("route changed") }
        assertEquals(4L, c.lastHead(id))
        assertEquals(1, c.status(id))
        // A fresh check fails the read, as before.
        assertEquals(-1L, c.head(id))
        assertTrue(c.status(id) < 0)
        assertEquals(-1L, c.lastHead(id))
    }
    @Test fun aTakenProducerRefusesTheReadsOwnWrites() {
        val sink = Sink().also { it.resetOnFlush = true }
        val c = PlaybackCoordinator(Focus()) { _, _ -> sink }
        val id = c.reserve()
        assertEquals(-1L, c.takeProducer(id)) // not initialized
        assertEquals(0, c.init(id, 24000))
        assertEquals(-10, c.push(id, FloatArray(4), 1L))
        assertEquals(10, c.push(id, FloatArray(10)))
        assertEquals(1L, c.takeProducer(id))
        assertEquals(-10, c.push(id, FloatArray(4))) // the read's own write lands nowhere
        assertEquals(10L, c.submitted(id))
        sink.position = 3
        assertEquals(3L, c.flush(id))
        assertEquals(4, c.push(id, FloatArray(4), 1L))
        assertEquals(7L, c.submitted(id))
        assertEquals(0, c.pause(id))
        assertEquals(-10, c.push(id, FloatArray(1))) // refused before the pause says wait
        assertEquals(-2, c.push(id, FloatArray(1), 1L))
        assertEquals(0, c.resume(id))
        assertEquals(2L, c.takeProducer(id))
        assertEquals(-10, c.push(id, FloatArray(1), 1L))
        assertEquals(0, c.stop(id))
        assertEquals(-1L, c.takeProducer(id))
        assertEquals(0, c.release(id))
        // The next read starts again with the read itself as the producer.
        val next = c.reserve()
        assertEquals(0, c.init(next, 24000))
        assertEquals(2, c.push(next, FloatArray(2)))
    }
    @Test fun cleanStopIsDistinctFromFailureAndStaleSessions() {
        val focus = Focus()
        val sink = Sink().also { it.writeLimit = 0 }
        val c = PlaybackCoordinator(focus) { _, _ -> sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        // Fill a bounded queue while output cannot advance, then Stop wins
        // before the next retry. Its return is linearized by the coordinator.
        repeat(235) { c.push(id, FloatArray(2048)) }
        assertEquals(0, c.push(id, FloatArray(1))) // full: the producer must retry
        assertEquals(0, c.stop(id))
        assertEquals(-5, c.push(id, FloatArray(1)))
        assertEquals(0, c.release(id))
        assertEquals(-3, c.push(id, FloatArray(1)))

        val other = c.reserve()
        assertEquals(0, c.init(other, 24000))
        focus.callback!!(false)
        assertEquals(-3, c.push(other, FloatArray(1)))
        assertEquals(-1, c.stop(other))
        assertEquals(-3, c.push(other, FloatArray(1)))
        c.release(other)
    }

    @Test fun outputTimingFencesRouteResetLateSessionsAndFailedWrites() {
        val tracks = mutableListOf<Sink>()
        lateinit var route: () -> Unit
        val c = PlaybackCoordinator(Focus()) { _, listener ->
            route = listener
            Sink().also { tracks.add(it) }
        }
        val first = c.reserve()
        assertNull(c.outputTiming(first))
        assertEquals(0, c.init(first, 24000))
        val sink = tracks.single()
        sink.adaptiveRoute = RouteBaseline().also { it.initialEvent(1) }
        assertEquals(8, c.push(first, FloatArray(8)))
        sink.position = 4
        assertArrayEquals(longArrayOf(0, 8, 8, 0, 4, 0), c.outputTiming(first))
        sink.position = 2
        assertArrayEquals(longArrayOf(0, 8, 8, 0, -1, 0), c.outputTiming(first))
        assertEquals(1, c.status(first)) // Reading a bad diagnostic cursor does not stop playback.
        sink.position = 5
        assertArrayEquals(longArrayOf(0, 8, 8, 0, -1, 0), c.outputTiming(first))
        sink.revision = 1
        sink.presentationOk = false
        sink.adaptiveRoute!!.initialEvent(2)
        route()
        assertArrayEquals(longArrayOf(1, 8, 8, 0, -1, 0), c.outputTiming(first))
        assertEquals(0, c.stop(first))
        assertNull(c.outputTiming(first))
        assertEquals(0, c.release(first))

        val second = c.reserve()
        assertNotEquals(first, second)
        assertEquals(0, c.init(second, 24000))
        assertNull(c.outputTiming(first))
        assertArrayEquals(longArrayOf(0, 0, 0, 0, 0, 0), c.outputTiming(second))
        tracks.last().failWrite = true
        assertEquals(-3, c.push(second, FloatArray(1)))
        assertNull(c.outputTiming(second))
        c.release(second)
    }

    @Test fun adaptiveSnapshotBoundsAndLifecycle() {
        val sink = Sink()
        val c = PlaybackCoordinator(Focus()) { _, _ -> sink }
        val id = c.reserve()
        assertEquals(0L, c.adaptiveProgress(id)[0])
        assertEquals(0, c.init(id, 24000))
        sink.ready = false
        assertEquals(0L, c.adaptiveProgress(id)[0])
        sink.ready = true
        assertEquals(4, c.push(id, FloatArray(4)))
        sink.position = 3
        assertArrayEquals(longArrayOf(1, 3, 4, 0, 1), c.adaptiveProgress(id))
        assertEquals(0, c.pause(id))
        assertArrayEquals(longArrayOf(1, 3, 4, 0, 2), c.adaptiveProgress(id))
        assertEquals(0, c.resume(id))
        assertEquals(0, c.stop(id))
        assertEquals(-2L, c.adaptiveProgress(id)[0])
        assertEquals(0, c.release(id))
        assertEquals(-1L, c.adaptiveProgress(id)[0])
    }
    @Test fun adaptiveSnapshotPreservesOnlyEarlierValidObservationAfterRoute() {
        val sink = Sink()
        lateinit var route: () -> Unit
        val c = PlaybackCoordinator(Focus()) { _, listener -> route = listener; sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        sink.writeLimit = 2
        // The software queue accepts all four; submitted counts accepted frames.
        assertEquals(4, c.push(id, FloatArray(4)))
        sink.position = 1
        val earlier = c.adaptiveProgress(id)
        assertArrayEquals(longArrayOf(1, 1, 4, 0, 1), earlier)
        sink.presentationOk = false
        sink.revision++
        route()
        assertArrayEquals(longArrayOf(1, 1, 4, 0, 1), earlier)
        assertEquals(-1L, c.adaptiveProgress(id)[0])
        assertEquals(0, c.release(id))
    }
    @Test fun adaptiveSnapshotRejectsSaturatedRevision() {
        val sink = Sink()
        val c = PlaybackCoordinator(Focus()) { _, _ -> sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        sink.revision = Long.MAX_VALUE
        assertEquals(-1L, c.adaptiveProgress(id)[0])
        assertEquals(0, c.release(id))
    }

    @Test fun adaptiveSnapshotRejectsRouteChangeDuringHeadRead() {
        val sink = Sink()
        val c = PlaybackCoordinator(Focus()) { _, _ -> sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        assertEquals(4, c.push(id, FloatArray(4)))
        sink.position = 3
        sink.headHook = { sink.revision++ }
        assertEquals(-1L, c.adaptiveProgress(id)[0])
        sink.headHook = null
        sink.presentationOk = false
        assertEquals(-1L, c.adaptiveProgress(id)[0])
        assertEquals(0, c.release(id))
    }

    @Test fun sameRouteNotificationKeepsOnlyAdaptiveTrackAccounting() {
        val sink = Sink()
        val baseline = RouteBaseline()
        assertTrue(baseline.initialEvent(7))
        sink.adaptiveRoute = baseline
        lateinit var route: () -> Unit
        val c = PlaybackCoordinator(Focus()) { _, listener -> route = listener; sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        assertEquals(4, c.push(id, FloatArray(4)))
        sink.position = 1
        assertArrayEquals(longArrayOf(1, 1, 4, 0, 1), c.adaptiveProgress(id))
        // An underrun can leave the head unchanged; a same-ID callback is
        // tolerated only for track accounting, not presentation following.
        assertFalse(baseline.initialEvent(7))
        route()
        assertEquals(0, c.trackingValid(id))
        assertArrayEquals(longArrayOf(1, 1, 4, 0, 1), c.adaptiveProgress(id))
        sink.position = 3
        assertArrayEquals(longArrayOf(1, 3, 4, 0, 1), c.adaptiveProgress(id))
        assertFalse(baseline.initialEvent(8))
        route()
        assertFalse(baseline.initialEvent(7))
        route()
        assertEquals(-1L, c.adaptiveProgress(id)[0])
        c.release(id)
    }

    @Test fun duplicateDuringAdaptiveHeadReadFencesSnapshot() {
        val sink = Sink()
        val baseline = RouteBaseline()
        assertTrue(baseline.initialEvent(7))
        sink.adaptiveRoute = baseline
        val c = PlaybackCoordinator(Focus()) { _, _ -> sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        assertEquals(4, c.push(id, FloatArray(4)))
        sink.position = 2
        sink.headHook = { baseline.initialEvent(7) }
        assertEquals(-1L, c.adaptiveProgress(id)[0])
        sink.headHook = null
        c.release(id)
    }

    @Test fun routeChangeDisablesFollowingWithoutStoppingPlayback() {
        val focus = Focus()
        val sinks = mutableListOf<Sink>()
        val routes = mutableListOf<() -> Unit>()
        val events = mutableListOf<String>()
        val c = PlaybackCoordinator(focus, { events.add(it) }) { _, route ->
            routes.add(route); Sink().also(sinks::add)
        }
        val first = c.reserve()
        assertEquals(0, c.init(first, 24000))
        assertEquals(2, c.push(first, FloatArray(2)))
        // The sink observes a route event before the serialized callback can
        // acquire the coordinator lock. Following must already be withheld.
        sinks[0].presentationOk = false
        assertEquals(0, c.trackingValid(first))
        routes[0]()
        assertEquals(1, c.status(first))
        assertEquals(0, c.trackingValid(first))
        assertEquals(2, c.push(first, FloatArray(2)))
        assertEquals(0, c.release(first))
        assertEquals(1, sinks[0].released)
        val second = c.reserve()
        assertEquals(0, c.init(second, 24000))
        routes[0]()
        assertEquals(1, c.status(second))
        assertEquals(1, c.trackingValid(second))
        assertEquals(listOf("route changed; following unavailable"), events)
        assertEquals(0, c.release(second))
    }
    @Test fun focusLossAfterHeadBeforeCleanupNeverSucceeds() {
        val focus = Focus()
        val sink = Sink()
        val c = PlaybackCoordinator(focus) { _, _ -> sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        assertEquals(2, c.push(id, FloatArray(2)))
        sink.position = 2
        assertEquals(2L, c.head(id))
        focus.callback!!(false)
        assertEquals(-1, c.release(id))
        assertEquals(1, sink.released)
    }
    @Test fun routeNotificationDisablesFollowing() {
        val focus = Focus()
        lateinit var route: () -> Unit
        val c = PlaybackCoordinator(focus) { _, listener -> route = listener; Sink() }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        route()
        assertEquals(1, c.status(id))
        assertEquals(0, c.trackingValid(id))
        assertEquals(0, c.release(id))
    }
    @Test fun routeChangeDuringInitializationDisablesFollowing() {
        val focus = Focus()
        val sink = Sink()
        val c = PlaybackCoordinator(focus) { _, route -> route(); sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        assertEquals(1, c.status(id))
        assertEquals(0, c.trackingValid(id))
        assertEquals(0, c.release(id))
        assertEquals(1, sink.released)
    }

    @Test fun lifecycleInterruptionFailsBeforeCleanup() {
        val sink = Sink()
        val c = PlaybackCoordinator(Focus()) { _, _ -> sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        c.interruptActive()
        assertEquals(-2, c.status(id))
        assertEquals(-1, c.release(id))
        assertEquals(1, sink.released)
    }

    @Test fun diagnostic_recovery_fences_old_audio_and_restarts_on_each_route() {
        val events = mutableListOf<String>()
        val sink = Sink()
        lateinit var route: () -> Unit
        val c = PlaybackCoordinator(Focus(), { events.add(it) }, true) { _, listener ->
            route = listener; sink
        }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        assertEquals(10, c.push(id, FloatArray(10)))
        sink.position = 10
        sink.probe = RecoveryProbe(3, 10, 10, 10)
        route() // Fence is the ten frames already submitted.
        assertEquals(1L, c.recoveryGeneration(id))
        assertEquals(-1L, c.recoveryFrame(id))
        assertEquals(10, c.push(id, FloatArray(10)))
        sink.position = 12
        sink.probe = RecoveryProbe(3, 11, 20, 20)
        assertEquals(12L, c.head(id))
        assertFalse(events.contains("post-route timestamp candidate verified"))
        sink.position = 14
        sink.probe = RecoveryProbe(3, 13, 30, 30)
        assertEquals(14L, c.head(id))
        assertEquals(1, events.count { it == "post-route timestamp candidate verified" })
        assertEquals(10L, c.recoveryFence(id))
        assertEquals(13L, c.recoveryFrame(id))
        assertEquals(20L, c.recoverySubmitted(id))
        sink.revision++ // Listener notices a later route before the coordinator callback runs.
        assertEquals(-1L, c.recoveryGeneration(id))
        route() // A later event fences all twenty submitted frames.
        assertEquals(2L, c.recoveryGeneration(id))
        sink.position = 20
        sink.probe = RecoveryProbe(3, 19, 40, 40)
        assertEquals(20L, c.head(id))
        assertEquals(1, events.count { it == "post-route timestamp candidate verified" })
        assertEquals(0, c.release(id))
    }

    @Test fun aFlushAfterARouteChangeStartsRecoveryAgainAtTheFlush() {
        val events = mutableListOf<String>()
        val sink = Sink().also { it.resetOnFlush = true }
        lateinit var route: () -> Unit
        val c = PlaybackCoordinator(Focus(), { events.add(it) }, true) { _, listener ->
            route = listener; sink
        }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        assertEquals(10, c.push(id, FloatArray(10)))
        sink.position = 10
        sink.probe = RecoveryProbe(3, 10, 10, 10)
        route() // headphones in: following waits for the recovery
        assertEquals(1L, c.recoveryGeneration(id))
        assertEquals(20, c.push(id, FloatArray(20)))
        sink.position = 12
        assertEquals(12L, c.flush(id)) // a move, before the recovery was verified
        assertEquals(2L, c.recoveryGeneration(id))
        assertEquals(12L, c.recoveryFence(id)) // fenced at the flush, not dropped
        assertEquals(10, c.push(id, FloatArray(10)))
        sink.position = 2 // the track counts from the flush: 14 in the read's frames
        sink.probe = RecoveryProbe(3, 1, 20, 20)
        assertEquals(14L, c.head(id))
        sink.position = 4
        sink.probe = RecoveryProbe(3, 3, 30, 30)
        assertEquals(16L, c.head(id))
        assertEquals(1, events.count { it == "post-route timestamp candidate verified" })
        assertEquals(2, events.count { it == "post-route recovery fence established" })
        assertEquals(0, c.release(id))
    }

    @Test fun adaptiveProgressCountsFromTheReadAfterAFlush() {
        val sink = Sink().also { it.resetOnFlush = true }
        val c = PlaybackCoordinator(Focus()) { _, _ -> sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        assertEquals(10, c.push(id, FloatArray(10)))
        sink.position = 3
        assertEquals(3L, c.flush(id))
        assertArrayEquals(longArrayOf(1, 3, 3, 0, 1), c.adaptiveProgress(id))
        assertEquals(4, c.push(id, FloatArray(4)))
        sink.position = 2
        assertArrayEquals(longArrayOf(1, 5, 7, 0, 1), c.adaptiveProgress(id))
        assertEquals(0, c.release(id))
    }

    @Test fun aFlushFromAnOldSessionTouchesNothing() {
        val sink = Sink()
        val c = PlaybackCoordinator(Focus()) { _, _ -> sink }
        val old = c.reserve()
        assertEquals(0, c.init(old, 24000))
        assertEquals(0, c.release(old))
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        assertEquals(10, c.push(id, FloatArray(10)))
        sink.position = 4
        assertEquals(-1L, c.flush(old))
        assertEquals(-1L, c.takeProducer(old))
        assertEquals(1, c.status(id))
        assertEquals(10L, c.submitted(id))
        assertEquals(10, c.push(id, FloatArray(10)))
        assertEquals(0, c.release(id))
    }

    @Test fun aFlushWithNoRouteChangeStartsNoRecovery() {
        val events = mutableListOf<String>()
        val sink = Sink().also { it.resetOnFlush = true; it.probe = RecoveryProbe(3, 0, 0, 0) }
        val c = PlaybackCoordinator(Focus(), { events.add(it) }, true) { _, _ -> sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        assertEquals(10, c.push(id, FloatArray(10)))
        sink.position = 4
        assertEquals(4L, c.flush(id))
        assertEquals(1, c.trackingValid(id)) // following was never off
        assertFalse(events.contains("post-route recovery fence established"))
        assertEquals(0, c.release(id))
    }

    /** Each cause stays readable through teardown until release, and is
     *  distinct from Stop and from a generic output failure (#1082). */
    @Test fun interruptionReasonSurvivesTeardownAndSeparatesCauses() {
        fun session(cause: (PlaybackCoordinator, Focus, Sink, Long) -> Unit): Pair<Int, Int> {
            val focus = Focus()
            val sink = Sink()
            val c = PlaybackCoordinator(focus) { _, _ -> sink }
            val id = c.reserve()
            assertEquals(0, c.init(id, 24000))
            assertEquals(InterruptionReason.NONE, c.reason(id))
            cause(c, focus, sink, id)
            val observed = c.status(id) to c.reason(id)
            // A late focus callback after teardown does not rewrite the cause.
            focus.callback?.invoke(false)
            assertEquals(observed.second, c.reason(id))
            c.release(id)
            assertEquals(-1, c.reason(id))
            return observed
        }
        assertEquals(-2 to InterruptionReason.FOCUS_TRANSIENT,
            session { _, focus, _, _ -> focus.callback!!(true) })
        assertEquals(-2 to InterruptionReason.FOCUS_PERMANENT,
            session { _, focus, _, _ -> focus.callback!!(false) })
        assertEquals(-2 to InterruptionReason.ACTIVITY_STOPPED,
            session { c, _, _, _ -> c.interruptActive() })
        assertEquals(-2 to InterruptionReason.OUTPUT_FAILED,
            session { c, _, sink, id -> sink.failWrite = true; assertEquals(-3, c.push(id, FloatArray(4))) })
        // Stop is not an interruption.
        assertEquals(3 to InterruptionReason.NONE,
            session { c, _, _, id -> assertEquals(0, c.stop(id)) })
        // A new session starts with no cause.
        val focus = Focus()
        val c = PlaybackCoordinator(focus) { _, _ -> Sink() }
        val first = c.reserve()
        assertEquals(0, c.init(first, 24000))
        focus.callback!!(true)
        c.release(first)
        val second = c.reserve()
        assertEquals(0, c.init(second, 24000))
        assertEquals(InterruptionReason.NONE, c.reason(second))
        c.release(second)
    }
}
