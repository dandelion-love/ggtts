package ggtts.sample

import ggtts.Ggtts
import java.io.File

/** All this app asks of ggtts: load a model, speak with it, release it. Every call blocks, so use a worker thread. */
class Speaker : AutoCloseable {
    private var engine: Ggtts? = null

    /** Load Qwen3-TTS from its two files. A file ggtts cannot use throws GgttsException, whose message says why. */
    fun load(model: File, codec: File) {
        close() // Two models at once may not fit in memory.
        engine = Ggtts.load("qwen3-tts", model = model.path, codec = codec.path)
    }

    /** Speak [text] and return once it has played: true if it reached the end, false if [reading] was stopped. */
    fun speak(text: String, reading: Reading): Boolean {
        val tts = checkNotNull(engine) { "load a model first" }
        try {
            // ggtts calls back on this thread with each piece as soon as it is ready. True asks for the next one, and
            // false ends the read. An options document, even an empty one, gives pieces at an even listening volume.
            val finished = tts.renderStream(text, options = "{}") { samples, sampleRate ->
                reading.play(samples, sampleRate)
            }
            return finished && reading.finish()
        } finally {
            reading.stop()
        }
    }

    override fun close() {
        engine?.close()
        engine = null
    }
}
