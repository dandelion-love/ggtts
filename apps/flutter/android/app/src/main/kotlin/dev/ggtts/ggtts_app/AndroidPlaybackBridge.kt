package dev.ggtts.ggtts_app

import android.content.Context
import android.content.pm.ApplicationInfo
import android.media.AudioManager
import android.util.Log
import androidx.annotation.Keep

/** Synchronous JNI facade; all failures are fail-closed, never confirmation. */
@Keep
internal object AndroidPlaybackBridge {
    @Volatile private var coordinator: PlaybackCoordinator? = null

    @JvmStatic @Synchronized fun configure(context: Context) {
        if (coordinator != null) return
        val audio = context.applicationContext.getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val focus = object : PlaybackFocus {
            private var listener: AudioManager.OnAudioFocusChangeListener? = null
            override fun acquire(onLoss: (Boolean) -> Unit): Boolean {
                val l = AudioManager.OnAudioFocusChangeListener {
                    if (it != AudioManager.AUDIOFOCUS_GAIN) {
                        onLoss(
                            it == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT ||
                                it == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK,
                        )
                    }
                }
                @Suppress("DEPRECATION")
                val result = audio.requestAudioFocus(l, AudioManager.STREAM_MUSIC, AudioManager.AUDIOFOCUS_GAIN)
                if (result == AudioManager.AUDIOFOCUS_REQUEST_GRANTED) listener = l
                return result == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
            }
            override fun release() {
                val l = listener
                listener = null
                if (l != null) {
                    @Suppress("DEPRECATION")
                    audio.abandonAudioFocus(l)
                }
            }
        }
        val debuggable = context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0
        val trace: (String) -> Unit = { event ->
            if (debuggable) Log.d("ggtts-audio", event)
        }
        // Recovery is part of presentation tracking, not debug logging. A
        // route transition remains untrusted until the fenced timestamp checks
        // in PlaybackCoordinator establish a new position.
        coordinator = PlaybackCoordinator(focus, trace, true) { rate, onRoute ->
            AndroidPcmSink(rate, onRoute, trace, true)
        }
    }

    @JvmStatic fun interruptActive() { coordinator?.interruptActive() }
    @JvmStatic fun reserve(): Long = coordinator?.reserve() ?: 0
    @JvmStatic fun init(id: Long, rate: Int): Int = coordinator?.init(id, rate) ?: -1
    @JvmStatic fun push(id: Long, samples: FloatArray): Int = coordinator?.push(id, samples) ?: -3
    @JvmStatic fun outputTiming(id: Long): LongArray = coordinator?.outputTiming(id) ?: longArrayOf()
    @JvmStatic fun adaptiveProgress(id: Long): LongArray = coordinator?.adaptiveProgress(id) ?: longArrayOf(-1, 0, 0, 0, 0)
    @JvmStatic fun submitted(id: Long): Long = coordinator?.submitted(id) ?: -1
    @JvmStatic fun head(id: Long): Long = coordinator?.head(id) ?: -1
    @JvmStatic fun status(id: Long): Int = coordinator?.status(id) ?: -1
    @JvmStatic fun reason(id: Long): Int = coordinator?.reason(id) ?: -1
    @JvmStatic fun trackingValid(id: Long): Int = coordinator?.trackingValid(id) ?: -1
    @JvmStatic fun recoveryGeneration(id: Long): Long = coordinator?.recoveryGeneration(id) ?: -1
    @JvmStatic fun recoveryFence(id: Long): Long = coordinator?.recoveryFence(id) ?: -1
    @JvmStatic fun recoveryFrame(id: Long): Long = coordinator?.recoveryFrame(id) ?: -1
    @JvmStatic fun recoverySubmitted(id: Long): Long = coordinator?.recoverySubmitted(id) ?: -1
    @JvmStatic fun flush(id: Long): Long = coordinator?.flush(id) ?: -1
    @JvmStatic fun takeProducer(id: Long): Long = coordinator?.takeProducer(id) ?: -1
    @JvmStatic fun startFrames(id: Long): Long = coordinator?.startFrames(id) ?: -1
    @JvmStatic fun lastHead(id: Long): Long = coordinator?.lastHead(id) ?: -1
    @JvmStatic fun pushAs(id: Long, producer: Long, samples: FloatArray): Int =
        coordinator?.push(id, samples, producer) ?: -3
    @JvmStatic fun pause(id: Long): Int = coordinator?.pause(id) ?: -1
    @JvmStatic fun resume(id: Long): Int = coordinator?.resume(id) ?: -1
    @JvmStatic fun stop(id: Long): Int = coordinator?.stop(id) ?: -1
    @JvmStatic fun release(id: Long): Int = coordinator?.release(id) ?: -1
}
