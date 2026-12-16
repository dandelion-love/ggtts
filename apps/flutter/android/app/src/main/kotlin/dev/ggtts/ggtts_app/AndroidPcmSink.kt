package dev.ggtts.ggtts_app

import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRouting
import android.media.AudioTimestamp
import android.os.Handler
import android.os.Looper
import android.media.AudioTrack

/**
 * AudioTrack adapter for Flutter playback.
 * Route checks sample the active route only when queried: they do not detect
 * transient reroutes between calls, focus loss or prove acoustic output.
 */
internal class AndroidPcmSink(
    rate: Int,
    onRouteChange: () -> Unit = {},
    private val trace: (String) -> Unit = {},
    private val enableRecovery: Boolean = false,
) : ControlledPcmSink {
    private val track: AudioTrack
    private val routeBaseline = RouteBaseline()
    private val routeListener: AudioRouting.OnRoutingChangedListener

    init {
        val minimum = AudioTrack.getMinBufferSize(rate, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_FLOAT)
        require(minimum > 0)
        @Suppress("DEPRECATION")
        track = AudioTrack(
            AudioManager.STREAM_MUSIC, rate, AudioFormat.CHANNEL_OUT_MONO,
            AudioFormat.ENCODING_PCM_FLOAT, minimum.coerceAtLeast(8192), AudioTrack.MODE_STREAM
        )
        if (track.state != AudioTrack.STATE_INITIALIZED) {
            track.release()
            error("AudioTrack initialization failed")
        }
        routeListener = AudioRouting.OnRoutingChangedListener {
            val previous = routeBaseline.routeId()
            val current = track.routedDevice?.id
            val initial = routeBaseline.initialEvent(current)
            trace("route event: previous=$previous current=$current initial=$initial")
            if (!initial) onRouteChange()
        }
        track.addOnRoutingChangedListener(routeListener, Handler(Looper.getMainLooper()))
    }

    override fun play() { track.play() }
    override fun pause() { track.pause() }
    override fun presentationValid(): Boolean = routeBaseline.trackingValid()
    override fun routeRevision(): Long = routeBaseline.revision()
    override fun routeReady(): Boolean = routeBaseline.routeId() != null
    override fun write(samples: FloatArray, offset: Int, count: Int): Int {
        if (!routeBaseline.beginWrite()) return 0
        return track.write(samples, offset, count, AudioTrack.WRITE_NON_BLOCKING)
    }

    override fun head(): Long {
        val current = track.routedDevice?.id
        // A route is unavailable before play. Callers cannot accept a later
        // route change as proof that earlier frames reached the same device.
        if (track.playState == AudioTrack.PLAYSTATE_PLAYING && routeBaseline.trackingValid()) {
            val baseline = routeBaseline.routeId()
            if (baseline == null) {
                check(track.playbackHeadPosition == 0)
                return 0
            }
            check(current == baseline)
        }
        return track.playbackHeadPosition.toLong() and 0xffffffffL
    }

    override fun diagnosticHead(): Long? {
        val baseline = routeBaseline.routeId() ?: return null
        if (track.routedDevice?.id != baseline) return null
        return track.playbackHeadPosition.toLong() and 0xffffffffL
    }

    override fun adaptiveObservation(): LongArray = routeBaseline.adaptiveObservation()

    override fun adaptiveHead(): Long {
        if (track.playState == AudioTrack.PLAYSTATE_PLAYING) {
            val baseline = routeBaseline.routeId()
            check(baseline != null && track.routedDevice?.id == baseline)
        }
        return track.playbackHeadPosition.toLong() and 0xffffffffL
    }

    override fun recoveryRoute(): Int? = if (enableRecovery) track.routedDevice?.id else null

    override fun recoveryProbe(): RecoveryProbe? {
        if (!enableRecovery) return null
        return runCatching {
            val route = track.routedDevice?.id ?: return null
            val stamp = AudioTimestamp()
            if (!track.getTimestamp(stamp)) return null
            // AudioTrack guarantees only the low 32 bits of AudioTimestamp's
            // frame position. Sessions are bounded below one wrap.
            RecoveryProbe(route, audioTrackTimestampFrame(stamp.framePosition), stamp.nanoTime, System.nanoTime())
        }.getOrNull()
    }

    override fun flush() { track.flush() }
    override fun release() { track.removeOnRoutingChangedListener(routeListener); track.release() }
}

internal fun audioTrackTimestampFrame(frame: Long): Long = frame and 0xffffffffL
