package dev.ggtts.ggtts_app

internal data class RecoveryProbe(val routeId: Int, val frame: Long, val timestampNanos: Long, val nowNanos: Long)

/** One fresh mono PCM output; all methods are serialized by [ControlledPcmSession]. */
internal interface ControlledPcmSink {
    fun play()
    fun pause()
    fun write(samples: FloatArray, offset: Int, count: Int): Int
    /** Unsigned track head. Presentation validity is tracked separately. */
    fun head(): Long
    /** False as soon as the output notices a route change. */
    fun presentationValid(): Boolean = true
    fun routeRevision(): Long = 0
    fun routeReady(): Boolean = true
    /** Adaptive head is software progress, not proof of audible continuity. */
    fun adaptiveHead(): Long = head()
    fun diagnosticHead(): Long? = adaptiveHead()
    fun adaptiveObservation(): LongArray = longArrayOf(routeRevision(), if (presentationValid()) 1 else 0, if (routeReady()) 1 else 0)
    fun recoveryRoute(): Int? = null
    /** Optional timestamp sample; it never changes output state. */
    fun recoveryProbe(): RecoveryProbe? = null
    fun flush()
    fun release()
    /** Frames the output must hold after a flush before it starts playing; 0 if it plays at once (#1397). */
    fun startFrames(): Int = 0
}

/** Frames the software queue holds before a write is refused: 20 s of mono PCM, at most 960,000 samples (3.84 MB).
 *  It matches the Dart side's `playbackBufferMs` and the miniaudio ring, so a piece of ordinary length is accepted
 *  whole and the caller can generate the next one while this one plays. */
internal fun pcmQueueCapacity(rate: Int): Int {
    require(rate in 1..192000)
    return minOf(rate.toLong() * 20, 960_000L).toInt()
}

/**
 * A single-owner output primitive for the Flutter transport.
 *
 * This class never claims playback completion.
 * IDs are not reused, writes are nonblocking and return accepted mono frames,
 * and a snapshot refers only to this exact sink. Callers must serialize
 * snapshot accounting with writes, track route validity separately, and apply
 * their own deadline.
 *
 * A write is accepted into a bounded FIFO ([pcmQueueCapacity] frames) and
 * returns at once; a pump moves the FIFO into the sink in order, with the
 * sink's own nonblocking writes. Without the FIFO, AudioTrack's buffer of a
 * few hundred milliseconds made a caller handing over a 7 s piece wait about
 * 7 s, so generation and playback alternated. A full FIFO accepts what fits
 * (possibly nothing), which is the backpressure. `submitted` counts accepted
 * frames, so a drain waits for the FIFO too; the head never passes the frames
 * actually written to the sink. Pause holds the FIFO; stop discards it.
 *
 * [pumpThread] false leaves pumping to [pump] and to each write, for host tests.
 */
