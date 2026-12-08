package dev.ggtts.ggtts_app

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import java.security.MessageDigest

/** Delete only the one previously shipped, app-named decoder from a granted tree. */
internal fun SharedModelStorage.deleteRetiredDecoder(tree: String, document: String): Boolean =
    deleteVerifiedRetiredDecoder(storageResolver(), tree, document)

internal fun deleteVerifiedRetiredDecoder(resolver: ContentResolver, tree: String, document: String): Boolean {
    val folder = Uri.parse(tree)
    val file = Uri.parse(document)
    require(folder.scheme == "content" && DocumentsContract.isTreeUri(folder))
    require(file.scheme == "content" && file.authority == folder.authority)
    check(resolver.persistedUriPermissions.any { it.uri == folder && it.isReadPermission && it.isWritePermission })
    val parent = DocumentsContract.buildDocumentUriUsingTree(folder, DocumentsContract.getTreeDocumentId(folder))
    check(DocumentsContract.isChildDocument(resolver, parent, file))
    val name = resolver.query(file, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
        check(it.moveToFirst()); it.getString(0)
    } ?: return false
    check(isRetiredDecoderName(name))
    val digest = MessageDigest.getInstance("SHA-256")
    var count = 0L
    (resolver.openInputStream(file) ?: return false).use { input ->
        val buffer = ByteArray(1024 * 1024)
        while (true) {
            val n = input.read(buffer)
            if (n < 0) break
            check(n > 0 && count + n <= 232413728L)
            count += n
            digest.update(buffer, 0, n)
        }
    }
    val hash = digest.digest().joinToString("") { "%02x".format(it.toInt() and 0xff) }
    check(isRetiredDecoderContent(count, hash))
    return DocumentsContract.deleteDocument(resolver, file)
}

internal fun isRetiredDecoderName(name: String): Boolean = Regex(
    "^ggtts-ad3573703b39-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}-qwen-codec-12hz-litert-w64-192-fp16-gpufix1\\.tflite$"
).matches(name)

internal fun isRetiredDecoderContent(size: Long, sha256: String): Boolean =
    size == 232413728L && sha256 == "ad3573703b3985831b7b0153450296af0aebd7038b09bd309370b98e1312b2d4"
