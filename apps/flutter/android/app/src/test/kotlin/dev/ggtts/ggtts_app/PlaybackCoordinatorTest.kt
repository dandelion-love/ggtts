package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test

class PlaybackCoordinatorTest {
    private class Focus : PlaybackFocus {
        var callback: (() -> Unit)? = null
        var releases = 0
        override fun acquire(onLoss: () -> Unit): Boolean { callback = onLoss; return true }
        override fun release() { releases++ }
    }
    private class Sink : ControlledPcmSink {
        var released = 0
        var position = 0L
        var presentationOk = true
        var revision = 0L
        var ready = true
        var diagnostic = longArrayOf(0, 0)
        var headHook: (() -> Unit)? = null
        var writeLimit = Int.MAX_VALUE
        var probe: RecoveryProbe? = null
        override fun play() {}
        override fun pause() {}
        override fun write(samples: FloatArray, offset: Int, count: Int) = minOf(count, writeLimit)
        override fun head(): Long { headHook?.invoke(); return position }
        override fun presentationValid() = presentationOk
        override fun routeRevision() = revision
        override fun routeReady() = ready
        override fun routeDiagnostic() = diagnostic
        override fun recoveryRoute() = probe?.routeId
        override fun recoveryProbe() = probe
        override fun flush() {}
        override fun release() { released++ }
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
        assertEquals(-10L, c.adaptiveProgress(id)[0])
    }
    @Test fun adaptiveSnapshotPreservesOnlyEarlierValidObservationAfterRoute() {
        val sink = Sink()
        lateinit var route: () -> Unit
        val c = PlaybackCoordinator(Focus()) { _, listener -> route = listener; sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        sink.writeLimit = 2
        assertEquals(2, c.push(id, FloatArray(4)))
        sink.position = 1
        val earlier = c.adaptiveProgress(id)
        assertArrayEquals(longArrayOf(1, 1, 2, 0, 1), earlier)
        sink.presentationOk = false
        sink.revision++
        sink.diagnostic = longArrayOf(3, 2)
        route()
        assertArrayEquals(longArrayOf(1, 1, 2, 0, 1), earlier)
        assertArrayEquals(longArrayOf(-11, 3, 2, 2, 1), c.adaptiveProgress(id))
        assertEquals(0, c.release(id))
    }
    @Test fun adaptiveSnapshotRejectsSaturatedRevision() {
        val sink = Sink()
        val c = PlaybackCoordinator(Focus()) { _, _ -> sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        sink.revision = Long.MAX_VALUE
        assertEquals(-12L, c.adaptiveProgress(id)[0])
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
        assertEquals(-13L, c.adaptiveProgress(id)[0])
        sink.headHook = null
        sink.presentationOk = false
        assertEquals(-12L, c.adaptiveProgress(id)[0])
        assertEquals(0, c.release(id))
    }

    @Test fun diagnosticCapturesFirstInvalidationBeforeSubmission() {
        val sink = Sink()
        lateinit var route: () -> Unit
        val c = PlaybackCoordinator(Focus()) { _, listener -> route = listener; sink }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        sink.diagnostic = longArrayOf(3, 2)
        route()
        assertArrayEquals(longArrayOf(-11, 3, 2, 0, 0), c.adaptiveProgress(id))
        assertEquals(4, c.push(id, FloatArray(4)))
        sink.diagnostic = longArrayOf(3, 3)
        route()
        assertArrayEquals(longArrayOf(-11, 3, 3, 0, 0), c.adaptiveProgress(id))
        c.release(id)
    }

    @Test fun diagnosticSeparatesRangeFromHeadFailure() {
        val first = Sink()
        val c = PlaybackCoordinator(Focus()) { _, _ -> first }
        val id = c.reserve()
        assertEquals(0, c.init(id, 24000))
        first.position = 1
        assertEquals(-14L, c.adaptiveProgress(id)[0])
        c.release(id)
        val second = Sink()
        val c2 = PlaybackCoordinator(Focus()) { _, _ -> second }
        val id2 = c2.reserve()
        assertEquals(0, c2.init(id2, 24000))
        second.headHook = { throw IllegalStateException("plant") }
        assertEquals(-15L, c2.adaptiveProgress(id2)[0])
        c2.release(id2)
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
        focus.callback!!()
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

}
