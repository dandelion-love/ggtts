package dev.ggtts.ggtts_app

/** Keep a cancelled picker or copy reserved until its real callback arrives. */
internal class EpubRequestGate {
    var inFlight = false
        private set
    fun begin(): Boolean {
        if (inFlight) return false
        inFlight = true
        return true
    }
    fun finish() { inFlight = false }
}
