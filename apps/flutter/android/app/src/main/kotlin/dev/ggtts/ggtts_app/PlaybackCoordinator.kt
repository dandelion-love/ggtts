package dev.ggtts.ggtts_app

/** Focus callbacks and route callbacks must report every loss for this session. */
internal interface PlaybackFocus {
    fun acquire(onLoss: () -> Unit): Boolean
    fun release()
}

/** Serialized lifecycle shared by synchronous JNI entry points and interrupt callbacks. */
internal class PlaybackCoordinator(
    private val focus: PlaybackFocus,
    private val trace: (String) -> Unit = {},
    private val enableRecovery: Boolean = false,
    private val factory: (Int, () -> Unit) -> ControlledPcmSink,
) {
    private var bridge: ControlledPcmSession? = null
    private var next = 1L
    private var id = 0L
    private var inner = 0L
    private var state = 0
    private var failed = false
    private var trackingValid = false
    private var recovery: PresentationRecovery? = null
    private var recoveryReported = false
    private var recoveryGeneration = 0L
    private var recoveryRevision = 0L
    private var recoveryFence = -1L
    private var recoveryFrame = -1L
    private var recoverySubmitted = -1L

    @Synchronized fun reserve(): Long {
        if (id != 0L || next == 0L) return 0
        id = next
        next = if (next == Long.MAX_VALUE) 0 else next + 1
        state = 0
        failed = false
        trackingValid = true
        recovery = null
        recoveryReported = false
        recoveryGeneration = 0L
        recoveryFence = -1L
        recoveryFrame = -1L
        recoverySubmitted = -1L
        return id
    }

    @Synchronized fun init(session: Long, rate: Int): Int {
        if (session != id || id == 0L || state != 0) return -1
        if (!focus.acquire { invalidate(session, "focus lost") }) return -1
        return try {
            val created = ControlledPcmSession({ r -> factory(r) { invalidateTracking(session) } })
            inner = created.open(rate)
            bridge = created
            state = 1
            if (failed) { invalidate(session, "interrupted during initialization"); -1 } else 0
        } catch (error: Throwable) {
            trace("initialization failed: ${error.javaClass.simpleName}")
            failed = true
            focus.release()
            -1
        }
    }

    @Synchronized fun push(session: Long, samples: FloatArray): Int {
        // A successful stop of this exact session is distinct from failure.
        if (session != 0L && session == id && state == 3 && !failed) return -5
        if (!valid(session)) return -3
        if (state == 2) return -2
        return try { bridge!!.write(inner, samples) } catch (error: Throwable) { trace("write failed: ${error.javaClass.simpleName}"); failed = true; -3 }
    }

    /** Coherent, bounded AudioTrack observation, not audible presentation.
     *  [0,0,0,0,0] means initialization/baseline pending; a negative status
     *  means invalid/closed. A valid observation is linearized between the
     *  matching route-revision checks, before any later invalidation callback.
     */
    @Synchronized fun adaptiveProgress(session: Long): LongArray {
        if (session == 0L || session != id || failed) return longArrayOf(-1, 0, 0, 0, 0)
        if (state == 3) return longArrayOf(-2, 0, 0, 0, 0)
        if (state == 0) return longArrayOf(0, 0, 0, 0, 0)
        if (!valid(session)) return longArrayOf(-1, 0, 0, 0, 0)
        return try {
            val output = checkNotNull(bridge)
            val before = output.adaptiveObservation(inner)
            if (before.size != 3 || before[0] < 0 || before[0] == Long.MAX_VALUE || before[1] != 1L) return longArrayOf(-1, 0, 0, 0, 0)
            if (before[2] == 0L) return longArrayOf(0, 0, 0, 0, 0)
            if (before[2] != 1L) return longArrayOf(-1, 0, 0, 0, 0)
            val observed = output.adaptiveSnapshot(inner)
            val after = output.adaptiveObservation(inner)
            if (after.size != 3 || before[0] != after[0] || after[1] != 1L || after[2] != 1L) return longArrayOf(-1, 0, 0, 0, 0)
            // A session uses a single stable accounting epoch; any observed
            // null/different route invalidates it permanently. Same-ID callbacks
            // fence concurrent reads but do not assert physical route history.
            longArrayOf(1, observed.head, observed.submitted, 0, state.toLong())
        } catch (_: Throwable) { longArrayOf(-1, 0, 0, 0, 0) }
    }

    /** Separate from the playback and following cursor, whose reads can change session state. */
    @Synchronized fun outputTiming(session: Long): LongArray? {
        if (!valid(session)) return null
        return runCatching { bridge!!.outputTiming(inner) }.getOrNull()
    }

    @Synchronized fun submitted(session: Long): Long = snapshot(session)?.submitted ?: -1
    @Synchronized fun head(session: Long): Long = snapshot(session)?.head ?: -1
    private fun snapshot(session: Long): ControlledPcmSession.Snapshot? {
        if (!valid(session)) return null
        return try {
            val snapshot = bridge!!.snapshot(inner)
            if (enableRecovery && recovery != null) {
                recoveryFrame = -1
                recoverySubmitted = -1
                runCatching {
                    if (bridge!!.routeRevision(inner) != recoveryRevision) return@runCatching
                    val probe = bridge!!.recoveryProbe(inner) ?: return@runCatching
                    val frame = recovery!!.observe(probe.routeId, snapshot.head, snapshot.submitted,
                        probe.frame, probe.timestampNanos, probe.nowNanos)
                    if (frame != null && bridge!!.routeRevision(inner) == recoveryRevision) {
                        recoveryFrame = frame
                        recoverySubmitted = snapshot.submitted
                    }
                    if (recoveryFrame >= 0 && !recoveryReported) {
                        recoveryReported = true
                        trace("post-route timestamp candidate verified")
                    }
                }
            }
            snapshot
        } catch (error: Throwable) { trace("snapshot failed: ${error.javaClass.simpleName}"); failed = true; null }
    }

    @Synchronized fun status(session: Long): Int =
        if (session != id || id == 0L) -1 else if (failed) -2 else state

    @Synchronized fun trackingValid(session: Long): Int {
        if (!valid(session)) return -1
        return if (trackingValid && runCatching { bridge!!.presentationValid(inner) }.getOrDefault(false)) 1 else 0
    }

    /** Callers must read the generation before and after candidate fields. */
    @Synchronized fun recoveryGeneration(session: Long): Long {
        if (!enableRecovery || !valid(session) || recoveryFence < 0 || recoveryGeneration <= 0 ||
            recoveryGeneration == Long.MAX_VALUE || recoveryRevision == Long.MAX_VALUE) return -1
        return if (runCatching { bridge!!.routeRevision(inner) == recoveryRevision }.getOrDefault(false)) recoveryGeneration else -1
    }
    @Synchronized fun recoveryFence(session: Long): Long = if (recoveryGeneration(session) < 0) -1 else recoveryFence
    @Synchronized fun recoveryFrame(session: Long): Long = if (recoveryGeneration(session) < 0) -1 else recoveryFrame
    @Synchronized fun recoverySubmitted(session: Long): Long = if (recoveryGeneration(session) < 0) -1 else recoverySubmitted

    @Synchronized fun pause(session: Long): Int {
        if (!valid(session)) return -1
        return try { bridge!!.pause(inner); state = 2; 0 } catch (_: Throwable) { failed = true; -1 }
    }

    @Synchronized fun resume(session: Long): Int {
        if (!valid(session)) return -1
        return try { bridge!!.resume(inner); state = 1; 0 } catch (_: Throwable) { failed = true; -1 }
    }

    @Synchronized fun stop(session: Long): Int {
        if (session != id || id == 0L) return -1
        if (state == 3) return if (failed) -1 else 0
        val result = try { if (bridge != null) bridge!!.stop(inner); 0 } catch (_: Throwable) { -1 }
        bridge = null
        state = 3
        if (result != 0) failed = true
        focus.release()
        return if (failed) -1 else result
    }

    @Synchronized fun release(session: Long): Int {
        if (session != id || id == 0L) return -1
        val wasFailed = failed
        val result = if (state != 3) stop(session) else 0
        id = 0
        return if (wasFailed) -1 else result
    }

    @Synchronized fun interruptActive() { if (id != 0L) invalidate(id, "activity stopped") }

    private fun valid(session: Long) = session != 0L && session == id && !failed && (state == 1 || state == 2)

    @Synchronized private fun invalidateTracking(session: Long) {
        if (session != id || id == 0L) return
        if (trackingValid) trace("route changed; following unavailable")
        trackingValid = false
        recovery = null
        recoveryReported = false
        recoveryFrame = -1
        recoverySubmitted = -1
        recoveryFence = -1
        if (recoveryGeneration < Long.MAX_VALUE) recoveryGeneration++
        if (enableRecovery && valid(session)) {
            runCatching {
                val current = bridge!!.snapshot(inner)
                val route = bridge!!.recoveryRoute(inner) ?: return@runCatching
                val revision = bridge!!.routeRevision(inner)
                if (revision == Long.MAX_VALUE || recoveryGeneration == Long.MAX_VALUE) return@runCatching
                recoveryRevision = revision
                recoveryFence = current.submitted
                recovery = PresentationRecovery(route, current.submitted)
                trace("post-route recovery fence established")
            }
        }
    }

    @Synchronized private fun invalidate(session: Long, reason: String) {
        if (session != id || id == 0L) return
        trace(reason)
        failed = true
        try { if (bridge != null) bridge!!.stop(inner) } catch (_: Throwable) {}
        bridge = null
        focus.release()
    }
}
