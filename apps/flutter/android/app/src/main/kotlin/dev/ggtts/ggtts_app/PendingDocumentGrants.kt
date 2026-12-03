package dev.ggtts.ggtts_app

/** Tracks only grants newly acquired by this picker, never pre-existing grants. */
internal class PendingDocumentGrants(private val release: (String) -> Unit) {
    private val pending = mutableSetOf<String>()
    fun acquired(uri: String, alreadyGranted: Boolean) {
        if (!alreadyGranted) pending.add(uri)
    }
    fun settle(keep: Set<String>) {
        var failure: Exception? = null
        for (uri in pending.toList()) {
            if (uri in keep) {
                pending.remove(uri)
                continue
            }
            try {
                release(uri)
                pending.remove(uri)
            } catch (error: Exception) {
                if (failure == null) failure = error else failure.addSuppressed(error)
            }
        }
        failure?.let { throw it }
    }
}
