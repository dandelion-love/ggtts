package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test

class ControlledPcmSessionTest {
    private class Fake : ControlledPcmSink {
        var pos = 0L
        var count = 0
        var released = 0
        var flushed = 0
        var fail = false
        override fun play() { check(!fail) }
        override fun pause() { check(!fail) }
        override fun write(samples: FloatArray, offset: Int, count: Int): Int {
            check(!fail)
            this.count++
            return minOf(count, 2)
        }
        override fun head(): Long { check(!fail); return pos }
        override fun flush() { flushed++ }
        override fun release() { released++ }
    }

    /** AudioTrack as far as a flush goes: plays in order, flushes only while paused, and its head restarts at 0 then. */
    private class Track(val capacity: Int = Int.MAX_VALUE) : ControlledPcmSink {
        val queued = ArrayDeque<Float>()
        val heard = mutableListOf<Float>()
        var headSinceFlush = 0L
        var playing = false
        var failFlush = false
        var released = 0
        override fun play() { playing = true }
        override fun pause() { playing = false }
        override fun write(samples: FloatArray, offset: Int, count: Int): Int {
            val n = minOf(count, capacity - queued.size)
            for (i in 0 until n) queued.addLast(samples[offset + i])
            return n
        }
        fun advance(frames: Int) { check(playing); repeat(frames) { heard.add(queued.removeFirst()); headSinceFlush++ } }
        override fun head() = headSinceFlush
        override fun flush() { check(!failFlush); if (!playing) { queued.clear(); headSinceFlush = 0 } }
        override fun release() { released++ }
    }

    /** A track the pump thread and the test both touch; records what reached it since its last flush. */
    private class SharedTrack(val capacity: Int) : ControlledPcmSink {
        private val queued = ArrayDeque<Float>()
        val sinceFlush = mutableListOf<Float>()
        private var playing = false
        @Synchronized override fun play() { playing = true }
        @Synchronized override fun pause() { playing = false }
        @Synchronized override fun write(samples: FloatArray, offset: Int, count: Int): Int {
            val n = minOf(count, capacity - queued.size)
            for (i in 0 until n) { queued.addLast(samples[offset + i]); sinceFlush.add(samples[offset + i]) }
            return n
        }
        @Synchronized fun play(frames: Int) { repeat(minOf(frames, queued.size)) { queued.removeFirst() } }
        @Synchronized override fun head() = 0L
        @Synchronized override fun flush() { if (!playing) { queued.clear(); sinceFlush.clear() } }
        override fun release() {}
        @Synchronized fun since() = sinceFlush.toList()
    }

    /** With the pump thread running, no frame from before a flush reaches the track after it. */
    @Test fun flushWithThePumpThreadRunningLetsNoOldFrameThrough() {
        repeat(200) { round ->
            val track = SharedTrack(capacity = 16)
            val s = ControlledPcmSession({ track }, pumpThread = true, pumpIntervalMs = 0)
            val id = s.open(24000)
            val player = Thread { repeat(400) { track.play(4); Thread.yield() } }
            player.start()
            repeat(8) { s.write(id, FloatArray(64) { 1f }) } // old: queued behind a small track
            s.flush(id)
            s.write(id, FloatArray(8) { -1f })
            player.join()
            Thread.sleep(2)
            val since = track.since()
            assertTrue("round $round: old frames after the flush: $since", since.none { it == 1f })
            s.stop(id)
        }
    }

    @Test fun flushWhilePlayingDropsQueuedAndWrittenAudioAndTheNextFramePlaysNext() {
        val track = Track(capacity = 4)
        val s = ControlledPcmSession({ track }, pumpThread = false)
        val id = s.open(24000)
        assertEquals(6, s.write(id, floatArrayOf(1f, 2f, 3f, 4f, 5f, 6f)))
        assertEquals(2, s.queuedFrames(id)) // the track holds four, the queue two
        track.advance(2)
        assertEquals(2L, s.flush(id))
        assertTrue(track.playing)
        assertEquals(0, s.queuedFrames(id))
        // The dropped frames leave the count: nothing waits for audio that will never play.
        assertEquals(ControlledPcmSession.Snapshot(2, 2, false), s.snapshot(id))
        assertEquals(1, s.write(id, floatArrayOf(9f)))
        track.advance(1)
        assertEquals(listOf(1f, 2f, 9f), track.heard)
        assertEquals(ControlledPcmSession.Snapshot(3, 3, false), s.snapshot(id))
        assertArrayEquals(longArrayOf(0, 3, 3, 0, 3, 0), s.outputTiming(id))
        s.stop(id)
    }

