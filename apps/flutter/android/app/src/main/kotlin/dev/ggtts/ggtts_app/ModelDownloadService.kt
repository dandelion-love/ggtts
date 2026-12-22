// A model download as user-visible background work, on the ggtts/model_download channel. Without it, the reader's
// download runs on a connection Android is free to close once the app leaves the screen, and a 1.5 GB download
// switched away from came back as "Connection closed while receiving data".
// - start {title, channel}: a foreground service of type dataSync, with a notification naming the model. Both strings
//   come from the reader, in its display language; channel names the notification category in Android's settings. On Android 13 and
//   later the notification permission is asked for the first time; a refusal hides the notification and the
//   download still runs.
// - progress {received, total}: the notification's bar and figures.
// - stop: the service ends and its notification goes, whether the download finished, was cancelled or failed.
package dev.ggtts.ggtts_app

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel

/** The notification's words and bar for a download, apart from Android so they can be tested. */
internal object ModelDownloadNotice {
    /** "859 / 1518 MB": megabytes rounded to the nearest whole one, as the reader's own progress line shows them. */
    fun figures(received: Long, total: Long): String =
        if (total > 0) "${mb(received)} / ${mb(total)} MB" else "${mb(received)} MB"

    private fun mb(bytes: Long): Long = (bytes.coerceAtLeast(0) + 500_000) / 1_000_000

    /** The bar's position, 0 to 100, or null while the size is unknown (an indeterminate bar). */
    fun percent(received: Long, total: Long): Int? =
        if (total > 0) (received.coerceAtLeast(0) * 100 / total).toInt().coerceIn(0, 100) else null

    /** Ask for the notification permission: only where Android has one (13 and later), and not yet granted. */
    fun asksPermission(sdk: Int, granted: Boolean): Boolean = sdk >= 33 && !granted
}

/** What the channel asks of the service, apart from Android: start once, update while running, stop once. */
internal class ModelDownloadState {
    var running = false
        private set
    var title = ""
        private set

    /** Start the service (true), or only retitle one already running (false). */
    fun start(newTitle: String): Boolean {
        title = newTitle
        val starts = !running
        running = true
        return starts
    }

    /** Whether a progress update has a notification to land on. */
    fun accepts(): Boolean = running

    /** Stop the service (true), or nothing to stop (false): a stop after a failure that never started is harmless. */
    fun stop(): Boolean {
        val stops = running
        running = false
        return stops
    }

    /**
     * The service ended on its own (Android 15's daily dataSync limit, or the system destroying it). The next start
     * must start it again rather than only retitle a service that is gone.
     */
    fun ended() {
        running = false
    }
}

class ModelDownloadService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        channelName = intent?.getStringExtra(EXTRA_CHANNEL) ?: channelName
        val notice = notification(this, intent?.getStringExtra(EXTRA_TITLE) ?: "", 0, 0)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIFICATION_ID, notice, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIFICATION_ID, notice)
        }
        // A killed process takes the download with it; the reader starts a new one, so nothing restarts this.
        return START_NOT_STICKY
    }

    /** Android 15 ends a dataSync service after six hours a day; the download is ended with it, not left running. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        state.ended()
        stopSelf()
    }

    override fun onDestroy() {
        state.ended()
        super.onDestroy()
    }

    companion object {
        const val NAME = "ggtts/model_download"
        private const val CHANNEL_ID = "model_downloads"
        private const val NOTIFICATION_ID = 0x6d64
        private const val EXTRA_TITLE = "title"
        private const val EXTRA_CHANNEL = "channel"

        // The reader's name for the notification category; English until the reader sends its own.
        private var channelName = "Model downloads"
        private const val PERMISSION_REQUEST = 0x6d65
        private val state = ModelDownloadState()

        fun handle(activity: Activity, call: MethodCall, result: MethodChannel.Result) {
            val context = activity.applicationContext
            try {
                when (call.method) {
                    "start" -> {
                        val title = call.argument<String>("title") ?: ""
                        call.argument<String>("channel")?.takeIf { it.isNotBlank() }?.let { channelName = it }
                        askPermission(activity)
                        if (state.start(title)) {
                            val intent = Intent(context, ModelDownloadService::class.java)
                                .putExtra(EXTRA_TITLE, title)
                                .putExtra(EXTRA_CHANNEL, channelName)
                            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                                context.startForegroundService(intent)
                            } else {
                                context.startService(intent)
                            }
                        }
                        result.success(null)
                    }
                    "progress" -> {
                        if (state.accepts()) {
                            val received = call.argument<Number>("received")?.toLong() ?: 0L
                            val total = call.argument<Number>("total")?.toLong() ?: 0L
                            manager(context).notify(NOTIFICATION_ID, notification(context, state.title, received, total))
                        }
                        result.success(null)
                    }
                    "stop" -> {
                        if (state.stop()) context.stopService(Intent(context, ModelDownloadService::class.java))
                        result.success(null)
                    }
                    else -> result.notImplemented()
                }
            } catch (e: RuntimeException) {
                // The download goes on without its notification rather than failing for it.
                result.error("unavailable", e.message, null)
            }
        }

        private fun askPermission(activity: Activity) {
            val sdk = Build.VERSION.SDK_INT
            if (sdk < 33) return
            val granted =
                activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
            if (ModelDownloadNotice.asksPermission(sdk, granted)) {
                activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), PERMISSION_REQUEST)
            }
        }

        private fun manager(context: Context): NotificationManager =
            context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

        private fun notification(context: Context, title: String, received: Long, total: Long): Notification {
            val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                manager(context).createNotificationChannel(
                    NotificationChannel(CHANNEL_ID, channelName, NotificationManager.IMPORTANCE_LOW)
                )
                Notification.Builder(context, CHANNEL_ID)
            } else {
                @Suppress("DEPRECATION")
                Notification.Builder(context)
            }
            val percent = ModelDownloadNotice.percent(received, total)
            return builder
                .setSmallIcon(android.R.drawable.stat_sys_download)
                .setContentTitle(title.ifEmpty { "Model download" })
                .setContentText(ModelDownloadNotice.figures(received, total))
                .setProgress(100, percent ?: 0, percent == null)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .build()
        }
    }
}
