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
    /** Close the document and leave its bytes in place, for a later transfer to continue. */
    fun keep() = discard()
    /** The bytes the document held when it was opened: more than zero only for one reopened to continue. */
    val kept: Long get() = 0
}

internal fun interface SharedModelBackend {
    fun create(tree: String, temporaryName: String): PendingSharedModel
    /** Reopen an existing temporary document to append to it, or null if there is none. */
    fun resume(tree: String, temporaryName: String): PendingSharedModel? = null
    /** The names of the tree's own documents that look like partials this app wrote ([isRetirable]). */
    fun keptPartials(tree: String): List<String> = emptyList()
    /** Delete the tree's document with this exact name. */
    fun deletePartial(tree: String, name: String) {}
}

/**
 * A kept partial's name: [resumableName], or that name with a suffix (a fallback when the name is taken), or the dot
 * name used before #1339. Groups: the pin's first 16 hex digits and its size.
 */
private val keptPartialName = Regex("\\.?ggtts-([0-9a-f]{16})-([0-9]{1,19})(?:-[0-9a-f]{8})?\\.part")

/** Whether [name] is a partial a resumable transfer kept, as opposed to a single-use temporary or a model. */
internal fun isKeptPartial(name: String) = keptPartialName.matches(name)

/**
 * A one-off transfer's temporary: `ggtts-<uuid>.part`, or the dot name used before #1341. Its name is unique per
 * transfer, so a leftover never blocks another one, but nothing else would ever delete it.
 */
private val singleUseTemporaryName =
    Regex("\\.?ggtts-[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\\.part")

/** Whether [name] is a one-off transfer's temporary ([singleUseTemporaryName]). */
internal fun isSingleUseTemporary(name: String) = singleUseTemporaryName.matches(name)

/** Whether [name] is a partial this app wrote and [SharedModelTransactions.retire] may delete. */
internal fun isRetirable(name: String) = isKeptPartial(name) || isSingleUseTemporary(name)

/** Whether the kept partial [name] holds bytes of the model pinned by [size] and [sha256]. */
internal fun isPartialOf(name: String, size: Long, sha256: String): Boolean {
    val match = keptPartialName.matchEntire(name) ?: return false
    return match.groupValues[1] == sha256.take(16) && match.groupValues[2] == size.toString()
}

/** What [SharedModelTransactions.retire] did: the partials it deleted, and those it could not. */
internal data class Retired(val deleted: List<String>, val failed: List<String>)

/**
 * The temporary name a resumable transfer of one pinned file uses, the same in every process, so a retry after a
 * dropped connection or a killed app finds the bytes already kept. It ends `.part`, so the folder's model discovery
 * never takes it for a model.
 *
 * It does not start with a dot (#1339). Android's external storage provider leaves dot-files out of a folder's
 * listing. So a dot-named partial whose delete failed could be neither found to resume nor deleted, and it blocked
 * every later create of the same name. The folder could then never download that model again.
 */
internal fun resumableName(size: Long, sha256: String) = "ggtts-${sha256.take(16)}-$size.part"

/** What `begin` answers: the transfer's token and how many bytes it continues from. */
internal data class Begun(val token: String, val kept: Long)

/** Serial use: the caller must serialize every operation and lifecycle close. */
internal class SharedModelTransactions(private val backend: SharedModelBackend) {
    private data class Pending(
        val document: PendingSharedModel,
        val finalName: String,
        val size: Long,
        val sha256: String,
        val temporaryName: String,
        val hash: MessageDigest = MessageDigest.getInstance("SHA-256"),
        var written: Long = 0,
        var failed: Boolean = false,
        // Continued from bytes an earlier transfer kept: the in-memory hash never saw them, so only the stored
        // document's own verification (which reads every byte) decides.
        val resumed: Boolean = false,
    )
    private val pending = mutableMapOf<String, Pending>()
    /**
     * Ended transfers whose cleanup failed, kept apart from [pending] so a retried abort or [close] can still clean
     * up. They never count as running: a failed Stop must not refuse every later begin of the same model (#1339).
     */
    private val stuck = mutableMapOf<String, Pending>()
    private var closed = false

    fun begin(tree: String, filename: String, size: Long, sha256: String): String =
        begin(tree, filename, size, sha256, resumable = false).token