    @Test fun flushWhilePausedStaysPausedAndResumePlaysOnlyNewFrames() {
        val track = Track()
        val s = ControlledPcmSession({ track }, pumpThread = false)
        val id = s.open(24000)
        assertEquals(3, s.write(id, floatArrayOf(1f, 2f, 3f)))
        track.advance(1)
        s.pause(id)
        assertEquals(1L, s.flush(id))
        assertFalse(track.playing)
        assertEquals(ControlledPcmSession.Snapshot(1, 1, true), s.snapshot(id))
        assertEquals(0, s.write(id, floatArrayOf(7f))) // a paused session takes nothing
        s.resume(id)
        assertEquals(1, s.write(id, floatArrayOf(8f)))
        track.advance(1)
        assertEquals(listOf(1f, 8f), track.heard)
        // A second flush counts on from the first.
        assertEquals(2L, s.flush(id))
        assertEquals(ControlledPcmSession.Snapshot(2, 2, false), s.snapshot(id))
        s.stop(id)
    }

    @Test fun startFramesComeFromTheSinkAndOnlyForTheOpenSession() {
        val bridge = ControlledPcmSession({ object : ControlledPcmSink by Fake() {
            override fun startFrames() = 3840
        } }, pumpThread = false)
        val id = bridge.open(24000)
        assertEquals(3840L, bridge.startFrames(id))
        assertThrows(IllegalStateException::class.java) { bridge.startFrames(id + 1) }
        assertEquals(0L, ControlledPcmSession({ Fake() }, pumpThread = false).let { it.startFrames(it.open(24000)) })
    }

    @Test fun failedFlushClosesTheSessionOnce() {
        val track = Track()
        val s = ControlledPcmSession({ track }, pumpThread = false)
        val id = s.open(24000)
        s.write(id, floatArrayOf(1f, 2f))
        track.failFlush = true
        assertThrows(IllegalStateException::class.java) { s.flush(id) }
        assertEquals(1, track.released)
        assertThrows(IllegalStateException::class.java) { s.write(id, floatArrayOf(1f)) }
        assertEquals(1, track.released)
    }

    @Test fun partialPauseStopAndStaleSession() {
        val sinks = mutableListOf<Fake>()
        val bridge = ControlledPcmSession({ Fake().also(sinks::add) }, pumpThread = false)
        val first = bridge.open(24000)
        // Accepted whole; the sink takes two frames a call, so the pump writes it in two.
        assertEquals(4, bridge.write(first, FloatArray(4)))
        sinks[0].pos = 1
        assertEquals(ControlledPcmSession.Snapshot(4, 1, false), bridge.snapshot(first))
        bridge.pause(first)
        assertEquals(0, bridge.write(first, FloatArray(1)))
        assertEquals(2, sinks[0].count)
        bridge.resume(first)
        bridge.stop(first)
        assertEquals(1, sinks[0].released)
        assertEquals(1, sinks[0].flushed)
        val second = bridge.open(24000)
        assertTrue(second > first)
        assertThrows(IllegalStateException::class.java) { bridge.stop(first) }
        assertEquals(3, bridge.write(second, FloatArray(3)))
        bridge.stop(second)
    }

    @Test fun invalidHeadAndWriteFailureReleaseExactlyOnce() {
        val sink = Fake()
        val bridge = ControlledPcmSession({ sink }, pumpThread = false)
        val id = bridge.open(24000)
        bridge.write(id, FloatArray(4))
        sink.pos = 5 // past the four frames written
        assertThrows(IllegalStateException::class.java) { bridge.snapshot(id) }
        assertEquals(1, sink.released)
        assertThrows(IllegalStateException::class.java) { bridge.stop(id) }
        val retry = Fake()
        val next = ControlledPcmSession({ retry }, pumpThread = false)
        val nextId = next.open(24000)
        retry.fail = true
        assertThrows(IllegalStateException::class.java) { next.write(nextId, FloatArray(1)) }
        assertEquals(1, retry.released)
    }

    @Test fun rejectsSecondOpenAndNonzeroInitialHead() {
        val sink = Fake().apply { pos = 1 }
        val bridge = ControlledPcmSession({ sink }, pumpThread = false)
        assertThrows(IllegalStateException::class.java) { bridge.open(24000) }
        assertEquals(1, sink.released)
        val healthy = ControlledPcmSession({ Fake() }, pumpThread = false)
        val id = healthy.open(24000)
        assertThrows(IllegalStateException::class.java) { healthy.open(24000) }
        healthy.stop(id)
    }
    @Test fun headResetAndStopFailureAreTerminal() {
        val sink = Fake()
        val bridge = ControlledPcmSession({ sink }, pumpThread = false)
        val id = bridge.open(24000)
        bridge.write(id, FloatArray(4))
        sink.pos = 1
        bridge.snapshot(id)
        sink.pos = 0
        assertThrows(IllegalStateException::class.java) { bridge.snapshot(id) }
        assertEquals(1, sink.released)

        val stopSink = Fake()
        val stopped = ControlledPcmSession({ stopSink }, pumpThread = false)
        val stoppedId = stopped.open(24000)
        stopSink.fail = true
        assertThrows(IllegalStateException::class.java) { stopped.stop(stoppedId) }
        assertEquals(1, stopSink.released)
        assertThrows(IllegalStateException::class.java) { stopped.stop(stoppedId) }
    }

}
