package dev.ggtts.ggtts_app

import android.content.ContentResolver

/** Process ownership keeps claimed descriptors alive through Activity recreation.
 * The operating system closes them on process exit. */
internal object ProcessSharedModelLeases : SharedModelLeaseRegistry {
    private var leases: SharedModelLeases? = null

    @Synchronized fun configure(resolver: ContentResolver) {
        if (leases == null) leases = SharedModelLeases(SafSharedModelReader(resolver))
    }
    @Synchronized override fun open(tree: String, files: List<SharedModelReadSpec>): SharedModelLease =
        checkNotNull(leases).open(tree, files)
    @Synchronized override fun release(handle: String) = checkNotNull(leases).release(handle)
}