internal class ControlledPcmSession(
    private val factory: (Int) -> ControlledPcmSink,
    private val pumpThread: Boolean = true,
    private val pumpIntervalMs: Long = 4,
) {
    internal data class Snapshot(val submitted: Long, val head: Long, val paused: Boolean)
    private var next = 1L
    private var id = 0L
    private var sink: ControlledPcmSink? = null
    private var submitted = 0L
    private var written = 0L
    private var head = 0L
    /** Frames a flush dropped from the sink's own count: the session's position is [headBase] + the sink's head. */
    private var headBase = 0L
    private var diagnosticHead = 0L
    private var diagnosticHeadReset = false
    private var paused = false
    private var capacity = 0
    private val pending = ArrayDeque<FloatArray>()
    private var pendingOffset = 0
    private var queued = 0

    @Synchronized fun open(rate: Int): Long {
        check(id == 0L && next > 0 && rate in 1..192000)
        val created = factory(rate)
        try {
            check(created.head() == 0L)
            created.play()
        } catch (e: Throwable) {
            runCatching { created.release() }
            throw e
        }
        id = next
        next = if (next == Long.MAX_VALUE) 0 else next + 1
        sink = created
        submitted = 0
        written = 0
        head = 0
        headBase = 0
        diagnosticHead = 0
        diagnosticHeadReset = false
        paused = false
        capacity = pcmQueueCapacity(rate)
        clearPending()
        if (pumpThread) startPump(id)
        return id
    }

    /** Accepts up to [samples] frames into the FIFO, in order, and returns how many; 0 while paused or full. */
    @Synchronized fun write(session: Long, samples: FloatArray): Int {
        requireSession(session)
        check(samples.size <= 2048)
        if (paused) return 0
        val count = minOf(samples.size, capacity - queued)
        if (count <= 0) return 0
        check(submitted + count <= 0xffffffffL)
        pending.addLast(samples.copyOf(count))
        queued += count
        submitted += count
        pumpLocked()
        // A sink that failed while taking these frames has closed the session.
        check(session == id) { "audio output failed" }
        return count
    }

    /** Moves queued frames into the sink until it takes no more; false once [session] is closed. */
    @Synchronized fun pump(session: Long): Boolean {
        if (session == 0L || session != id || sink == null) return false
        pumpLocked()
        return session == id
    }

    /** Frames accepted and not yet written to the sink. */
    @Synchronized fun queuedFrames(session: Long): Int {
        requireSession(session)
        return queued
    }

    private fun pumpLocked() {
        val target = sink ?: return
        if (paused) return
        try {
            while (pending.isNotEmpty()) {
                val chunk = pending.first()
                val left = chunk.size - pendingOffset
                val count = target.write(chunk, pendingOffset, left)
                check(count in 0..left)
                if (count == 0) return
                written += count
                queued -= count
                pendingOffset += count
                if (pendingOffset == chunk.size) {
                    pending.removeFirst()
                    pendingOffset = 0
                }
            }
        } catch (e: Throwable) { invalidate() }
    }

    private fun startPump(session: Long) {
        val thread = Thread({
            try {
                while (pump(session)) Thread.sleep(pumpIntervalMs)
            } catch (_: InterruptedException) {
                // The session is closed or the process is ending; nothing is left to write.
            }
        }, "ggtts-pcm-pump")
        thread.isDaemon = true
        thread.start()
    }

    private fun clearPending() {
        pending.clear()
        pendingOffset = 0
        queued = 0
    }

    /** Passive accounting. A bad diagnostic cursor never pauses, flushes or invalidates output. */
    @Synchronized fun outputTiming(session: Long): LongArray {
        val target = requireSession(session)
        // The adaptive callback fence and the route epoch are separate counters.
        // Initial route discovery advances only the adaptive fence.
        val epochBefore = target.routeRevision()
        val before = target.adaptiveObservation()
        var cursor = -1L
        if (!diagnosticHeadReset && target.presentationValid() &&
            before.size == 3 && before[1] == 1L && before[2] == 1L) {
            val candidate = runCatching { target.diagnosticHead() }.getOrNull()?.let { it + headBase }
            val after = target.adaptiveObservation()
            if (candidate != null && before.contentEquals(after)) {
                if (candidate in maxOf(head, diagnosticHead)..written) {
                    diagnosticHead = candidate
                    cursor = candidate
                } else {
                    diagnosticHeadReset = true
                }
            }
        }
        val epoch = target.routeRevision()
        if (epochBefore != epoch || !target.presentationValid()) cursor = -1L
        return longArrayOf(epoch, submitted, written, queued.toLong(), cursor, if (paused) 1L else 0L)
    }

    @Synchronized fun snapshot(session: Long): Snapshot {
        val target = requireSession(session)
        return try {
            val now = headBase + target.head()
            check(now in head..written)
            head = now
            Snapshot(submitted, head, paused)
        } catch (e: Throwable) { invalidate(); throw e }
    }

    @Synchronized fun adaptiveSnapshot(session: Long): Snapshot {
        val target = requireSession(session)
        return try {
            val now = headBase + target.adaptiveHead()
            check(now in head..written)
            head = now
            Snapshot(submitted, head, paused)
        } catch (e: Throwable) { invalidate(); throw e }
    }

    @Synchronized fun adaptiveObservation(session: Long): LongArray = requireSession(session).adaptiveObservation()

    /** The track's timestamp frame is rebased like its head, on AudioTrack's word that a flush resets both. */
    @Synchronized fun recoveryProbe(session: Long): RecoveryProbe? =
        requireSession(session).recoveryProbe()?.let { it.copy(frame = it.frame + headBase) }
    @Synchronized fun recoveryRoute(session: Long): Int? = requireSession(session).recoveryRoute()
    @Synchronized fun presentationValid(session: Long): Boolean = requireSession(session).presentationValid()
    @Synchronized fun routeRevision(session: Long): Long = requireSession(session).routeRevision()
    @Synchronized fun routeReady(session: Long): Boolean = requireSession(session).routeReady()

    @Synchronized fun pause(session: Long) {
        val target = requireSession(session)
        try { if (!paused) { target.pause(); paused = true } }
        catch (e: Throwable) { invalidate(); throw e }
    }

    @Synchronized fun resume(session: Long) {
        val target = requireSession(session)
        try { if (paused) { target.play(); paused = false } }
        catch (e: Throwable) { invalidate(); throw e }
        pumpLocked()
    }

    /**
     * Drops every frame not yet presented, queued here or written to the sink, and keeps the session open, paused
     * or playing as it was. Returns the frames presented so far; the next accepted frame plays next.
     *
     * The dropped frames will never play, so they leave the count: head, written and submitted all become that
     * position, and a caller waiting for the head to reach `submitted` waits only for what it writes next. AudioTrack
     * flushes only a paused track and resets its own head when it does, so a playing sink is paused around the flush
     * and the session keeps the frames presented before it in [headBase].
     */
    @Synchronized fun flush(session: Long): Long {
        val target = requireSession(session)
        return try {
            if (!paused) target.pause()
            val played = headBase + target.head()
            check(played in head..written)
            target.flush()
            clearPending()
            headBase = played - target.head()
            head = played
            written = played
            submitted = played
            diagnosticHead = played
            if (!paused) target.play()
            played
        } catch (e: Throwable) { invalidate(); throw e }
    }

    /** Frames the sink must hold after a flush before it starts (#1397). */
    @Synchronized fun startFrames(session: Long): Long = requireSession(session).startFrames().toLong()

    /** The head the last [snapshot] read, without asking the track: a read that cannot fail (#1397). */
    @Synchronized fun lastHead(session: Long): Long {
        requireSession(session)
        return head
    }

    /** A stop discards remaining audio, queued or written; it never confirms presentation. */
    @Synchronized fun stop(session: Long) {
        requireSession(session)
        val old = sink!!
        sink = null
        id = 0
        clearPending()
        try { old.pause(); old.flush() } finally { old.release() }
    }

    private fun requireSession(session: Long): ControlledPcmSink {
        check(session != 0L && session == id)
        return checkNotNull(sink)
    }

    private fun invalidate() {
        val old = sink
        sink = null
        id = 0
        clearPending()
        runCatching { old?.pause() }
        runCatching { old?.flush() }
        runCatching { old?.release() }
    }
}
