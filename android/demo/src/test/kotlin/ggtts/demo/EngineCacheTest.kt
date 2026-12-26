// One loaded engine for the screen, kept between reads, and given back only when Android asks
// for memory while nothing is being read.
package ggtts.demo

import ggtts.system.*
import ggtts.Ggtts
import ggtts.Pcm
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class EngineCacheTest {
    private class Engine : TtsEngine {
        var closed = false
        override fun render(text: String, seed: Long): Pcm = error("streams")
        override fun renderStream(text: String, seed: Long, onPiece: (FloatArray, Int) -> Boolean): Boolean =
            onPiece(FloatArray(100), 24000)
        override fun close() { closed = true }
    }

    private val engines = mutableListOf<Engine>()
    private val loads = mutableListOf<LoadRequest>()
    private val binding = TtsBinding { r -> loads += r; Engine().also { engines += it } }
    private val qwen = LoadRequest("qwen3-tts", "/m/talker.gguf", "/m/codec.gguf", null, "hk_voice_343", 4)

    private val view = object : DemoView {
        override fun setBusy(busy: Boolean) {}
        override fun showStatus(text: String) {}
        override fun showError(text: String) {}
    }
    private val audio = object : AudioOut {
        override fun begin(rate: Int) {}
        override fun play(samples: FloatArray) {}
        override fun finish() {}
        override fun stop() {}
        override fun save(samples: FloatArray, rate: Int, engine: String) = "/x.wav"
    }
    @Test
    fun anotherEngineReplacesTheFirstAndClosesIt() {
        val cache = EngineCache(binding)
        val screen = DemoController(binding, view, audio, { it.run() }, { it.run() }, cache = cache)
        screen.speak(qwen, "今日天氣好好。", Ggtts.DEFAULT_SEED)
        assertEquals(1, loads.size)
        screen.speak(qwen.withThreads(8), "x", Ggtts.DEFAULT_SEED)
        assertEquals(2, loads.size)
        assertTrue(engines[0].closed)
        assertFalse(engines[1].closed)
    }

    @Test
    fun anotherLanguageIsAnotherEngine() {
        val cache = EngineCache(binding)
        val screen = DemoController(binding, view, audio, { it.run() }, { it.run() }, cache = cache)
        val cantonese = qwen.with(LoadRequest.LOAD, "language", "yue")
        screen.speak(cantonese, "今日天氣好好。", Ggtts.DEFAULT_SEED)
        screen.speak(cantonese, "今日天氣好好。", Ggtts.DEFAULT_SEED)
        assertEquals(1, loads.size)
        screen.speak(qwen.with(LoadRequest.LOAD, "language", "cmn"), "今日天氣好好。", Ggtts.DEFAULT_SEED)
        assertEquals(2, loads.size)
        assertTrue("the Cantonese engine is not kept for Mandarin", engines[0].closed)
    }

    @Test
    fun theEngineIsKeptBetweenReads() {
        val cache = EngineCache(binding)
        val c = DemoController(binding, view, audio, { it.run() }, { it.run() }, cache = cache)
        c.speak(qwen, "One.", Ggtts.DEFAULT_SEED)
        c.speak(qwen, "Two.", Ggtts.DEFAULT_SEED)
        assertEquals(1, loads.size)
        assertTrue(cache.holds(qwen))
    }

    @Test
    fun closeWhileReadingKeepsTheEngine() {
        val cache = EngineCache(binding)
        val queued = mutableListOf<Runnable>()
        val c = DemoController(binding, view, audio, { queued += it }, { it.run() }, cache = cache)
        cache.acquire(qwen)
        cache.done()
        c.speak(qwen, "Hello.", Ggtts.DEFAULT_SEED)
        c.close()
        assertTrue("a read is running: the engine stays", cache.holds(qwen))
        queued.single().run()
        c.close()
        assertFalse("idle: close releases it", cache.holds(qwen))
    }

    @Test
    fun memoryIsGivenBackOnlyWhenIdleAndAskedHardEnough() {
        assertFalse("never during a read", TrimPolicy.shouldRelease(TrimPolicy.RUNNING_CRITICAL, busy = true))
        assertFalse(TrimPolicy.shouldRelease(80, busy = true))
        assertTrue(TrimPolicy.shouldRelease(TrimPolicy.RUNNING_CRITICAL, busy = false))
        assertTrue("the app went to the background", TrimPolicy.shouldRelease(TrimPolicy.BACKGROUND, busy = false))
        assertFalse("moderate pressure while in use keeps it", TrimPolicy.shouldRelease(5, busy = false))
        assertFalse("the screen was hidden: a read may follow", TrimPolicy.shouldRelease(20, busy = false))
    }
}
