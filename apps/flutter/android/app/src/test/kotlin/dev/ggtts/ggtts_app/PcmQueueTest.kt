package dev.ggtts.ggtts_app

import org.junit.Assert.*
import org.junit.Test

/**
 * The software FIFO in front of AudioTrack (#553): a handoff returns at once for a piece much longer than the
 * track's own buffer, the frames reach the track in order, a full FIFO pushes back, pause holds it and stop
 * discards it. The track here is planted: it holds [buffer] frames and plays only when the test says so.
 */
class PcmQueueTest {
    private class Track(private val buffer: Int) : ControlledPcmSink {
        val received = ArrayList<Float>()
        var inBuffer = 0
        var played = 0L
        var writes = 0
        var flushed = 0
        var released = 0
        var playing = false
        var fail = false
        override fun play() { playing = true }
        override fun pause() { playing = false }
        @Synchronized override fun write(samples: FloatArray, offset: Int, count: Int): Int {
            check(!fail)
            writes++
            val n = minOf(count, buffer - inBuffer)
            for (i in offset until offset + n) received.add(samples[i])
            inBuffer += n
            return n
        }
        @Synchronized override fun head(): Long = played
        override fun flush() { flushed++; inBuffer = 0 }
        override fun release() { released++ }
        /** The track plays [frames] of what it holds. */
        @Synchronized fun play(frames: Int) {
            val n = minOf(frames, inBuffer)
            inBuffer -= n
            played += n
        }
    }

    private val rate = 24000

    /** Hands [frames] over in the transport's 2048-frame writes; returns the frames accepted before the first refusal. */
    private fun handOver(session: ControlledPcmSession, id: Long, frames: Int, from: Int = 0): Int {
        var offset = 0
        while (offset < frames) {
            val n = minOf(2048, frames - offset)
            val chunk = FloatArray(n) { (from + offset + it).toFloat() }
            val taken = session.write(id, chunk)
            offset += taken
            if (taken < n) break
        }
        return offset
    }

    @Test fun capacityIsTwentySecondsBoundedBySampleCount() {
        assertEquals(480_000, pcmQueueCapacity(24000))
        assertEquals(960_000, pcmQueueCapacity(48000))
        assertEquals(960_000, pcmQueueCapacity(192000))
        for (bad in listOf(0, -1, 192001)) assertThrows(IllegalArgumentException::class.java) { pcmQueueCapacity(bad) }
    }

    @Test fun aPieceLongerThanTheTrackBufferIsAcceptedWithoutPlaybackAdvancing() {
        // 7.5 s, the length of the pieces measured blocking for their own duration, against an 85 ms track buffer.
        val track = Track(2048)
        val session = ControlledPcmSession({ track }, pumpThread = false)
        val id = session.open(rate)
        val piece = rate * 15 / 2
        assertEquals(piece, handOver(session, id, piece))
        assertEquals(0L, track.played)
        assertEquals(2048, track.received.size)
        assertEquals(piece - 2048, session.queuedFrames(id))
        assertEquals(ControlledPcmSession.Snapshot(piece.toLong(), 0, false), session.snapshot(id))
        session.stop(id)
    }

    @Test fun framesReachTheTrackInOrderAcrossPartialWrites() {
        val track = Track(1000)
        val session = ControlledPcmSession({ track }, pumpThread = false)
        val id = session.open(rate)
        val total = 50_000
        assertEquals(30_000, handOver(session, id, 30_000))
        var step = 0
        while (track.received.size < 30_000) {
            track.play(137 + (step++ % 5) * 211)
            assertTrue(session.pump(id))
        }
        assertEquals(20_000, handOver(session, id, 20_000, from = 30_000))
        while (track.received.size < total) {
            track.play(997)
            session.pump(id)
        }
        assertEquals((0 until total).map { it.toFloat() }, track.received)
        assertEquals(0, session.queuedFrames(id))
        session.stop(id)
    }

    @Test fun passiveTimingDoesNotChangePartialWritesBackpressureOrStop() {
        fun run(observe: Boolean): List<Float> {
            val track = Track(2)
            val session = ControlledPcmSession({ track }, pumpThread = false)
            val id = session.open(10) // 200 frames in the software FIFO.
            assertEquals(200, handOver(session, id, 205))
            assertEquals(2, handOver(session, id, 5, from = 200))
            if (observe) {
                assertArrayEquals(longArrayOf(0, 202, 2, 200, 0, 0), session.outputTiming(id))
            }
            assertEquals(0, session.write(id, FloatArray(3)))
            session.pause(id)
            if (observe) {
                assertArrayEquals(longArrayOf(0, 202, 2, 200, 0, 1), session.outputTiming(id))
            }
            assertEquals(0, session.write(id, FloatArray(3)))
            session.resume(id)
            track.play(1)
            assertTrue(session.pump(id))
            assertEquals(1, handOver(session, id, 3, from = 202))
            if (observe) {
                assertArrayEquals(longArrayOf(0, 203, 3, 200, 1, 0), session.outputTiming(id))
            }
            session.stop(id)
            assertFalse(session.pump(id))
            assertEquals(1, track.flushed)
            assertEquals(1, track.released)
            assertThrows(IllegalStateException::class.java) { session.outputTiming(id) }
            return track.received
        }
        assertEquals(listOf(0f, 1f, 2f), run(false))
        assertEquals(run(false), run(true))
    }

