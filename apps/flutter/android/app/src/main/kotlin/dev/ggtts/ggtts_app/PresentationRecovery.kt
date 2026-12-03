package dev.ggtts.ggtts_app

/**
 * Conservative timestamp warm-up after a separately fenced routing event.
 * This does not observe a route or fence writes itself: the caller must create
 * a new instance under the same lock that serializes route changes and writes,
 * and must discard it on every later route, focus or session change.
 *
 * A returned frame is no newer than the output head, was timestamped in the
 * past, and lies after the fence. Two advancing timestamps are required. It
 * is not a claim that a listener heard the sound.
 */
internal class PresentationRecovery(
    private val routeId: Int,
    private val fence: Long,
    private val maxAgeNanos: Long = 1_000_000_000L,
) {
    init { require(routeId >= 0 && fence >= 0 && maxAgeNanos > 0) }
    private var failed = false
    private var lastHead = 0L
    private var lastSubmitted = fence
    private var lastFrame: Long? = null
    private var lastTime: Long? = null
    private var advanced = false

    /** Null withholds following. Invalid frame ordering permanently fails this epoch. */
    fun observe(
        currentRoute: Int?,
        head: Long,
        submitted: Long,
        frame: Long,
        timestampNanos: Long,
        nowNanos: Long,
    ): Long? {
        if (failed) return null
        if (currentRoute != routeId || head < 0 || head < lastHead || submitted < lastSubmitted ||
            head > submitted || frame < 0 || timestampNanos < 0 || nowNanos < 0 ||
            frame > submitted || (lastFrame != null && frame < lastFrame!!) ||
            (lastTime != null && timestampNanos < lastTime!!)) {
            failed = true
            return null
        }
        lastHead = head
        lastSubmitted = submitted
        // A future timestamp may describe committed but unpresented frames.
        // Stale or pre-fence timestamps do not establish a new baseline.
        if (frame > head || timestampNanos > nowNanos ||
            nowNanos - timestampNanos > maxAgeNanos || frame <= fence) {
            lastFrame = null
            lastTime = null
            advanced = false
            return null
        }
        val previousFrame = lastFrame
        val previousTime = lastTime
        if (previousFrame != null && previousTime != null &&
            frame > previousFrame && timestampNanos > previousTime) advanced = true
        lastFrame = frame
        lastTime = timestampNanos
        return if (advanced) frame else null
    }
}
