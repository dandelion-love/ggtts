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
    fun adaptiveObservation(): LongArray = longArrayOf(routeRevision(), if (presentationValid()) 1 else 0, if (routeReady()) 1 else 0)
    fun recoveryRoute(): Int? = null
    /** Optional timestamp sample; it never changes output state. */
    fun recoveryProbe(): RecoveryProbe? = null
    fun flush()
    fun release()
}

/**
 * A single-owner output primitive for the Flutter transport.
 *
 * This class never claims playback completion.
 * IDs are not reused, writes are nonblocking and return accepted mono frames,
 * and a snapshot refers only to this exact sink. Callers must serialize
 * snapshot accounting with writes, track route validity separately, and apply
 * their own deadline.
 */
internal class ControlledPcmSession(private val factory: (Int) -> ControlledPcmSink) {
    internal data class Snapshot(val submitted: Long, val head: Long, val paused: Boolean)
    private var next = 1L
    private var id = 0L
    private var sink: ControlledPcmSink? = null
    private var submitted = 0L
    private var head = 0L
    private var paused = false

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
        head = 0
        paused = false
        return id
    }

    @Synchronized fun write(session: Long, samples: FloatArray): Int {
        val target = requireSession(session)
        check(samples.size <= 2048)
        if (paused) return 0
        return try {
            val count = target.write(samples, 0, samples.size)
            check(count in 0..samples.size && submitted + count <= 0xffffffffL)
            submitted += count
            count
        } catch (e: Throwable) { invalidate(); throw e }
    }

    @Synchronized fun snapshot(session: Long): Snapshot {
        val target = requireSession(session)
        return try {
            val now = target.head()
            check(now in head..submitted)
            head = now
            Snapshot(submitted, head, paused)
        } catch (e: Throwable) { invalidate(); throw e }
    }

    @Synchronized fun adaptiveSnapshot(session: Long): Snapshot {
        val target = requireSession(session)
        return try {
            val now = target.adaptiveHead()
            check(now in head..submitted)
            head = now
            Snapshot(submitted, head, paused)
        } catch (e: Throwable) { invalidate(); throw e }
    }

    @Synchronized fun adaptiveObservation(session: Long): LongArray = requireSession(session).adaptiveObservation()

    @Synchronized fun recoveryProbe(session: Long): RecoveryProbe? = requireSession(session).recoveryProbe()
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
    }

    /** A stop discards remaining audio; it never confirms presentation. */
    @Synchronized fun stop(session: Long) {
        requireSession(session)
        val old = sink!!
        sink = null
        id = 0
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
        runCatching { old?.pause() }
        runCatching { old?.flush() }
        runCatching { old?.release() }
    }
}
