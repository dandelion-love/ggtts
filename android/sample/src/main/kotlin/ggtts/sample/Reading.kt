package ggtts.sample

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import java.io.IOException
import java.util.concurrent.LinkedBlockingQueue

/**
 * The sound of one read. Pieces go into a queue that a second thread plays, because ggtts makes no speech while its
 * callback runs: playing there would hold up the next piece. Make a new one for each read.
 */
class Reading {
    private val pieces = LinkedBlockingQueue<FloatArray>()
    private val end = FloatArray(0)
    private var track: AudioTrack? = null
    private var player: Thread? = null
    @Volatile private var stopped = false
    @Volatile private var error: Int? = null

    /** Queue one piece. False once stopped, which is also what ggtts's callback returns to end the read. */
    @Synchronized
    fun play(samples: FloatArray, sampleRate: Int): Boolean {
        failIfRefused()
        if (stopped) return false
        if (player == null) {
            val opened = open(sampleRate).also { track = it }
            player = Thread({ run(opened) }, "ggtts-player").also { it.start() }
        }
        pieces.put(samples)
        return true
    }

    /** Wait until every piece has played. False if the read was stopped first. */
    fun finish(): Boolean {
        pieces.put(end)
        synchronized(this) { player }?.join()
        failIfRefused()
        return !stopped
    }

    /** Fall silent now. ggtts itself ends at its next piece. Safe from any thread, and more than once. */
    @Synchronized
    fun stop() {
        stopped = true
        track?.run {
            pause() // Ends a write the player is waiting in.
            flush()
        }
        pieces.clear()
        pieces.put(end)
    }

    private fun run(track: AudioTrack) {
        try {
            while (true) {
                val piece = pieces.take()
                if (piece === end) break
                write(track, piece)
            }
            // Android may hold back a last sound shorter than its buffer. A buffer of silence pushes it out, and once
            // that is written, the speech before it has left the buffer.
            write(track, FloatArray(track.bufferSizeInFrames + track.sampleRate / 5))
        } finally {
            synchronized(this) {
                this.track = null
                track.release()
            }
        }
    }

    private fun write(track: AudioTrack, samples: FloatArray) {
        var at = 0
        while (at < samples.size && !stopped && error == null) {
            val written = track.write(samples, at, samples.size - at, AudioTrack.WRITE_BLOCKING)
            if (written < 0) error = written else at += written
        }
    }

    private fun failIfRefused() {
        error?.let { throw IOException("the phone refused the sound (AudioTrack error $it)") }
    }

    private fun open(sampleRate: Int): AudioTrack {
        val format = AudioFormat.Builder()
            .setEncoding(AudioFormat.ENCODING_PCM_FLOAT)
            .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
            .setSampleRate(sampleRate)
            .build()
        val least = AudioTrack.getMinBufferSize(sampleRate, format.channelMask, format.encoding)
        val halfSecond = sampleRate / 2 * Float.SIZE_BYTES
        return AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                    .build(),
            )
            .setAudioFormat(format)
            .setBufferSizeInBytes(maxOf(least, halfSecond))
            .build()
            .apply { play() }
    }
}
