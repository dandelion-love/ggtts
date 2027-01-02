// The reader's update of itself, on the ggtts/app_update channel. The reader finds and downloads the release APK
// (lib/app_update.dart); this side hands it to Android's PackageInstaller:
// - info: the installed version and build number, whether this is the published app (a release APK can replace no other), and whether
//   the person lets ggtts install apps.
// - ask: Android's "Install unknown apps" page for ggtts.
// - prepare {path, size, sha256}: only a file in the app's own cache/app-update folder. Its bytes are hashed while they
//   are copied into the install session, so what Android gets is what was checked. Answers ready, or why not
//   (cancelled, storage, unverified, failed).
// - commit: Android asks the person to confirm. Answers busy when ggtts is reading, for its own screen or for another
//   app; otherwise when the install ends without replacing the app (cancelled, conflict, storage, failed). A
//   successful one ends this process.
// - discard: drops a prepared copy, and install sessions an earlier run left.
package dev.ggtts.ggtts_app

import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import ggtts.system.ReadGate
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest

object AppUpdater {
    const val NAME = "ggtts/app_update"
    private const val PUBLISHED_ID = "dev.ggtts.ggtts_app"
    private val main by lazy { Handler(Looper.getMainLooper()) }

    /** One install asked for by the reader, answered once. Read and written on the main thread. */
    private class Pending(val result: MethodChannel.Result, val session: Int? = null)

    private var pending: Pending? = null

    /** A session that holds the checked APK and waits for commit. */
    private var prepared: Int? = null

