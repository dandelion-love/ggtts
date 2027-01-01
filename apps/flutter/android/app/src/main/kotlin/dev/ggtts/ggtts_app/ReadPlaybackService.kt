// A read that plays on after the listener leaves the reader (#1516): a foreground service of type mediaPlayback, with a
// media notification and a media session, so the lock screen and a headset control the read too.
//
// The service only keeps the process and the CPU going and carries the controls. The read itself stays where it was,
// in the screen's Flutter engine: each press goes to the reader on ggtts/read_playback ("play", "pause", "stop"), and
// the reader answers with the phase to show. So a read has one owner and one state, on the screen and off it.
//
// The channel takes:
// - start {title, text, phase, pausable, channel, pause, resume, stop}: the service, for the read that now begins. The
//   words come from the reader, in its display language.
// - phase {text, phase, pausable}: what the notification and the session say now.
// - alone {on}: this screen makes sound that has no service, a benchmark or a voice preview, or has done with it.
// - stop: the read has ended, however it ended. The service and its notification go.
package dev.ggtts.ggtts_app

import android.app.Activity
import android.app.Notification
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.drawable.Icon
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.Bundle
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel

/** Where a read is, as its notification shows it. */
internal enum class ReadPhase {
    PREPARING, PLAYING, PAUSED;

    companion object {
        fun of(name: String?): ReadPhase = entries.find { it.name.equals(name, ignoreCase = true) } ?: PREPARING
    }
}

/** What a listener can ask for outside the reader. */
internal enum class ReadCommand(val method: String) {
    PLAY("play"), PAUSE("pause"), STOP("stop");

    val action: String get() = "dev.ggtts.ggtts_app.read.$method"

    companion object {
        fun of(action: String?): ReadCommand? = entries.find { it.action == action }
    }
}

/** One read's notice, apart from Android so it can be tested. */
internal data class ReadNotice(
    val title: String = "",
    val text: String = "",
    val phase: ReadPhase = ReadPhase.PREPARING,
    /** False for audio the reader can only stop. */
    val pausable: Boolean = true,
    val pauseLabel: String = "Pause",
    val resumeLabel: String = "Resume",
    val stopLabel: String = "Stop",
) {
    /** The buttons, in order. Before the first sound there is nothing to pause. */
    val commands: List<ReadCommand>
        get() = when {
            !pausable || phase == ReadPhase.PREPARING -> listOf(ReadCommand.STOP)
            phase == ReadPhase.PAUSED -> listOf(ReadCommand.PLAY, ReadCommand.STOP)
            else -> listOf(ReadCommand.PAUSE, ReadCommand.STOP)
        }

    fun label(command: ReadCommand): String = when (command) {
        ReadCommand.PLAY -> resumeLabel
        ReadCommand.PAUSE -> pauseLabel
        ReadCommand.STOP -> stopLabel
    }

    /** A press that makes no sense now, such as a headset's Pause before the first sound, is dropped. */
    fun resolve(command: ReadCommand): ReadCommand? = command.takeIf { it in commands }

    /** What unplugged headphones mean: silence. Where the read cannot pause, it stops, before it comes from the speaker. */
    fun quiet(): ReadCommand? = when {
        phase == ReadPhase.PAUSED -> null
        ReadCommand.PAUSE in commands -> ReadCommand.PAUSE
        else -> ReadCommand.STOP
    }

    /** What the media session tells Android can be done. */
    val sessionActions: Long
        get() = PlaybackState.ACTION_STOP or if (commands.size == 1) 0L else
            PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE

    val sessionState: Int
        get() = when (phase) {
            ReadPhase.PREPARING -> PlaybackState.STATE_BUFFERING
            ReadPhase.PLAYING -> PlaybackState.STATE_PLAYING
            ReadPhase.PAUSED -> PlaybackState.STATE_PAUSED
        }

    /** A paused read needs no CPU: the phone may sleep until the listener goes on. */
    val needsCpu: Boolean get() = phase != ReadPhase.PAUSED
}

/** The one read that can play at a time, its media session while the service runs, and the reader it belongs to. */
internal object ReadPlayback {
    private val kind = BackgroundWorkKind.READ
    private val state get() = BackgroundWork.states.getValue(kind)

    var notice = ReadNotice()
        private set
    private var session: MediaSession? = null
    private var reader: MethodChannel? = null

    /** A read is playing, or about to, that goes on when [screen] is left. */
    fun playsOn(screen: Any): Boolean = state.belongsTo(screen)

    /** Some screen's read is playing on. */
    val active: Boolean get() = state.running

    /** Screens whose sound has no service: a benchmark, a voice preview, or a read while another screen's has it. */
    private val uncovered = java.util.Collections.newSetFromMap(java.util.WeakHashMap<Any, Boolean>())

    /** Leaving [screen] must silence the output: nothing outside the app could stop what it plays. */
    fun silencesOnLeaving(screen: Any): Boolean = screen in uncovered || (!active && uncovered.isEmpty())

    /** [screen] makes sound that has no service, and that ends when it is left, or has done with it. */
    fun alone(screen: Any, on: Boolean) {
        if (on) uncovered += screen else uncovered -= screen
    }

    /** [screen] is gone for good. */
    fun gone(screen: Any) = alone(screen, false)

    /** Notes whether [screen]'s read has the service. Answers false where another screen's read has it. */
    fun admits(screen: Any, method: String): Boolean {
        val taken = state.running && !state.belongsTo(screen)
        if (method == "start" && taken) uncovered += screen
        if (method == "stop" || !taken) uncovered -= screen
        return !taken
    }

