// The reader's questions about free room, on the ggtts/device_room channel, asked before a model is downloaded or
// loaded. Each answers null where the platform cannot say; the reader then goes on without the check.
// - freeStorage {tree}: the bytes an app can still write on the volume of a shared document tree. Only trees of
//   Android's own storage provider name their volume; any other provider's tree answers null.
// - availableMemory: the memory the system can give out before it starts closing apps (ActivityManager's availMem).
package dev.ggtts.ggtts_app

import android.app.ActivityManager
import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.StatFs
import android.os.storage.StorageManager
import android.provider.DocumentsContract
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel

object DeviceRoom {
    const val NAME = "ggtts/device_room"
    private const val EXTERNAL_STORAGE = "com.android.externalstorage.documents"

    fun handle(context: Context, call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "freeStorage" -> result.success(
                call.argument<String>("tree")?.let { runCatching { freeStorage(context, it) }.getOrNull() }
            )
            "availableMemory" -> result.success(runCatching { availableMemory(context) }.getOrNull())
            else -> result.notImplemented()
        }
    }

    /**
     * The storage volume a document of Android's storage provider is on: `primary`, or a card's or drive's id
     * (`1A2B-3C4D`), from a document id such as `primary:Models/ggtts`. Null for any other provider or shape.
     */
    internal fun volumeOf(authority: String?, documentId: String?): String? {
        if (authority != EXTERNAL_STORAGE || documentId == null) return null
        val colon = documentId.indexOf(':')
        return if (colon > 0) documentId.substring(0, colon) else null
    }

    private fun freeStorage(context: Context, tree: String): Long? {
        val uri = Uri.parse(tree)
        if (uri.scheme != ContentResolver.SCHEME_CONTENT || !DocumentsContract.isTreeUri(uri)) return null
        val volume = volumeOf(uri.authority, DocumentsContract.getTreeDocumentId(uri)) ?: return null
        val root = if (volume == "primary") {
            Environment.getExternalStorageDirectory()
        } else {
            val storage = context.getSystemService(Context.STORAGE_SERVICE) as? StorageManager
            val found = storage?.storageVolumes?.firstOrNull { volume.equals(it.uuid, ignoreCase = true) }
            if (Build.VERSION.SDK_INT >= 30) found?.directory else null
        } ?: return null
        return StatFs(root.path).availableBytes
    }

    private fun availableMemory(context: Context): Long? {
        val manager = context.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager ?: return null
        return ActivityManager.MemoryInfo().also { manager.getMemoryInfo(it) }.availMem
    }
}
