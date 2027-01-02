// A saved read's audio or the feedback on it, given to another app or to the phone's Music folder, on the ggtts/read_files channel (#1543).
// - canSaveToMusic: whether the phone lets an app add music without a storage permission (Android 10 and later).
// - share {path, text}: Android's share sheet with the FLAC, or with feedback.json beside it (#1546). The app that the
//   person picks may read that one file.
// - saveToMusic {path, text}: a copy in Music/ggtts; answers the name it got. Nothing is replaced, and a copy that
//   fails is deleted.
package dev.ggtts.ggtts_app

import android.app.Activity
import android.content.ClipData
import android.content.ContentResolver
import android.content.ContentValues
import android.content.Intent
import android.os.Build
import android.provider.MediaStore
import androidx.annotation.RequiresApi
import androidx.core.content.FileProvider
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.io.InputStream
import java.io.OutputStream

/** An audio file being added to Music, hidden from other apps until [publish]. */
internal interface MusicEntry {
    val output: OutputStream
    /** Shows it, and answers the name it got. */
    fun publish(): String
    fun delete()
}

internal object ReadFiles {
    const val NAME = "ggtts/read_files"
    private const val MIME = "audio/flac"
    private const val FEEDBACK = "feedback.json"

    /** A file name from the start of the read's first line. */
    fun name(text: String, ending: String = ".flac"): String {
        val line = text.lineSequence().map { it.trim() }.firstOrNull { it.isNotEmpty() } ?: ""
        val end = line.offsetByCodePoints(0, minOf(40, line.codePointCount(0, line.length)))
        return AudiobookPublisher.stem(line.substring(0, end), "ggtts read") + ending
    }

    /** Only a saved read's audio and feedback leave the app: a file directly in a folder of [reads]. */
    fun owned(reads: File, path: String): File {
        val file = File(path).canonicalFile
        require(file.isFile && (file.extension == "flac" || file.name == FEEDBACK) &&
            file.parentFile?.parentFile == reads.canonicalFile) {
            "Not a saved read"
        }
        return file
    }

    /** Copies [size] bytes of [source] into [entry] and shows it, or deletes it. */
    fun copy(source: InputStream, size: Long, entry: MusicEntry): String {
        try {
            val copied = source.use { input -> entry.output.use { output -> input.copyTo(output, 1024 * 1024) } }
            check(copied == size) { "Only $copied of $size bytes were copied" }
            return entry.publish()
        } catch (error: Exception) {
            try {
                entry.delete()
            } catch (cleanup: Exception) {
                error.addSuppressed(cleanup)
            }
            throw error
        }
    }

    @RequiresApi(Build.VERSION_CODES.Q)
    private fun musicEntry(resolver: ContentResolver, name: String): MusicEntry {
        val uri = checkNotNull(resolver.insert(
            MediaStore.Audio.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY),
            ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, name)
                put(MediaStore.MediaColumns.MIME_TYPE, MIME)
                put(MediaStore.MediaColumns.RELATIVE_PATH, "Music/ggtts")
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            },
        )) { "Music did not take the file" }
        return object : MusicEntry {
            override val output: OutputStream
                get() = checkNotNull(resolver.openOutputStream(uri, "w")) { "Music did not open the file" }

            override fun publish(): String {
                val shown = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
                check(resolver.update(uri, shown, null, null) == 1) { "Music did not keep the file" }
                return resolver.query(uri, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), null, null, null)
                    ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: name
            }

            override fun delete() {
                resolver.delete(uri, null, null)
            }
        }
    }

    /** Runs on a background task queue: a long read is tens of megabytes. */
    fun handle(activity: Activity, call: MethodCall, result: MethodChannel.Result) {
        if (call.method == "canSaveToMusic") {
            result.success(Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q)
            return
        }
        if (call.method != "share" && call.method != "saveToMusic") { result.notImplemented(); return }
        try {
            val file = owned(File(activity.filesDir, "reads"), requireNotNull(call.argument<String>("path")))
            val feedback = file.name == FEEDBACK
            require(!feedback || call.method == "share") { "Not audio" }
            val name = name(call.argument<String>("text") ?: "", if (feedback) " feedback.json" else ".flac")
            if (call.method == "share") {
                val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.reads", file, name)
                val send = Intent(Intent.ACTION_SEND).setType(if (feedback) "application/json" else MIME).putExtra(Intent.EXTRA_STREAM, uri)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                send.clipData = ClipData.newUri(activity.contentResolver, name, uri)
                activity.startActivity(Intent.createChooser(send, null))
                result.success(null)
            } else {
                check(Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) { "This Android needs a storage permission" }
                result.success(copy(file.inputStream(), file.length(), musicEntry(activity.contentResolver, name)))
            }
        } catch (error: Exception) {
            result.error("failed", error.message, null)
        }
    }
}