    fun handle(activity: Activity, channel: MethodChannel, call: MethodCall, result: MethodChannel.Result) {
        if (call.method == "alone") {
            alone(activity, call.argument<Boolean>("on") == true)
            result.success(null)
            return
        }
        // A second screen, opened by text shared from another app, neither takes over nor ends the first one's read.
        if (!admits(activity, call.method)) {
            if (call.method == "start") result.error("busy", "another screen is reading", null) else result.success(null)
            return
        }
        when (call.method) {
            "start" -> {
                val running = state.running
                notice = ReadNotice(
                    title = call.argument<String>("title") ?: "",
                    text = call.argument<String>("text") ?: "",
                    phase = ReadPhase.of(call.argument<String>("phase")),
                    pausable = call.argument<Boolean>("pausable") != false,
                    pauseLabel = call.argument<String>("pause") ?: "Pause",
                    resumeLabel = call.argument<String>("resume") ?: "Resume",
                    stopLabel = call.argument<String>("stop") ?: "Stop",
                )
                reader = channel
                BackgroundWork.handle(activity, kind, call, result)
                if (running) show(activity.applicationContext)
            }
            "phase" -> {
                if (state.accepts()) {
                    notice = notice.copy(
                        text = call.argument<String>("text") ?: notice.text,
                        phase = ReadPhase.of(call.argument<String>("phase")),
                        pausable = call.argument<Boolean>("pausable") ?: notice.pausable,
                    )
                    show(activity.applicationContext)
                }
                result.success(null)
            }
            "stop" -> BackgroundWork.handle(activity, kind, call, result)
            else -> result.notImplemented()
        }
    }

    /** Headphones were unplugged. */
    fun unplugged() {
        notice.quiet()?.let(::send)
    }

    /** A press on the notification, the lock screen or a headset: the reader does it, as its own button would. */
    fun send(command: ReadCommand) {
        if (!state.running) return
        val method = notice.resolve(command)?.method ?: return
        reader?.invokeMethod(method, null)
    }

    fun open(context: Context) {
        session?.release()
        session = MediaSession(context, "ggtts-read").apply {
            setCallback(object : MediaSession.Callback() {
                override fun onPlay() = send(ReadCommand.PLAY)
                override fun onPause() = send(ReadCommand.PAUSE)
                override fun onStop() = send(ReadCommand.STOP)
                override fun onCustomAction(action: String, extras: Bundle?) {
                    ReadCommand.of(action)?.let(::send)
                }
            })
            isActive = true
        }
        describe()
    }

    fun close() {
        session?.release()
        session = null
        if (!state.running) reader = null
    }

    /** Without a session the service has not begun yet; it shows the latest notice when it does. */
    private fun show(context: Context) {
        state.keepAwake(notice.needsCpu)
        if (session == null) return
        describe()
        BackgroundWork.manager(context).notify(kind.notificationId, notification(context))
    }

    private fun describe() {
        val session = session ?: return
        val speed = if (notice.phase == ReadPhase.PLAYING) 1f else 0f
        session.setMetadata(
            MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, notice.title)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, notice.text)
                .build()
        )
        session.setPlaybackState(
            PlaybackState.Builder()
                .setActions(notice.sessionActions)
                .setState(notice.sessionState, PlaybackState.PLAYBACK_POSITION_UNKNOWN, speed)
                // From Android 13 the system draws its buttons from the session and has none of its own for Stop.
                .addCustomAction(ReadCommand.STOP.action, notice.stopLabel, icon(ReadCommand.STOP))
                .build()
        )
    }

    private fun icon(command: ReadCommand): Int = when (command) {
        ReadCommand.PLAY -> android.R.drawable.ic_media_play
        ReadCommand.PAUSE -> android.R.drawable.ic_media_pause
        ReadCommand.STOP -> android.R.drawable.ic_menu_close_clear_cancel
    }

    fun notification(context: Context): Notification {
        val notice = notice
        val builder = BackgroundWork.builder(context, kind)
        builder
            .setSmallIcon(if (notice.phase == ReadPhase.PAUSED) android.R.drawable.ic_media_pause else android.R.drawable.ic_media_play)
            .setContentTitle(notice.title)
            .setContentText(notice.text)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setShowWhen(false)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
        context.packageManager.getLaunchIntentForPackage(context.packageName)?.let { open ->
            builder.setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE))
        }
        for (command in notice.commands) {
            val press = Intent(context, ReadPlaybackService::class.java).setAction(command.action)
            builder.addAction(
                Notification.Action.Builder(
                    Icon.createWithResource(context, icon(command)),
                    notice.label(command),
                    PendingIntent.getService(context, command.ordinal, press, PendingIntent.FLAG_IMMUTABLE),
                ).build()
            )
        }
        val style = Notification.MediaStyle().setShowActionsInCompactView(*notice.commands.indices.toList().toIntArray())
        session?.let { style.setMediaSession(it.sessionToken) }
        return builder.setStyle(style).build()
    }
}

/** A read playing on (#1516). */
class ReadPlaybackService : BackgroundWorkService(BackgroundWorkKind.READ) {
    /** Headphones unplugged: the read does not go on through the speaker. */
    private val noisy = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = ReadPlayback.unplugged()
    }

    override fun onCreate() {
        super.onCreate()
        ReadPlayback.open(this)
        val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            registerReceiver(noisy, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            registerReceiver(noisy, filter)
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val command = ReadCommand.of(intent?.action) ?: return super.onStartCommand(intent, flags, startId)
        // A button on the notification. Nothing starts the service this way: with no read there is nothing to press.
        if (ReadPlayback.active) ReadPlayback.send(command) else stopSelf()
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        unregisterReceiver(noisy)
        super.onDestroy()
        ReadPlayback.close()
    }

    companion object {
        const val NAME = "ggtts/read_playback"
    }
}
