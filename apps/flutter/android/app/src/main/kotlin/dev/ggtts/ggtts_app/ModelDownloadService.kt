// Long work as user-visible background work: a foreground service with a progress notification, so Android does not
// stop the work once the reader leaves the screen. One implementation serves five kinds of work, each on its own
// channel and service, so their notifications and lifetimes stay apart:
// - a model download, on ggtts/model_download (ModelDownloadService, type dataSync). Without it, a 1.5 GB download
//   switched away from came back as "Connection closed while receiving data";
// - an update of the app itself, on ggtts/update_download (AppUpdateDownloadService, type dataSync);
// - an audiobook export, on ggtts/book_export (AudiobookExportService), which renders for minutes to hours: type
//   mediaProcessing on Android 15 and later, dataSync before, where mediaProcessing does not exist;
// - passages rendered for later (RenderQueueService, #1545), types as for an export, with a Stop button that the
//   reader answers ("stop" on its channel);
// - a read that plays on (ReadPlaybackService.kt), type mediaPlayback, with a media notification of its own.
// Each channel takes:
// - start {title, channel}: the service, with a notification naming the work. Both strings come from the reader, in
//   its display language; channel names the notification category in Android's settings. On Android 13 and later
//   the notification permission is asked for the first time; a refusal hides the notification and the work still
//   runs.
// - progress {received, total, text?}: the notification's bar, and its figures (text, or the kind's own).
// - stop: the service ends and its notification goes, whether the work finished, was cancelled or failed.
// - finished {title, text, failed?}: after a stop, a notice that the work is done and waits for the person, or that it
//   failed; clear removes it.
// The work runs in the screen's Flutter engine. When that goes for good (the person swipes ggtts away, say), the service
// and its notification go too.
// An export also holds a partial wake lock for exactly its service's life: a foreground service keeps the process, not
// the CPU, and an export is CPU-bound rendering that would crawl with the screen off. When Android ends an export at
// its daily limit for the type (onTimeout, about six hours a day from Android 15), the service tells the reader on its
// channel ("timeout"), so the render stops and keeps its chapters, and leaves a "paused, open to continue" notice.
package dev.ggtts.ggtts_app

import android.Manifest
import android.app.Activity
import android.app.PendingIntent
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
import android.os.PowerManager
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel

/** The notification's words and bar, apart from Android so they can be tested. */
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

/** What differs between the kinds of background work; everything else is shared. */
internal enum class BackgroundWorkKind(
    val channel: String,
    val channelId: String,
    val defaultChannelName: String,
    val defaultTitle: String,
    val notificationId: Int,
) {
    DOWNLOAD("ggtts/model_download", "model_downloads", "Model downloads", "Model download", 0x6d64),
    UPDATE("ggtts/update_download", "app_updates", "App updates", "App update", 0x7570),
    EXPORT("ggtts/book_export", "book_exports", "Audiobook exports", "Audiobook export", 0x6265),
    READ("ggtts/read_playback", "read_playback", "Reading aloud", "Reading aloud", 0x7264),
    QUEUE("ggtts/render_queue", "render_queue", "Render queue", "Render queue", 0x7271);

    /** CPU-bound work holds a partial wake lock while it runs; a download waits on the network and does not. */
    val keepsCpuAwake: Boolean get() = this == EXPORT || this == READ || this == QUEUE

    /** Android shows the controls of playing media without the permission to notify, so a read does not ask for it. */
    val asksToNotify: Boolean get() = this != READ

    /** Work Android's daily limit ends is paused for the reader to continue, rather than ended without a word. */
    val pausesOnTimeout: Boolean get() = this == EXPORT || this == QUEUE

    /** Bytes from the network: the figures are megabytes and the icon is Android's download. */
    val downloads: Boolean get() = this == DOWNLOAD || this == UPDATE

    /** The id of the paused or finished notice, beside the running one's so the two never replace each other. */
    val pausedNotificationId: Int get() = notificationId + 1

    /** The paused notice's words when the reader sent none. */
    val defaultPausedText: String
        get() = "Paused at Android's background limit. Open ggtts to continue."

    /** The foreground service type for this work on Android [sdk]. */
    fun serviceType(sdk: Int): Int = when {
        this == READ -> ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
        (this == EXPORT || this == QUEUE) && sdk >= 35 -> ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROCESSING
        else -> ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
    }

    /** The figures under the title: the reader's own words when it sent them, else the kind's. */
    fun figures(received: Long, total: Long, text: String?): String = when {
        !text.isNullOrBlank() -> text
        downloads -> ModelDownloadNotice.figures(received, total)
        total > 0 -> "${received.coerceAtLeast(0)} / $total"
        else -> ""
    }
}

