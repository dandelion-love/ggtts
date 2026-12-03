package dev.ggtts.ggtts_app

import android.content.ContentResolver
import android.net.Uri
import android.system.Os
import android.system.OsConstants

/** Opens the exact user-selected document, without copying it into the app. */
internal class SafManualModelReader(private val resolver: ContentResolver) : SharedModelReadBackend {
    override fun open(tree: String, file: SharedModelReadSpec): SharedModelDescriptor {
        require(tree.isEmpty())
        val uri = Uri.parse(file.uri)
        require(uri.scheme == ContentResolver.SCHEME_CONTENT && uri.authority != null)
        require(uri.fragment == null && uri.userInfo == null)
        // The grant is for this exact document, not another document from the
        // same provider. A revoked grant must never silently use a stale path.
        check(resolver.persistedUriPermissions.any { it.uri == uri && it.isReadPermission }) {
            "Persistent document access is unavailable"
        }
        val held = resolver.openFileDescriptor(uri, "r") ?: error("The provider could not open the file")
        try {
            // GGUF and prepared voice readers require a seekable descriptor.
            Os.lseek(held.fileDescriptor, 0, OsConstants.SEEK_SET)
            return object : SharedModelDescriptor {
                override val fd: Int = held.fd
                override fun close() { held.close() }
            }
        } catch (error: Exception) {
            try { held.close() } catch (cleanup: Exception) { error.addSuppressed(cleanup) }
            throw error
        }
    }
}

/** Claiming a lease transfers descriptor ownership to the resident worker. */
internal object ProcessManualModelLeases : SharedModelLeaseRegistry {
    private var leases: SharedModelLeases? = null
    @Synchronized fun configure(resolver: ContentResolver) {
        if (leases == null) leases = SharedModelLeases(SafManualModelReader(resolver))
    }
    @Synchronized override fun open(tree: String, files: List<SharedModelReadSpec>): SharedModelLease =
        checkNotNull(leases).open(tree, files)
    @Synchronized override fun release(handle: String) = checkNotNull(leases).release(handle)
}