    @Test fun aFullQueuePushesBackUntilPlaybackMakesRoom() {
        val track = Track(2048)
        val session = ControlledPcmSession({ track }, pumpThread = false)
        val id = session.open(rate)
        val room = pcmQueueCapacity(rate) + 2048 // the queue's capacity plus what the track holds
        assertEquals(room, handOver(session, id, room + 10_000))
        assertEquals(0, session.write(id, FloatArray(2048)))
        // The track plays 1,000 frames: the pump moves 1,000 in, and exactly that much is accepted again.
        track.play(1000)
        assertTrue(session.pump(id))
        assertEquals(1000, session.write(id, FloatArray(2048) { -1f }))
        assertEquals(0, session.write(id, FloatArray(1)))
        assertEquals((room + 1000).toLong(), session.snapshot(id).submitted)
        session.stop(id)
    }

    @Test fun pauseHoldsTheQueueAndResumeContinuesInOrder() {
        val track = Track(100)
        val session = ControlledPcmSession({ track }, pumpThread = false)
        val id = session.open(rate)
        assertEquals(500, handOver(session, id, 500))
        session.pause(id)
        track.play(100)
        assertTrue(session.pump(id))
        assertEquals(100, track.received.size)
        assertEquals(0, session.write(id, FloatArray(10)))
        session.resume(id)
        assertEquals(200, track.received.size)
        while (track.received.size < 500) { track.play(100); session.pump(id) }
        assertEquals((0 until 500).map { it.toFloat() }, track.received)
        session.stop(id)
    }

    @Test fun stopDiscardsQueuedAudioAndClosesTheSession() {
        val track = Track(2048)
        val session = ControlledPcmSession({ track }, pumpThread = false)
        val id = session.open(rate)
        assertEquals(rate * 5, handOver(session, id, rate * 5))
        session.stop(id)
        assertEquals(1, track.flushed)
        assertEquals(1, track.released)
        track.play(2048)
        assertFalse(session.pump(id))
        assertEquals(2048, track.received.size)
        assertThrows(IllegalStateException::class.java) { session.write(id, FloatArray(1)) }
        assertThrows(IllegalStateException::class.java) { session.queuedFrames(id) }
        // A new session starts empty.
        val next = Track(2048)
        val again = ControlledPcmSession({ next }, pumpThread = false)
        val second = again.open(rate)
        assertEquals(0, again.queuedFrames(second))
        again.stop(second)
    }

    @Test fun aTrackFailingWhileThePumpWritesClosesTheSessionOnce() {
        val track = Track(10)
        val session = ControlledPcmSession({ track }, pumpThread = false)
        val id = session.open(rate)
        assertEquals(100, handOver(session, id, 100))
        track.fail = true
        track.play(10)
        assertFalse(session.pump(id))
        assertEquals(1, track.released)
        assertThrows(IllegalStateException::class.java) { session.write(id, FloatArray(1)) }
        assertThrows(IllegalStateException::class.java) { session.snapshot(id) }
    }

    @Test fun theHeadMayNotPassWhatWasWrittenToTheTrack() {
        val track = Track(100)
        val session = ControlledPcmSession({ track }, pumpThread = false)
        val id = session.open(rate)
        assertEquals(1000, handOver(session, id, 1000))
        track.played = 101 // accepted, but only 100 frames reached the track
        assertThrows(IllegalStateException::class.java) { session.snapshot(id) }
        assertEquals(1, track.released)
    }

    @Test fun thePumpThreadFeedsTheTrackWithoutFurtherCalls() {
        val track = Track(512)
        val session = ControlledPcmSession({ track }, pumpThread = true, pumpIntervalMs = 1)
        val id = session.open(rate)
        assertEquals(10_000, handOver(session, id, 10_000))
        val deadline = System.nanoTime() + 5_000_000_000L
        while (track.received.size < 10_000 && System.nanoTime() < deadline) {
            track.play(512)
            Thread.sleep(2)
        }
        assertEquals((0 until 10_000).map { it.toFloat() }, synchronized(track) { ArrayList(track.received) })
        session.stop(id)
        assertFalse(session.pump(id))
    }
}
