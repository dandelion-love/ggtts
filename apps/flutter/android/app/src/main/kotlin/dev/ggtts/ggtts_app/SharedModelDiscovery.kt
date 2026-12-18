package dev.ggtts.ggtts_app

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document

/** Direct children only. No path resolution or write access to existing documents. */
internal fun findSharedModel(
    resolver: ContentResolver, tree: String, filename: String, size: Long, sha256: String,
): String? {
    val folder = Uri.parse(tree)
    require(folder.scheme == "content" && DocumentsContract.isTreeUri(folder))
    check(resolver.persistedUriPermissions.any { it.uri == folder && it.isReadPermission })
    val children = DocumentsContract.buildChildDocumentsUriUsingTree(
        folder, DocumentsContract.getTreeDocumentId(folder),
    )
    val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_SIZE)
    val reader = SafSharedModelReader(resolver)
    val cursor = resolver.query(children, columns, null, null, null)
        ?: error("Could not list the selected folder")
    return cursor.use {
        val candidates = sequence {
            while (it.moveToNext()) {
                if (it.isNull(0) || it.isNull(1)) continue
                val uri = DocumentsContract.buildDocumentUriUsingTree(folder, it.getString(0))
                yield(ModelCandidate(uri.toString(), it.getString(1), if (it.isNull(2)) null else it.getLong(2)))
            }
        }
        verifiedCandidate(candidates, filename, size, sha256) { uri ->
            // Use the same grant, containment, seekability, length and hash checks
            // as a normal load. The eventual lease rechecks its own descriptor.
            reader.open(tree, SharedModelReadSpec("model", uri, size, sha256)).close()
        }
    }
}

internal data class ModelCandidate(val uri: String, val name: String, val size: Long?)

internal fun verifiedCandidate(
    candidates: Sequence<ModelCandidate>, filename: String, size: Long, sha256: String,
    verify: (String) -> Unit,
): String? {
    require(size > 0 && sha256.matches(Regex("[0-9a-f]{64}")))
    require(filename.matches(Regex("[A-Za-z0-9][A-Za-z0-9._-]{0,255}")))
    val generated = Regex("ggtts-${sha256.take(12)}-[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}-${Regex.escape(filename)}")
    for (doc in candidates) {
        if (doc.name != filename && !generated.matches(doc.name)) continue
        if (doc.size != null && doc.size >= 0 && doc.size != size) continue
        try {
            verify(doc.uri)
            return doc.uri
        } catch (_: ModelPinMismatch) {
            // A damaged copy must not hide a good duplicate later in the folder.
        } catch (_: java.io.FileNotFoundException) {
            // Removed since the listing.
        }
    }
    return null
}

internal class ModelPinMismatch : IllegalStateException("Model does not match its pinned size and SHA-256")
