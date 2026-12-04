package dev.ggtts.ggtts_app

import java.util.UUID

internal data class SharedModelReadSpec(val role: String, val uri: String, val size: Long, val sha256: String)
internal interface SharedModelDescriptor {
    val fd: Int
    fun close()
}
internal fun interface SharedModelReadBackend {
    /** Open, verify, and rewind one seekable document or throw without leaking it. */
    fun open(tree: String, file: SharedModelReadSpec): SharedModelDescriptor
}
internal data class SharedModelLease(val token: String, val paths: Map<String, String>)
internal interface SharedModelLeaseRegistry {
    fun open(tree: String, files: List<SharedModelReadSpec>): SharedModelLease
    fun release(handle: String)
}

/** Serial use only; a lease must outlive every native read using its descriptors. */
internal class SharedModelLeases(private val backend: SharedModelReadBackend) : SharedModelLeaseRegistry {
    private var token: String? = null
    private var descriptors = emptyList<SharedModelDescriptor>()
    private var closed = false
    private var poisoned = false

    override fun open(tree: String, files: List<SharedModelReadSpec>): SharedModelLease {
        check(!closed && !poisoned && token == null) { "A shared model lease is unavailable" }
        require(files.isNotEmpty() && files.size <= 4)
        require(files.map { it.role }.toSet().size == files.size)
        for (file in files) {
            require(file.role in setOf("model", "codec", "codec_litert", "voice"))
            require(file.size > 0 && file.sha256.matches(Regex("[0-9a-f]{64}")))
        }
        val opened = mutableListOf<SharedModelDescriptor>()
        try {
            for (file in files) {
                val descriptor = backend.open(tree, file)
                opened.add(descriptor)
                check(descriptor.fd >= 0 && opened.count { it.fd == descriptor.fd } == 1)
            }
            val next = UUID.randomUUID().toString()
            token = next
            descriptors = opened.toList()
            return SharedModelLease(next, files.zip(opened).associate { (file, descriptor) ->
                file.role to "/proc/self/fd/${descriptor.fd}"
            })
        } catch (error: Exception) {
            if (error.suppressed.isNotEmpty()) poisoned = true
            for (descriptor in opened.asReversed()) {
                try { descriptor.close() } catch (cleanup: Exception) {
                    poisoned = true
                    error.addSuppressed(cleanup)
                }
            }
            throw error
        }
    }

    override fun release(handle: String) {
        check(handle == token && token != null) { "Unknown shared model lease" }
        val old = descriptors
        descriptors = emptyList()
        token = null
        var failure: Exception? = null
        for (descriptor in old.asReversed()) {
            try { descriptor.close() } catch (error: Exception) {
                if (failure == null) failure = error else failure.addSuppressed(error)
            }
        }
        if (failure != null) {
            poisoned = true
            throw failure
        }
    }

    fun close() {
        closed = true
        token?.let { release(it) }
    }
}

/** A channel owns new leases until Dart explicitly claims them. Claimed leases
 * survive Activity recreation and must be released after the native worker. */
internal class SharedModelLeaseHandoff(private val registry: SharedModelLeaseRegistry) {
    private val unclaimed = mutableSetOf<String>()
    fun open(tree: String, files: List<SharedModelReadSpec>): SharedModelLease =
        registry.open(tree, files).also { unclaimed.add(it.token) }
    fun claim(token: String) { check(unclaimed.remove(token)) { "Unknown unclaimed model lease" } }
    fun release(token: String) { registry.release(token); unclaimed.remove(token) }
    fun close() {
        for (token in unclaimed.toList()) {
            registry.release(token)
            unclaimed.remove(token)
        }
    }
}
