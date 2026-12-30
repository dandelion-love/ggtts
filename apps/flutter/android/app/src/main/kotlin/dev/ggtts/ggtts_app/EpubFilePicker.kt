package dev.ggtts.ggtts_app

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.DocumentsContract
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/** One document request at a time; provider bytes are never trusted or buffered whole. */
internal class EpubFilePicker(private val activity: Activity) {
    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())
    private val root get() = File(activity.cacheDir, "epub-snapshots")
    private val gate = EpubRequestGate()
    private var pending: MethodChannel.Result? = null
    private var cancellation: AtomicBoolean? = null

    fun pick(result: MethodChannel.Result) {
        if (!gate.begin()) { result.error("unavailable", "A document selection is already active.", null); return }
        pending = result
        cancellation = AtomicBoolean(false)
        try {
            epubSnapshotSession.prepare(root)
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = "application/epub+zip"
                putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("application/epub+zip", "application/octet-stream"))
                // Android otherwise opens where the app last picked anything, which is the model folder. The first
                // time it opens at Downloads, then where the last book was.
                if (Build.VERSION.SDK_INT >= 26) putExtra(DocumentsContract.EXTRA_INITIAL_URI, start())
            }
            @Suppress("DEPRECATION")
            activity.startActivityForResult(intent, REQUEST)
        } catch (_: Exception) { finishError("Could not open the document picker.") }
    }

    private val places get() = activity.getSharedPreferences("epub_picker", Context.MODE_PRIVATE)

    private fun start(): Uri = places.getString(LAST, null)?.let(Uri::parse)
        ?: DocumentsContract.buildDocumentUri("com.android.providers.downloads.documents", "downloads")

    fun result(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        if (requestCode != REQUEST) return false
        val reply = pending ?: run { gate.finish(); return true }
        if (resultCode != Activity.RESULT_OK) { gate.finish(); pending = null; cancellation = null; reply.success(null); return true }
        val uri = data?.data
        val cancel = cancellation
        if (uri == null || uri.scheme != "content" || cancel == null) { finishError("The selected document is unavailable."); return true }
        places.edit().putString(LAST, uri.toString()).apply()
        try {
            worker.execute {
                val outcome = runCatching {
                    val input = activity.contentResolver.openInputStream(uri) ?: error("Document could not be opened")
                    PrivateEpubSnapshot.copy(root, input, cancel::get)
                }
                main.post {
                    gate.finish()
                    if (pending !== reply || cancel.get()) {
                        outcome.getOrNull()?.parentFile?.name?.let { PrivateEpubSnapshot.release(root, it) }
                    } else {
                        pending = null; cancellation = null
                        outcome.fold({ reply.success(mapOf("path" to it.absolutePath, "handle" to requireNotNull(it.parentFile).name)) }, {
                            reply.error("import_failed", "Could not import the selected EPUB or it exceeds 32 MiB.", null)
                        })
                    }
                }
            }
        } catch (_: Exception) { finishError("Could not start EPUB import.") }
        return true
    }

    fun cancel() {
        cancellation?.set(true)
        pending?.error("cancelled", "EPUB selection was interrupted.", null)
        pending = null; cancellation = null
    }

    fun release(handle: String?): Boolean = handle != null && PrivateEpubSnapshot.release(root, handle)
    fun close() { cancel(); worker.shutdownNow() }
    private fun finishError(message: String) { gate.finish(); val reply = pending; pending = null; cancellation = null; reply?.error("picker_failed", message, null) }
    companion object {
        private const val REQUEST = 49313
        private const val LAST = "last"
    }
}
