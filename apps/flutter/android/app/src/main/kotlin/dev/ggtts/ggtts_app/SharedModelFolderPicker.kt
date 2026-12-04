package dev.ggtts.ggtts_app

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import io.flutter.plugin.common.MethodChannel

/** One user-driven folder choice at a time; no filesystem path is inferred. */
internal class SharedModelFolderPicker(private val activity: Activity) {
    private var pending: MethodChannel.Result? = null

    fun pick(result: MethodChannel.Result, initialTree: String? = null) {
        if (pending != null) { result.error("busy", "A folder selection is already active.", null); return }
        pending = result
        try {
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
                    Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    val previous = runCatching {
                        initialTree?.let(Uri::parse)?.takeIf {
                            it.scheme == "content" && DocumentsContract.isTreeUri(it)
                        }
                    }.getOrNull()
                    val suggested = previous ?: DocumentsContract.buildDocumentUri(
                        "com.android.externalstorage.documents", "primary:Documents"
                    )
                    putExtra(DocumentsContract.EXTRA_INITIAL_URI, suggested)
                }
            }
            @Suppress("DEPRECATION")
            activity.startActivityForResult(intent, REQUEST)
        } catch (_: Exception) { finishError() }
    }

    fun result(requestCode: Int, resultCode: Int, data: Intent?): Boolean {
        if (requestCode != REQUEST) return false
        val reply = pending ?: return true
        pending = null
        if (resultCode != Activity.RESULT_OK) { reply.success(null); return true }
        try {
            val uri = requireNotNull(data?.data)
            require(uri.scheme == "content" && DocumentsContract.isTreeUri(uri))
            val wanted = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
            require((data.flags and wanted) == wanted)
            activity.contentResolver.takePersistableUriPermission(uri, wanted)
            check(activity.contentResolver.persistedUriPermissions.any {
                it.uri == uri && it.isReadPermission && it.isWritePermission
            })
            reply.success(uri.toString())
        } catch (_: Exception) {
            reply.error("folder_unavailable", "Could not retain read and write access to that folder.", null)
        }
        return true
    }

    fun close() { pending?.error("cancelled", "Folder selection was interrupted.", null); pending = null }
    private fun finishError() { pending?.error("folder_unavailable", "Could not open the folder picker.", null); pending = null }
    companion object { private const val REQUEST = 49314 }
}
