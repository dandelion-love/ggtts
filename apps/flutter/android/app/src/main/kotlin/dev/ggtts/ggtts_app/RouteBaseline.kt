package dev.ggtts.ggtts_app

/**
 * No frames are written until a non-null initial route callback establishes a
 * baseline. Every later callback invalidates the session. Event delivery may
 * itself be delayed; this cannot prove no interruption is pending at completion.
 */
internal class RouteBaseline {
    private var route: Int? = null
    private var trackingValid = true
    private var revision = 0L
    private var adaptiveValid = true
    private var adaptiveEventRevision = 0L

    @Synchronized fun beginWrite(): Boolean = route != null
    @Synchronized fun routeId(): Int? = route
    @Synchronized fun trackingValid(): Boolean = trackingValid
    @Synchronized fun revision(): Long = revision

    /** Track-head accounting observes callbacks, not physical route history. */
    @Synchronized fun adaptiveObservation(): LongArray = longArrayOf(
        adaptiveEventRevision, if (adaptiveValid) 1 else 0, if (route != null) 1 else 0
    )

    /** True only for the first non-null route event. */
    @Synchronized fun initialEvent(routeId: Int?): Boolean {
        if (adaptiveEventRevision == Long.MAX_VALUE) adaptiveValid = false
        else adaptiveEventRevision++
        if (routeId == null || (route != null && route != routeId)) adaptiveValid = false
        if (routeId == null || route != null) {
            trackingValid = false
            if (revision < Long.MAX_VALUE) revision++
            return false
        }
        route = routeId
        return true
    }
}