/** A held wake lock, taken once and released once, apart from Android so every exit can be tested. */
internal class WakeHold(private val acquire: () -> Unit, private val release: () -> Unit) {
    var held = false
        private set

    fun take() {
        if (!held) {
            acquire()
            held = true
        }
    }

    fun drop() {
        if (held) {
            held = false
            release()
        }
    }
}

/**
 * What a channel asks of its service, apart from Android: start once, update while running, stop once; and, for
 * work that keeps the CPU awake, the wake hold, taken when the service begins and dropped on every way it ends.
 */
internal class BackgroundWorkState(val kind: BackgroundWorkKind = BackgroundWorkKind.DOWNLOAD) {
    var running = false
        private set
    var title = ""
        private set

    /** The reader's words for the paused notice (from its progress), or null for the kind's own. */
    var pausedText: String? = null

    /** The wake hold for work that keeps the CPU awake; set by the service the first time it begins. */
    var hold: WakeHold? = null

    /** The service is in the foreground. Only then may it be stopped from outside. */
    private var begun = false

    /** Whether the work needs the CPU now; a read can be paused before its service has begun. */
    private var awake = true

    /** A stop was asked of the service and it has not gone yet: what started since is a new run. */
    private var stopping = false

    /** The service is in the foreground: work that keeps the CPU awake takes its hold. */
    fun began() {
        begun = true
        if (running && awake && kind.keepsCpuAwake) hold?.take()
    }

    /** Work that waits for the person (a paused read) lets the phone sleep until it goes on. */
    fun keepAwake(needed: Boolean) {
        awake = needed
        if (!needed) hold?.drop() else if (running && begun && kind.keepsCpuAwake) hold?.take()
    }

    /**
     * Android ended the service at its daily limit. Answers whether the reader is to be told, so the work pauses and
     * a paused notice is left: only for work that pauses, and only while it was running.
     */
    fun timedOut(): Boolean {
        val pauses = running && kind.pausesOnTimeout
        ended()
        return pauses
    }

    /** The screen whose work this is. Sharing text from another app can open a second one in the same process. */
    private var owner: Any? = null

    /** Whether [screen] started what is running, so that the work ends with it. */
    fun belongsTo(screen: Any): Boolean = running && owner === screen

    /** Start the service (true), or only retitle one already running (false). */
    fun start(newTitle: String, screen: Any? = null): Boolean {
        title = newTitle
        val starts = !running
        if (starts) {
            owner = screen
            awake = true
        }
        running = true
        return starts
    }

    /** Whether a progress update has a notification to land on. */
    fun accepts(): Boolean = running

    /**
     * Stop the service (true), or nothing to stop (false): a stop after a failure that never started is harmless.
     * Android ends an app whose service is stopped before it reached the foreground. So a stop that comes that early
     * also answers false, and the service, once there, sees that nothing is running and stops itself.
     */
    fun stop(): Boolean {
        val stops = running && begun
        running = false
        hold?.drop()
        owner = null
        if (stops) {
            begun = false
            stopping = true
        }
        return stops
    }

    /** The service stops itself because nothing is running. */
    fun leaves() {
        stopping = true
    }

    /** The service is gone. A run that was started after the stop goes on: Android starts a new service for it. */
    fun destroyed() {
        val restarted = stopping && running
        val screen = owner
        ended()
        running = restarted
        if (restarted) owner = screen
    }

    /**
     * The service ended on its own (Android 15's daily limit for its type, or the system destroying it). The next
     * start must start it again rather than only retitle a service that is gone.
     */
    fun ended() {
        running = false
        owner = null
        begun = false
        stopping = false
        hold?.drop()
    }
}

/** The work's states and channel handling, one per kind, shared by every service below. */
internal object BackgroundWork {
    private const val EXTRA_TITLE = "title"
    private const val EXTRA_CHANNEL = "channel"

    /** The notice's button, for work that has one. */
    const val ACTION_STOP = "dev.ggtts.ggtts_app.work.stop"
    private val stopLabels = mutableMapOf<BackgroundWorkKind, String>()
    private const val PERMISSION_REQUEST = 0x6d65

    val states = BackgroundWorkKind.entries.associateWith { BackgroundWorkState(it) }

    /** The channel each kind's reader listens on, for the service to say the work timed out. */
    val channels = mutableMapOf<BackgroundWorkKind, MethodChannel>()

    // The reader's names for the notification categories; English until the reader sends its own.
    private val channelNames = BackgroundWorkKind.entries.associateWith { it.defaultChannelName }.toMutableMap()

    private fun serviceClass(kind: BackgroundWorkKind): Class<out Service> = when (kind) {
        BackgroundWorkKind.DOWNLOAD -> ModelDownloadService::class.java
        BackgroundWorkKind.UPDATE -> AppUpdateDownloadService::class.java
        BackgroundWorkKind.EXPORT -> AudiobookExportService::class.java
        BackgroundWorkKind.READ -> ReadPlaybackService::class.java
        BackgroundWorkKind.QUEUE -> RenderQueueService::class.java
    }

