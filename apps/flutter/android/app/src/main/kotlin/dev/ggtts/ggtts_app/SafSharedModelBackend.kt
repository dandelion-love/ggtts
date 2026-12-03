package dev.ggtts.ggtts_app

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.system.Os
import android.system.OsConstants
import java.io.OutputStream
import java.security.MessageDigest

/** Uses a user-granted tree; never resolves a content URI to a filesystem path. */
internal class SafSharedModelBackend(private val resolver: ContentResolver) : SharedModelBackend {
    override fun create(tree: String, temporaryName: String): PendingSharedModel {
        val treeUri = Uri.parse(tree)
        require(treeUri.scheme == ContentResolver.SCHEME_CONTENT && DocumentsContract.isTreeUri(treeUri))
        check(resolver.persistedUriPermissions.any {
            it.uri == treeUri && it.isReadPermission && it.isWritePermission
        }) { "A persistent read/write folder grant is required" }
        val parent = DocumentsContract.buildDocumentUriUsingTree(treeUri, DocumentsContract.getTreeDocumentId(treeUri))
        val created = DocumentsContract.createDocument(resolver, parent, "application/octet-stream", temporaryName)
            ?: error("The provider did not create a temporary document")
        check(created.scheme == ContentResolver.SCHEME_CONTENT && created.authority == treeUri.authority)
        val stream = try {
            resolver.openOutputStream(created, "w") ?: error("The provider did not open the temporary document")
        } catch (error: Exception) {
            try {
                check(DocumentsContract.deleteDocument(resolver, created)) { "Temporary document cleanup failed" }
            } catch (cleanup: Exception) {
                error.addSuppressed(cleanup)
            }
            throw error
        }
        return SafPendingModel(resolver, created, stream)
    }
}

private class SafPendingModel(
    private val resolver: ContentResolver,
    private val uri: Uri,
    private var stream: OutputStream?,
) : PendingSharedModel {
    override fun write(bytes: ByteArray) { checkNotNull(stream).write(bytes) }

    override fun verify(size: Long, sha256: String): Boolean {
        val output = checkNotNull(stream)
        output.flush()
        output.close()
        stream = null
        // The engine reads GGUF tensors at offsets. Providers that supply a
        // non-seekable pipe cannot be used directly, even if streaming works.
        val descriptor = resolver.openFileDescriptor(uri, "r")
            ?: error("The provider could not open the temporary document")
        descriptor.use { Os.lseek(it.fileDescriptor, 0, OsConstants.SEEK_CUR) }
        val input = resolver.openInputStream(uri) ?: error("The provider could not read the temporary document")
        val digest = MessageDigest.getInstance("SHA-256")
        var count = 0L
        input.use {
            val buffer = ByteArray(1024 * 1024)
            while (true) {
                val read = it.read(buffer)
                if (read < 0) break
                check(read != 0) { "The provider returned an empty read" }
                if (read.toLong() > size - count) return false
                count += read
                digest.update(buffer, 0, read)
            }
        }
        val actual = digest.digest().joinToString("") { "%02x".format(it.toInt() and 0xff) }
        return count == size && actual == sha256
    }

    override fun publish(name: String): String {
        check(stream == null) { "The document must be verified before publication" }
        val published = DocumentsContract.renameDocument(resolver, uri, name)
            ?: error("The provider could not publish the verified document")
        check(published.scheme == ContentResolver.SCHEME_CONTENT && published.authority == uri.authority)
        return published.toString()
    }

    override fun discard() {
        val old = stream
        stream = null
        closeAndDiscard(
            close = { old?.close() },
            discard = { check(DocumentsContract.deleteDocument(resolver, uri)) { "Temporary document cleanup failed" } },
        )
    }
}

/** Attempt both operations and retain both failures if either one fails. */
internal fun closeAndDiscard(close: () -> Unit, discard: () -> Unit) {
    var closeError: Exception? = null
    try { close() } catch (error: Exception) { closeError = error }
    try { discard() } catch (cleanup: Exception) {
        closeError?.addSuppressed(cleanup)
        throw closeError ?: cleanup
    }
    if (closeError != null) throw closeError
}
