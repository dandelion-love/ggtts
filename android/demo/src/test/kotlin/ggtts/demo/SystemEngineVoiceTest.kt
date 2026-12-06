// The demo's screen remembers a finished read's files as the system engine's voice (the seam between the demo and
// the shared system engine in :system).
package ggtts.demo

import ggtts.Ggtts
import ggtts.GgttsException
import ggtts.Pcm
import ggtts.system.*
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class SystemEngineVoiceTest {
    private class Engine : TtsEngine {
        override fun render(text: String, seed: Long): Pcm = error("streams")
        override fun renderStream(text: String, seed: Long, onPiece: (FloatArray, Int) -> Boolean): Boolean {
            for (i in 0 until 2) if (!onPiece(FloatArray(2400) { 0.5f }, 24000)) return false
            return true
        }
        override fun close() {}
    }

    private val qwen = LoadRequest("qwen3-tts", "/m/talker.gguf", "/m/codec.gguf", null, "hk_voice_343", 4)

    @Test
    fun theDemoRemembersTheFilesOfAFinishedRead() {
        val saved = mutableListOf<LoadRequest>()
        val view = object : DemoView {
            override fun setBusy(busy: Boolean) {}
            override fun showStatus(text: String) {}
            override fun showError(text: String) {}
        }
        val audio = object : AudioOut {
            override fun begin(rate: Int) {}
            override fun play(samples: FloatArray) {}
            override fun finish() {}
            override fun stop() {}
            override fun save(samples: FloatArray, rate: Int, engine: String) = "/x.wav"
        }
        val c = DemoController({ Engine() }, view, audio, { it.run() }, { it.run() }, onSpoke = { saved += it })
        c.speak(qwen, "今日天氣好好。", Ggtts.DEFAULT_SEED)
        assertEquals(listOf(qwen), saved)
        val failing = DemoController({ throw GgttsException(Ggtts.ERR_ENGINE, "no") }, view, audio, { it.run() },
            { it.run() }, onSpoke = { saved += it })
        failing.speak(qwen, "x", Ggtts.DEFAULT_SEED)
        assertFalse("a failed read is not remembered", saved.size > 1)
    }
}
