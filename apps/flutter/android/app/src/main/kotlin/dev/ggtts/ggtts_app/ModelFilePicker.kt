package dev.ggtts.ggtts_app

import android.app.Activity
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.net.Uri
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/** Owns one system-picker request and its background import for this Activity. */
internal class ModelFilePicker(private val activity: Activity) {
    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())
    private var pending: MethodChannel.Result? = null
    private var kind: String? = null
    private var cancellation: AtomicBoolean? = null
    private var retainDocument = false
    private val newGrants = PendingDocumentGrants { value ->
        activity.contentResolver.releasePersistableUriPermission(Uri.parse(value), Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }

    fun settleDocuments(keep: List<String>) {
        require(keep.size <= 3)
        newGrants.settle(keep.toSet())
    }

    /**
     * What a picked document is ("describe": its name and size, where its provider tells them) or its SHA-256, which
     * takes seconds for a model. The reader compares them with the published files.
     */
    fun examine(what: String, uri: String?, result: MethodChannel.Result) {
        val document = uri?.let(Uri::parse)
        if (document == null || document.scheme != "content") {
            result.error("unavailable", "The selected document is unavailable.", null)
            return
        }
        val resolver = activity.applicationContext.contentResolver
        worker.execute {
            val outcome = runCatching {
                if (what == "describe") describe(resolver, document)
                else sha256(resolver.openInputStream(document) ?: error("Document could not be opened"))
            }
            main.post {
                outcome.fold({ result.success(it) }, { result.error("unavailable", "Could not read the selected file.", null) })
            }
        }
    }

    private fun describe(resolver: android.content.ContentResolver, document: Uri): Map<String, Any?> {
        val columns = arrayOf(android.provider.OpenableColumns.DISPLAY_NAME, android.provider.OpenableColumns.SIZE)
        return resolver.query(document, columns, null, null, null)?.use {
            if (!it.moveToFirst()) null
            else mapOf("name" to it.getString(0), "size" to if (it.isNull(1)) null else it.getLong(1))
        } ?: emptyMap()
    }

    fun pick(kind: String?, result: MethodChannel.Result, retainDocument: Boolean = false) {
        if (pending != null || kind !in listOf("model", "codec", "voice")) {
            result.error("unavailable", "A file selection is already active or invalid.", null)
            return
        }
        pending = result
        this.kind = kind
        this.retainDocument = retainDocument
        cancellation = AtomicBoolean(false)
        try {
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = "*/*"
                if (retainDocument) addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
            }
            @Suppress("DEPRECATION")
            activity.startActivityForResult(intent, REQUEST)
        } catch (_: Exception) {
            finishError("Could not open the system file picker.")
        }
    }

    fun result(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        if (requestCode != REQUEST) return false
        val current = pending ?: return true
        if (resultCode != Activity.RESULT_OK) {
            pending = null; kind = null; cancellation = null; retainDocument = false
            current.success(null)
            return true
        }
        val uri = data?.data
        val selectedKind = kind
        val cancel = cancellation
        if (uri == null || uri.scheme != "content" || selectedKind == null || cancel == null) {
            finishError("The selected document is unavailable.")
            return true
        }
        if (retainDocument) {
            try {
                require((data?.flags ?: 0) and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
                val alreadyGranted = activity.contentResolver.persistedUriPermissions.any { it.uri == uri && it.isReadPermission }
                activity.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
                newGrants.acquired(uri.toString(), alreadyGranted)
                check(activity.contentResolver.persistedUriPermissions.any { it.uri == uri && it.isReadPermission })
                pending = null; kind = null; cancellation = null; retainDocument = false
                current.success(uri.toString())
            } catch (_: Exception) {
                finishError("Could not retain access to the selected document.")
            }
            return true
        }
        try {
            worker.execute {
                val outcome = runCatching {
                    val stream = activity.contentResolver.openInputStream(uri)
                        ?: error("Document could not be opened")
                    PrivateModelImport.import(File(activity.filesDir, "model-imports"), selectedKind, stream, cancel::get)
                }
                main.post {
                    if (pending !== current || cancel.get()) {
                        outcome.getOrNull()?.let { it.delete(); it.parentFile?.delete() }
                    } else {
                        pending = null; kind = null; cancellation = null
                        outcome.fold({ current.success(it.absolutePath) }, {
                            current.error("import_failed", "Could not import the selected file.", null)
                        })
                    }
                }
            }
        } catch (_: Exception) {
            finishError("Could not start the file import.")
        }
        return true
    }

    fun close() {
        cancellation?.set(true)
        pending?.error("cancelled", "File selection was interrupted.", null)
        pending = null; kind = null; cancellation = null; retainDocument = false
        worker.shutdownNow()
    }

    private fun finishError(message: String) {
        val reply = pending
        pending = null; kind = null; cancellation = null; retainDocument = false
        reply?.error("picker_failed", message, null)
    }

    companion object {
        private const val REQUEST = 49312

        /** Ends with an error when the activity closes, which interrupts the worker. */
        fun sha256(input: java.io.InputStream): String = input.use {
            val digest = java.security.MessageDigest.getInstance("SHA-256")
            val buffer = ByteArray(1024 * 1024)
            while (true) {
                check(!Thread.currentThread().isInterrupted) { "Interrupted" }
                val n = it.read(buffer)
                if (n < 0) break
                digest.update(buffer, 0, n)
            }
            digest.digest().joinToString("") { byte -> "%02x".format(byte) }
        }
    }
}
