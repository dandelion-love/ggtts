// A finished audiobook export, copied from the app's private storage into a folder the person picked, on the
// ggtts/audiobook_export channel. ggtts-book renders and exports into private storage, where Stop and a killed app
// keep the work for the next export of the same book; only the finished file reaches the person's folder.
// - publish {tree, source, title, format}: create "<title>.<format>" in the tree (made unique, and never starting
//   with a dot), copy the source into it, and answer the name the provider gave it. A failed copy deletes the
//   document it created, so a partial file is never left in the folder.
package dev.ggtts.ggtts_app

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.io.InputStream
import java.io.OutputStream

/** A document being written into the picked folder. */
internal interface AudiobookDocument {
    /** The name the provider gave it, which may differ from the one asked for. */
    val name: String
    val output: OutputStream
    fun delete()
}

/** The picked folder, apart from Android so the naming and copying can be tested. */
internal interface AudiobookFolder {
    /** The names the folder lists. A provider may leave some out (Android 15 hides names starting with a dot). */
    fun names(tree: String): Set<String>
    fun create(tree: String, name: String, mime: String): AudiobookDocument
}

internal object AudiobookPublisher {
    private const val MAX_STEM = 120
    private val unsafe = Regex("[\\\\/:*?\"<>|\\p{Cntrl}]")

    fun mime(format: String): String = when (format) {
        "m4b" -> "audio/mp4"
        "flac" -> "audio/flac"
        else -> throw IllegalArgumentException("An audiobook is .m4b or .flac, not .$format")
    }

    /**
     * The file name's stem from the book's title: characters a provider refuses become spaces, and leading dots and
     * spaces go, so the name is never hidden (#1339). An empty result is [otherwise].
     */
    fun stem(title: String, otherwise: String = "Audiobook"): String {
        val cleaned = unsafe.replace(title, " ").replace(Regex("\\s+"), " ").trim().trimStart('.', ' ').trimEnd('.', ' ')
        val short = if (cleaned.length > MAX_STEM) cleaned.take(MAX_STEM).trimEnd('.', ' ') else cleaned
        return short.ifEmpty { otherwise }
    }

    /** "<stem>.<format>", or "<stem> (2).<format>" and so on when the folder already lists that name. */
    fun unique(stem: String, format: String, existing: Set<String>): String {
        val taken = existing.map { it.lowercase() }.toSet()
        var n = 1
        while (true) {
            val name = if (n == 1) "$stem.$format" else "$stem ($n).$format"
            if (name.lowercase() !in taken) return name
            n++
        }
    }

    /** Copy [source] into a new document in [tree]; answer the document's name. Nothing is replaced. */
    fun publish(folder: AudiobookFolder, tree: String, source: InputStream, title: String, format: String): String {
        val name = unique(stem(title), format, folder.names(tree))
        check(!name.startsWith(".")) { "An audiobook name must not start with a dot" }
        val document = folder.create(tree, name, mime(format))
        try {
            source.use { input -> document.output.use { output -> input.copyTo(output, 1024 * 1024) } }
        } catch (error: Exception) {
            try {
                document.delete()
            } catch (cleanup: Exception) {
                error.addSuppressed(cleanup)
            }
            throw error
        }
        return document.name
    }
}

/** The picked folder through the storage access framework; never resolves a content URI to a path. */
internal class SafAudiobookFolder(private val resolver: ContentResolver) : AudiobookFolder {
    override fun names(tree: String): Set<String> {
        val treeUri = treeUri(tree)
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, DocumentsContract.getTreeDocumentId(treeUri))
        val columns = arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
        return resolver.query(children, columns, null, null, null)?.use { cursor ->
            buildSet { while (cursor.moveToNext()) cursor.getString(0)?.let(::add) }
        } ?: emptySet()
    }

    override fun create(tree: String, name: String, mime: String): AudiobookDocument {
        val treeUri = treeUri(tree)
        check(resolver.persistedUriPermissions.any {
            it.uri == treeUri && it.isReadPermission && it.isWritePermission
        }) { "A persistent read/write folder grant is required" }
        val parent = DocumentsContract.buildDocumentUriUsingTree(treeUri, DocumentsContract.getTreeDocumentId(treeUri))
        val created = DocumentsContract.createDocument(resolver, parent, mime, name)
            ?: error("The provider did not create the audiobook")
        check(created.scheme == ContentResolver.SCHEME_CONTENT && created.authority == treeUri.authority)
        val output = try {
            resolver.openOutputStream(created, "w") ?: error("The provider did not open the audiobook")
        } catch (error: Exception) {
            try {
                DocumentsContract.deleteDocument(resolver, created)
            } catch (cleanup: Exception) {
                error.addSuppressed(cleanup)
            }
            throw error
        }
        val shown = resolver.query(created, arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: name
        return object : AudiobookDocument {
            override val name = shown
            override val output = output
            override fun delete() {
                check(DocumentsContract.deleteDocument(resolver, created)) { "Partial audiobook cleanup failed" }
            }
        }
    }

    private fun treeUri(tree: String): Uri {
        val uri = Uri.parse(tree)
        require(uri.scheme == ContentResolver.SCHEME_CONTENT && DocumentsContract.isTreeUri(uri))
        return uri
    }

    companion object {
        const val NAME = "ggtts/audiobook_export"

        /** Runs on a background task queue: the copy is the size of the book. */
        fun handle(resolver: ContentResolver, call: MethodCall, result: MethodChannel.Result) {
            if (call.method != "publish") { result.notImplemented(); return }
            try {
                val tree = requireNotNull(call.argument<String>("tree"))
                val source = File(requireNotNull(call.argument<String>("source")))
                val title = call.argument<String>("title") ?: ""
                val format = requireNotNull(call.argument<String>("format"))
                require(source.isFile) { "The exported audiobook is missing" }
                val name = AudiobookPublisher.publish(SafAudiobookFolder(resolver), tree, source.inputStream(), title, format)
                result.success(name)
            } catch (e: Exception) {
                result.error("publish_failed", e.message ?: "Could not save the audiobook to that folder.", null)
            }
        }
    }
}
