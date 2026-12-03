package dev.ggtts.ggtts_app

import java.security.MessageDigest
import java.util.UUID

/** Provider implementations own only documents created by this transaction. */
internal interface PendingSharedModel {
    fun write(bytes: ByteArray)
    /** Verify the provider's stored bytes, not merely the bytes handed to write. */
    fun verify(size: Long, sha256: String): Boolean
    fun publish(name: String): String
    fun discard()
}

internal fun interface SharedModelBackend {
    fun create(tree: String, temporaryName: String): PendingSharedModel
}

/** Serial use: the caller must serialize every operation and lifecycle close. */
internal class SharedModelTransactions(private val backend: SharedModelBackend) {
    private data class Pending(
        val document: PendingSharedModel,
        val finalName: String,
        val size: Long,
        val sha256: String,
        val hash: MessageDigest = MessageDigest.getInstance("SHA-256"),
        var written: Long = 0,
        var failed: Boolean = false,
    )
    private val pending = mutableMapOf<String, Pending>()
    private var closed = false

    fun begin(tree: String, filename: String, size: Long, sha256: String): String {
        check(!closed && pending.size < 4)
        require(filename.matches(Regex("[A-Za-z0-9][A-Za-z0-9._-]{0,180}")))
        require(size > 0 && sha256.matches(Regex("[0-9a-f]{64}")))
        val token = UUID.randomUUID().toString()
        val temporaryName = ".ggtts-$token.part"
        val finalName = "ggtts-${sha256.take(12)}-$token-$filename"
        val document = backend.create(tree, temporaryName)
        pending[token] = Pending(document, finalName, size, sha256)
        return token
    }

    fun write(token: String, bytes: ByteArray) {
        val item = checkNotNull(pending[token])
        check(!closed && !item.failed)
        require(bytes.isNotEmpty() && bytes.size <= 1024 * 1024)
        if (bytes.size.toLong() > item.size - item.written) {
            item.failed = true
            error("Model exceeds its pinned size")
        }
        try {
            item.document.write(bytes)
            item.hash.update(bytes)
            item.written += bytes.size
        } catch (error: Exception) {
            item.failed = true
            throw error
        }
    }

    fun commit(token: String): String {
        val item = checkNotNull(pending[token])
        check(!closed && !item.failed)
        val digest = item.hash.digest().joinToString("") { "%02x".format(it.toInt() and 0xff) }
        if (item.written != item.size || digest != item.sha256) {
            item.failed = true
            error("Model does not match its pinned size and SHA-256")
        }
        return try {
            check(item.document.verify(item.size, item.sha256)) { "Stored model failed verification" }
            item.document.publish(item.finalName).also { pending.remove(token) }
        } catch (error: Exception) {
            item.failed = true
            throw error
        }
    }

    fun abort(token: String) {
        val item = checkNotNull(pending[token])
        item.document.discard()
        pending.remove(token)
    }

    fun close() {
        closed = true
        for (item in pending.values) runCatching { item.document.discard() }
        pending.clear()
    }
}