    /**
     * Start a transfer. A resumable one keeps its bytes under [resumableName] when it is interrupted, and continues
     * from them when begun again. Only one transfer may write a given pin's partial at a time: a second is refused,
     * never interleaved.
     */
    fun begin(tree: String, filename: String, size: Long, sha256: String, resumable: Boolean): Begun {
        check(!closed && pending.size < 4)
        require(filename.matches(Regex("[A-Za-z0-9][A-Za-z0-9._-]{0,180}")))
        require(size > 0 && sha256.matches(Regex("[0-9a-f]{64}")))
        val token = UUID.randomUUID().toString()
        val finalName = "ggtts-${sha256.take(12)}-$token-$filename"
        if (!resumable) {
            // No leading dot (#1341): a provider that hides dot-files would hide a leftover from retire too.
            val temporaryName = "ggtts-$token.part"
            pending[token] = Pending(backend.create(tree, temporaryName), finalName, size, sha256, temporaryName)
            return Begun(token, 0)
        }
        val primary = resumableName(size, sha256)
        check(pending.values.none { isPartialOf(it.temporaryName, size, sha256) }) {
            "Another transfer is already writing this model"
        }
        // The kept partials of this pin: the usual name first, then any other the folder lists (a fallback name, or
        // the dot name used before #1339 where the provider lists it).
        val listed = runCatching { backend.keptPartials(tree) }.getOrDefault(emptyList())
        val candidates = listOf(primary) + listed.filter { it != primary && isPartialOf(it, size, sha256) }
        for (name in candidates) {
            val reopened = runCatching { backend.resume(tree, name) }.getOrNull() ?: continue
            if (reopened.kept in 1 until size) {
                pending[token] = Pending(reopened, finalName, size, sha256, name,
                    written = reopened.kept, resumed = true)
                return Begun(token, reopened.kept)
            }
            // Nothing usable kept: an empty or overlong partial starts again from zero. A failed delete leaves it to
            // retire, and the create below still goes ahead.
            runCatching { reopened.discard() }
        }
        val created = try {
            primary to backend.create(tree, primary)
        } catch (error: Exception) {
            // The name is taken by something the folder does not list or cannot delete (#1339). A fresh name keeps
            // this folder usable; the leftover is retired once the provider lists it.
            val fallback = "ggtts-${sha256.take(16)}-$size-${token.take(8)}.part"
            try {
                fallback to backend.create(tree, fallback)
            } catch (second: Exception) {
                error.addSuppressed(second)
                throw error
            }
        }
        pending[token] = Pending(created.second, finalName, size, sha256, created.first)
        return Begun(token, 0)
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
        if (item.written != item.size || (!item.resumed && digest != item.sha256)) {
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

    /**
     * Delete the kept partials in [tree] whose pin is not one of [wanted] (pairs of size and SHA-256), and leftover
     * one-off temporaries, never one a running transfer is writing. A partial that cannot be deleted is reported, not thrown, so preparation goes on.
     */
    fun retire(tree: String, wanted: Collection<Pair<Long, String>>): Retired {
        check(!closed)
        val writing = pending.values.map { it.temporaryName }.toSet()
        val deleted = mutableListOf<String>()
        val failed = mutableListOf<String>()
        for (name in backend.keptPartials(tree)) {
            if (!isRetirable(name) || name in writing) continue
            if (wanted.any { (size, sha256) -> isPartialOf(name, size, sha256) }) continue
            try {
                backend.deletePartial(tree, name)
                deleted += name
            } catch (error: Exception) {
                failed += name
            }
        }
        return Retired(deleted, failed)
    }

    /** End a transfer: delete its document, or with [keep] leave the bytes for a later transfer to continue. */
    fun abort(token: String, keep: Boolean = false) {
        val item = checkNotNull(pending.remove(token) ?: stuck.remove(token))
        try {
            if (keep && !item.failed) item.document.keep() else item.document.discard()
        } catch (error: Exception) {
            // The transfer has ended either way. Left in [pending], it refused every later begin of this model in
            // this process (#1339), and nothing retries a failed Stop. It waits in [stuck] for a retried abort or
            // close; its leftover document is resumed, named around or retired like any other.
            stuck[token] = item
            throw error
        }
    }

    fun close() {
        closed = true
        // A resumable transfer's bytes outlive the app's storage channel, as they outlive a killed process.
        for (item in pending.values + stuck.values) runCatching {
            if (isPartialOf(item.temporaryName, item.size, item.sha256) && !item.failed) {
                item.document.keep()
            } else {
                item.document.discard()
            }
        }
        pending.clear()
        stuck.clear()
    }
}
