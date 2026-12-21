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
                resolver.deleteOrGone(created, "Temporary document cleanup failed")
            } catch (cleanup: Exception) {
                error.addSuppressed(cleanup)
            }
            throw error
        }
        return SafPendingModel(resolver, created, stream)
    }

    override fun keptPartials(tree: String): List<String> = children(tree).map { it.second }.filter(::isRetirable)

    override fun deletePartial(tree: String, name: String) {
        require(isRetirable(name))
        val treeUri = Uri.parse(tree)
        val id = children(tree).firstOrNull { it.second == name }?.first ?: return
        val uri = DocumentsContract.buildDocumentUriUsingTree(treeUri, id)
        check(uri.authority == treeUri.authority)
        resolver.deleteOrGone(uri, "Partial document cleanup failed")
    }

    /** The document id and display name of each child of the tree's root. */
    private fun children(tree: String): List<Pair<String, String>> {
        val treeUri = Uri.parse(tree)
        require(treeUri.scheme == ContentResolver.SCHEME_CONTENT && DocumentsContract.isTreeUri(treeUri))
        val uri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, DocumentsContract.getTreeDocumentId(treeUri))
        val columns = arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID, DocumentsContract.Document.COLUMN_DISPLAY_NAME)
        return resolver.query(uri, columns, null, null, null)?.use { cursor ->
            buildList {
                while (cursor.moveToNext()) {
                    val name = cursor.getString(1) ?: continue
                    add(cursor.getString(0) to name)
                }
            }
        } ?: emptyList()
    }

    /** The tree's own document named [temporaryName], reopened to append, with the bytes it already holds. */
    override fun resume(tree: String, temporaryName: String): PendingSharedModel? {
        val treeUri = Uri.parse(tree)
        require(treeUri.scheme == ContentResolver.SCHEME_CONTENT && DocumentsContract.isTreeUri(treeUri))
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, DocumentsContract.getTreeDocumentId(treeUri))
        val columns = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_SIZE,
        )
        val (id, size) = resolver.query(children, columns, null, null, null)?.use { cursor ->
            var found: Pair<String, Long>? = null
            while (cursor.moveToNext()) {
                if (cursor.getString(1) == temporaryName && !cursor.isNull(2)) {
                    found = cursor.getString(0) to cursor.getLong(2)
                    break
                }
            }
            found
        } ?: return null
        val uri = DocumentsContract.buildDocumentUriUsingTree(treeUri, id)
        check(uri.authority == treeUri.authority)
        // "wa" appends: the kept bytes stay as they are and the rest follows them. A provider that cannot append
        // loses the partial, and the transfer starts again from zero under the same name.
        val stream = runCatching { resolver.openOutputStream(uri, "wa") }.getOrNull()
        if (stream == null) {
            runCatching { DocumentsContract.deleteDocument(resolver, uri) }
            return null
        }
        return SafPendingModel(resolver, uri, stream, size)
    }
}

private class SafPendingModel(
    private val resolver: ContentResolver,
    private val uri: Uri,
    private var stream: OutputStream?,
    override val kept: Long = 0,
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

    override fun keep() {
        val old = stream
        stream = null
        old?.flush()
        old?.close()
    }

    override fun discard() {
        val old = stream
        stream = null
        closeAndDiscard(
            close = { old?.close() },
            discard = { resolver.deleteOrGone(uri, "Temporary document cleanup failed") },
        )
    }
}

/** Delete the document at [uri], counting one that is already gone as deleted ([deleteOrGone]). */
private fun ContentResolver.deleteOrGone(uri: Uri, failure: String) = deleteOrGone(
    delete = { DocumentsContract.deleteDocument(this, uri) },
    // A DocumentsProvider answers a query for a missing document with no cursor.
    exists = {
        query(uri, arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID), null, null, null)
            ?.use { it.moveToFirst() } ?: false
    },
    failure = failure,
)

/**
 * Delete, and count a document that is no longer there as deleted. On Android 15 the external storage provider can
 * throw "Failed to delete" for a file already gone from the folder (#1339), and a Stop whose cleanup failed that way
 * was reported as a failure. Only a document still present after a failed delete is an error. If presence cannot be
 * read, it is assumed present.
 */
internal fun deleteOrGone(delete: () -> Boolean, exists: () -> Boolean, failure: String) {
    val error = try {
        if (delete()) return
        null
    } catch (thrown: Exception) {
        thrown
    }
    val present = try {
        exists()
    } catch (check: Exception) {
        error?.addSuppressed(check)
        true
    }
    if (present) throw error ?: IllegalStateException(failure)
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