    fun startForeground(service: Service, kind: BackgroundWorkKind, intent: Intent?) {
        intent?.getStringExtra(EXTRA_CHANNEL)?.let { channelNames[kind] = it }
        val notice = notification(service, kind, intent?.getStringExtra(EXTRA_TITLE) ?: "", 0, 0, null)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            service.startForeground(kind.notificationId, notice, kind.serviceType(Build.VERSION.SDK_INT))
        } else {
            service.startForeground(kind.notificationId, notice)
        }
        manager(service).cancel(kind.pausedNotificationId)
        val state = states.getValue(kind)
        if (kind.keepsCpuAwake && state.hold == null) {
            val lock = (service.getSystemService(Context.POWER_SERVICE) as PowerManager)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "ggtts:${kind.channelId}")
                .apply { setReferenceCounted(false) }
            // The cap only guards against a lock left behind; every exit releases it first.
            state.hold = WakeHold({ lock.acquire(WAKE_CAP_MS) }, { if (lock.isHeld) lock.release() })
        }
        state.began()
        if (!state.running) {
            state.leaves()
            service.stopSelf()
        }
    }

    /**
     * [screen]'s Flutter engine is gone for good, and its work with it: a service left behind would show progress that
     * never moves. Another screen's work goes on.
     */
    fun stopOf(screen: Activity) {
        for ((kind, state) in states) {
            if (state.belongsTo(screen) && state.stop()) screen.stopService(Intent(screen, serviceClass(kind)))
        }
    }

    /** Android ended the service at its daily limit: pause work that pauses, and say so where the person sees it. */
    fun timedOut(service: Service, kind: BackgroundWorkKind) {
        val state = states.getValue(kind)
        if (!state.timedOut()) return
        channels[kind]?.invokeMethod("timeout", null)
        leave(service, kind, android.R.drawable.ic_media_pause, state.title,
            state.pausedText?.takeIf { it.isNotBlank() } ?: kind.defaultPausedText)
    }

    /** A notice that stays after the work, and opens the reader when tapped. */
    private fun leave(context: Context, kind: BackgroundWorkKind, icon: Int, title: String, text: String) {
        val open = context.packageManager.getLaunchIntentForPackage(context.packageName)
        val builder = builder(context, kind)
        builder
            .setSmallIcon(icon)
            .setContentTitle(title.ifEmpty { kind.defaultTitle })
            .setContentText(text)
            .setAutoCancel(true)
        if (open != null) {
            builder.setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE))
        }
        manager(context).notify(kind.pausedNotificationId, builder.build())
    }

    private const val WAKE_CAP_MS = 24L * 60 * 60 * 1000

    /**
     * Work that one screen does at a time, and that answers presses on [channel]: another screen neither starts it
     * again nor changes or ends its notice, and its presses go to the screen that does the work.
     */
    fun handleOwned(
        activity: Activity, kind: BackgroundWorkKind, channel: MethodChannel, call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val state = states.getValue(kind)
        if (state.running && !state.belongsTo(activity)) {
            if (call.method == "start") result.error("busy", "another screen does this work", null)
            else result.success(null)
            return
        }
        if (call.method == "start") channels[kind] = channel
        handle(activity, kind, call, result)
    }

    fun handle(activity: Activity, kind: BackgroundWorkKind, call: MethodCall, result: MethodChannel.Result) {
        val context = activity.applicationContext
        val state = states.getValue(kind)
        try {
            when (call.method) {
                "start" -> {
                    val title = call.argument<String>("title") ?: ""
                    call.argument<String>("channel")?.takeIf { it.isNotBlank() }?.let { channelNames[kind] = it }
                    call.argument<String>("stop")?.let { stopLabels[kind] = it }
                    if (kind.asksToNotify) askPermission(activity)
                    if (state.start(title, activity)) {
                        val intent = Intent(context, serviceClass(kind))
                            .putExtra(EXTRA_TITLE, title)
                            .putExtra(EXTRA_CHANNEL, channelNames.getValue(kind))
                        try {
                            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                                context.startForegroundService(intent)
                            } else {
                                context.startService(intent)
                            }
                        } catch (e: RuntimeException) {
                            // Android refused the service, so nothing runs that could be shown or stopped.
                            state.ended()
                            throw e
                        }
                    }
                    result.success(null)
                }
                "progress" -> {
                    if (state.accepts()) {
                        val received = call.argument<Number>("received")?.toLong() ?: 0L
                        val total = call.argument<Number>("total")?.toLong() ?: 0L
                        val text = call.argument<String>("text")
                        call.argument<String>("paused")?.let { state.pausedText = it }
                        manager(context).notify(
                            kind.notificationId,
                            notification(context, kind, state.title, received, total, text),
                        )
                    }
                    result.success(null)
                }
                "stop" -> {
                    if (state.stop()) context.stopService(Intent(context, serviceClass(kind)))
                    result.success(null)
                }
                "finished" -> {
                    val failed = call.argument<Boolean>("failed") == true
                    leave(context, kind,
                        if (failed) android.R.drawable.stat_notify_error else android.R.drawable.stat_sys_download_done,
                        call.argument<String>("title") ?: "", call.argument<String>("text") ?: "")
                    result.success(null)
                }
                "clear" -> {
                    manager(context).cancel(kind.pausedNotificationId)
                    result.success(null)
                }
                else -> result.notImplemented()
            }
        } catch (e: RuntimeException) {
            // The work goes on without its notification rather than failing for it.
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

    fun builder(context: Context, kind: BackgroundWorkKind): Notification.Builder =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            manager(context).createNotificationChannel(
                NotificationChannel(kind.channelId, channelNames.getValue(kind), NotificationManager.IMPORTANCE_LOW)
            )
            Notification.Builder(context, kind.channelId)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(context)
        }

    fun manager(context: Context): NotificationManager =
        context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

    private fun notification(
        context: Context,
        kind: BackgroundWorkKind,
        title: String,
        received: Long,
        total: Long,
        text: String?,
    ): Notification {
        if (kind == BackgroundWorkKind.READ) return ReadPlayback.notification(context)
        val percent = ModelDownloadNotice.percent(received, total)
        val builder = builder(context, kind)
        stopLabels[kind]?.let { label ->
            val press = Intent(context, serviceClass(kind)).setAction(ACTION_STOP)
            builder.addAction(
                Notification.Action.Builder(
                    null, label, PendingIntent.getService(context, 0, press, PendingIntent.FLAG_IMMUTABLE),
                ).build()
            )
        }
        return builder
            .setSmallIcon(
                if (kind.downloads) android.R.drawable.stat_sys_download
                else android.R.drawable.ic_media_play
            )
            .setContentTitle(title.ifEmpty { kind.defaultTitle })
            .setContentText(kind.figures(received, total, text))
            .setProgress(100, percent ?: 0, percent == null)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .build()
    }
}

