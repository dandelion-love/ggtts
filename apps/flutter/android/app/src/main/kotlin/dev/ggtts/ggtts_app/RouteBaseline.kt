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
    private var diagnosticCategory = 0L
    private var diagnosticCount = 0L

    @Synchronized fun beginWrite(): Boolean = route != null
    @Synchronized fun routeId(): Int? = route
    @Synchronized fun trackingValid(): Boolean = trackingValid
    @Synchronized fun revision(): Long = revision
    @Synchronized fun diagnostic(): LongArray = longArrayOf(diagnosticCategory, diagnosticCount)

    /** True only for the first non-null route event. */
    @Synchronized fun initialEvent(routeId: Int?): Boolean {
        // Diagnostic only: 1 first-null, 2 baseline, 3 same, 4 different, 5 later-null.
        diagnosticCategory = when {
            route == null && routeId == null -> 1
            route == null -> 2
            routeId == null -> 5
            route == routeId -> 3
            else -> 4
        }
        if (diagnosticCount < Long.MAX_VALUE) diagnosticCount++
        if (routeId == null || route != null) {
            trackingValid = false
            if (revision < Long.MAX_VALUE) revision++
            return false
        }
        route = routeId
        return true
    }
}
