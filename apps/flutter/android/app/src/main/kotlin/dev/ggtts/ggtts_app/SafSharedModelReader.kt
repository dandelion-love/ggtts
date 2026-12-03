package dev.ggtts.ggtts_app

import android.content.ContentResolver
import android.net.Uri
import android.os.Build
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.system.Os
import android.system.OsConstants
import java.security.MessageDigest

/** Open a granted tree's document, verify that exact descriptor, and keep it open. */
internal class SafSharedModelReader(private val resolver: ContentResolver) : SharedModelReadBackend {
    override fun open(tree: String, file: SharedModelReadSpec): SharedModelDescriptor {
        val treeUri = Uri.parse(tree)
        val fileUri = Uri.parse(file.uri)
        require(treeUri.scheme == ContentResolver.SCHEME_CONTENT && DocumentsContract.isTreeUri(treeUri))
        require(fileUri.scheme == ContentResolver.SCHEME_CONTENT && fileUri.authority == treeUri.authority)
        check(resolver.persistedUriPermissions.any { it.uri == treeUri && it.isReadPermission }) {
            "Persistent folder access is unavailable"
        }
        // Always use the tree-scoped URI, even if the stored document URI was
        // returned in direct form. Android enforces that its document ID is a
        // descendant of the granted tree when the provider opens it. The
        // explicit isChildDocument API is only available from Android 10.
        val child = DocumentsContract.buildDocumentUriUsingTree(treeUri, DocumentsContract.getDocumentId(fileUri))
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val root = DocumentsContract.buildDocumentUriUsingTree(treeUri, DocumentsContract.getTreeDocumentId(treeUri))
            check(DocumentsContract.isChildDocument(resolver, root, child)) { "Model is outside the selected folder" }
        }
        val held = resolver.openFileDescriptor(child, "r") ?: error("The provider could not open the model")
        try {
            // Duplicates share an offset, so no native reader may use the held
            // descriptor until verification and the final rewind have completed.
            Os.lseek(held.fileDescriptor, 0, OsConstants.SEEK_SET)
            val digest = MessageDigest.getInstance("SHA-256")
            var count = 0L
            ParcelFileDescriptor.AutoCloseInputStream(ParcelFileDescriptor.dup(held.fileDescriptor)).use { input ->
                val buffer = ByteArray(1024 * 1024)
                while (true) {
                    val read = input.read(buffer)
                    if (read < 0) break
                    check(read != 0) { "The provider returned an empty read" }
                    check(read.toLong() <= file.size - count) { "Model exceeds its pinned size" }
                    count += read
                    digest.update(buffer, 0, read)
                }
            }
            val hash = digest.digest().joinToString("") { "%02x".format(it.toInt() and 0xff) }
            check(count == file.size && hash == file.sha256) { "Model does not match its pinned size and SHA-256" }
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