/** The one service implementation; each kind of work is a subclass, so each has its own manifest entry and type. */
abstract class BackgroundWorkService internal constructor(private val kind: BackgroundWorkKind) : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == BackgroundWork.ACTION_STOP) {
            // The reader ends the work and then this service. With no work there is nothing to press.
            if (BackgroundWork.states.getValue(kind).running) BackgroundWork.channels[kind]?.invokeMethod("stop", null)
            else stopSelf()
            return START_NOT_STICKY
        }
        BackgroundWork.startForeground(this, kind, intent)
        // A killed process takes the work with it; the reader starts it again, so nothing restarts this.
        return START_NOT_STICKY
    }

    /** Android 15 ends dataSync and mediaProcessing services after six hours a day: an export pauses, a download ends. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        BackgroundWork.timedOut(this, kind)
        stopSelf()
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        BackgroundWork.states.getValue(kind).ended()
        stopSelf()
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        BackgroundWork.states.getValue(kind).destroyed()
        super.onDestroy()
    }
}

/** A model download in progress (#1283). */
class ModelDownloadService : BackgroundWorkService(BackgroundWorkKind.DOWNLOAD) {
    companion object {
        const val NAME = "ggtts/model_download"

        fun handle(activity: Activity, call: MethodCall, result: MethodChannel.Result) =
            BackgroundWork.handle(activity, BackgroundWorkKind.DOWNLOAD, call, result)
    }
}

/** Passages being rendered for later (#1545). */
class RenderQueueService : BackgroundWorkService(BackgroundWorkKind.QUEUE)

/** An update of the app itself being downloaded (#1499). */
class AppUpdateDownloadService : BackgroundWorkService(BackgroundWorkKind.UPDATE) {
    companion object {
        const val NAME = "ggtts/update_download"

        fun handle(activity: Activity, call: MethodCall, result: MethodChannel.Result) =
            BackgroundWork.handle(activity, BackgroundWorkKind.UPDATE, call, result)
    }
}

/** An audiobook export in progress (#1351). */
class AudiobookExportService : BackgroundWorkService(BackgroundWorkKind.EXPORT) {
    companion object {
        const val NAME = "ggtts/book_export"

        fun handle(activity: Activity, call: MethodCall, result: MethodChannel.Result) =
            BackgroundWork.handle(activity, BackgroundWorkKind.EXPORT, call, result)
    }
}