    fun handle(activity: Activity, call: MethodCall, result: MethodChannel.Result) {
        val context = activity.applicationContext
        when (call.method) {
            "info" -> result.success(mapOf(
                "version" to installed(context)?.versionName,
                "build" to installed(context)?.let(::buildNumber),
                "updatable" to updatable(
                    context.packageName, context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0),
                "may_install" to mayInstall(context),
            ))
            "ask" -> try {
                val page = if (Build.VERSION.SDK_INT >= 26) {
                    Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}"))
                } else {
                    Intent(Settings.ACTION_SECURITY_SETTINGS)
                }
                activity.startActivity(page)
                result.success(null)
            } catch (_: Exception) {
                result.error("ask", "Android's install settings are unavailable", null)
            }
            "prepare" -> {
                val path = call.argument<String>("path")
                val size = call.argument<Number>("size")?.toLong()
                val sha256 = call.argument<String>("sha256")
                if (path == null || size == null || sha256 == null) {
                    result.error("invalid", "Update unavailable", null)
                } else {
                    prepare(context, File(path), size, sha256, result)
                }
            }
            "commit" -> commit(context, result)
            "discard" -> {
                // A prepared copy the reader will not commit, and what an ended run left behind.
                if (pending == null) {
                    prepared = null
                    abandonAll(context.packageManager.packageInstaller)
                }
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }

    private fun installed(context: Context): PackageInfo? =
        runCatching { context.packageManager.getPackageInfo(context.packageName, 0) }.getOrNull()

    /** Android's version code, as text. */
    @Suppress("DEPRECATION")
    private fun buildNumber(info: PackageInfo): String =
        if (Build.VERSION.SDK_INT >= 28) info.longVersionCode.toString() else info.versionCode.toString()

    internal fun updatable(packageName: String, debuggable: Boolean) = packageName == PUBLISHED_ID && !debuggable

    /** Before Android 8 the choice is one switch for the whole device, which Android itself raises when it is off. */
    private fun mayInstall(context: Context) =
        Build.VERSION.SDK_INT < 26 || context.packageManager.canRequestPackageInstalls()

    /** The reader's own download, and not a path out of its folder. */
    internal fun inUpdateFolder(file: File, cache: File): Boolean =
        file.canonicalFile.parentFile == File(cache, "app-update").canonicalFile

    /** Copies [input] and says whether it was exactly [size] bytes with this SHA-256. */
    internal fun copyChecked(input: InputStream, output: OutputStream, size: Long, sha256: String): Boolean {
        val hash = MessageDigest.getInstance("SHA-256")
        val buffer = ByteArray(1 shl 16)
        var copied = 0L
        while (true) {
            val read = input.read(buffer)
            if (read < 0) break
            copied += read
            if (copied > size) return false
            hash.update(buffer, 0, read)
            output.write(buffer, 0, read)
        }
        return copied == size && hash.digest().joinToString("") { "%02x".format(it) } == sha256
    }

    /** The reader's name for a session that ended without replacing the app. */
    internal fun end(status: Int): String = when (status) {
        PackageInstaller.STATUS_FAILURE_ABORTED -> "cancelled"
        PackageInstaller.STATUS_FAILURE_CONFLICT -> "conflict"
        PackageInstaller.STATUS_FAILURE_STORAGE -> "storage"
        else -> "failed"
    }

    private fun finish(which: Pending, end: String) {
        if (pending !== which) return
        pending = null
        which.result.success(end)
    }

    /** Copies the APK into a session that is not yet committed, and answers "ready" or why it could not. */
    private fun prepare(context: Context, file: File, size: Long, sha256: String, result: MethodChannel.Result) {
        // Asked again while Android's question is out of sight: the earlier one ends and its session goes.
        pending?.let { finish(it, "cancelled") }
        prepared = null
        val mine = Pending(result)
        pending = mine
        Thread({
            val installer = context.packageManager.packageInstaller
            abandonAll(installer)
            var id: Int? = null
            val end = try {
                if (!inUpdateFolder(file, context.cacheDir) || !file.isFile) {
                    "unverified"
                } else {
                    val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
                    params.setAppPackageName(context.packageName)
                    params.setSize(size)
                    val created = installer.createSession(params)
                    id = created
                    val whole = installer.openSession(created).use { session ->
                        session.openWrite("ggtts.apk", 0, size).use { output ->
                            val same = file.inputStream().use { copyChecked(it, output, size, sha256) }
                            if (same) session.fsync(output)
                            same
                        }
                    }
                    if (whole) "ready" else "unverified"
                }
            } catch (_: IOException) {
                if (context.cacheDir.usableSpace < size) "storage" else "failed"
            } catch (_: Exception) {
                "failed"
            }
            main.post {
                if (end == "ready" && pending === mine) {
                    prepared = id
                } else {
                    id?.let { runCatching { installer.abandonSession(it) } }
                }
                finish(mine, end)
            }
        }, "ggtts-app-update").start()
    }

    /**
     * Hands the prepared session to Android, unless ggtts is reading, for its own screen or for another app: the
     * update ends this process, and the copy before this took long enough for a read to start.
     */
    private fun commit(context: Context, result: MethodChannel.Result) {
        val session = prepared ?: return result.success("failed")
        prepared = null
        val installer = context.packageManager.packageInstaller
        if (held("commit")) {
            runCatching { installer.abandonSession(session) }
            return result.success("busy")
        }
        val mine = Pending(result, session)
        pending = mine
        try {
            installer.openSession(session).use { it.commit(answer(context, session).intentSender) }
        } catch (_: Exception) {
            runCatching { installer.abandonSession(session) }
            finish(mine, "failed")
        }
    }

    /** Whether a read holds the update back, which the device log then names (#1479). */
    private fun held(step: String): Boolean {
        val reading = ReadGate.PROCESS.reading
        if (ReadGate.PROCESS.busy) Log.i("ggtts-update", "gate at $step: ${ReadGate.PROCESS.holders} held=$reading")
        return reading
    }

    private fun abandonAll(installer: PackageInstaller) {
        runCatching { installer.mySessions }.getOrNull()?.forEach {
            runCatching { installer.abandonSession(it.sessionId) }
        }
    }

    /** Android fills in the session's status, so the intent is mutable; it names this app's own receiver. */
    private fun answer(context: Context, session: Int): PendingIntent = PendingIntent.getBroadcast(
        context, session, Intent(context, AppUpdateReceiver::class.java),
        PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0),
    )

    internal fun answered(context: Context, intent: Intent) {
        val mine = pending ?: return
        if (intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1) != mine.session) return
        val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        if (status == PackageInstaller.STATUS_SUCCESS) return
        if (status != PackageInstaller.STATUS_PENDING_USER_ACTION) {
            finish(mine, end(status))
            return
        }
        // A read that started since commit goes on; the reader offers Install again.
        if (held("answered")) {
            mine.session?.let { runCatching { context.packageManager.packageInstaller.abandonSession(it) } }
            finish(mine, "busy")
            return
        }
        @Suppress("DEPRECATION")
        val question = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
        try {
            // A prompt the person left stays in its own task, and Android would bring that one back, for a session that
            // is gone: answering it does nothing. CLEAR_TASK replaces it with this session's.
            context.startActivity(requireNotNull(question)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
        } catch (_: Exception) {
            finish(mine, "failed")
        }
    }
}

/** Hears from Android's installer. Not exported: only this app's own PendingIntent reaches it. */
class AppUpdateReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = AppUpdater.answered(context.applicationContext, intent)
}
