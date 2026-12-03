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

    @Synchronized fun beginWrite(): Boolean = route != null
    @Synchronized fun routeId(): Int? = route
    @Synchronized fun trackingValid(): Boolean = trackingValid
    @Synchronized fun revision(): Long = revision

    /** True only for the first non-null route event. */
    @Synchronized fun initialEvent(routeId: Int?): Boolean {
        if (routeId == null || route != null) {
            trackingValid = false
            if (revision < Long.MAX_VALUE) revision++
            return false
        }
        route = routeId
        return true
    }
}
