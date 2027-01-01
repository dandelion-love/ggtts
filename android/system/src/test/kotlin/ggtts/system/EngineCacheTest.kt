// One loaded engine for an app's reads and the system engine: kept between reads, replaced when the request changes,
// and never closed or lent to a second caller while one is reading with it.
package ggtts.system

import ggtts.Pcm
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class EngineCacheTest {
    private class Engine : TtsEngine {
        var closed = false
        override fun render(text: String, seed: Long): Pcm = error("streams")
        override fun renderStream(text: String, seed: Long, onPiece: (FloatArray, Int) -> Boolean): Boolean = true
        override fun close() { closed = true }
    }

    private val engines = mutableListOf<Engine>()
    private val cache = EngineCache(TtsBinding { Engine().also { engines += it } })
    private val qwen = LoadRequest("qwen3-tts", "/m/talker.gguf", "/m/codec.gguf", null, "hk_voice_343", 4)

    private fun read(request: LoadRequest): TtsEngine = cache.acquire(request).also { cache.done() }

    @Test
    fun theEngineIsKeptBetweenReads() {
        assertSame(read(qwen), read(qwen))
        assertEquals(1, engines.size)
        assertTrue(cache.holds(qwen))
    }

    @Test
    fun anotherRequestReplacesTheEngineAndClosesIt() {
        read(qwen)
        read(qwen.withThreads(8))
        assertEquals(2, engines.size)
        assertTrue(engines[0].closed)
        assertFalse(engines[1].closed)
    }

    @Test
    fun anotherLanguageIsAnotherEngine() {
        read(qwen.with(LoadRequest.LOAD, "language", "yue"))
        read(qwen.with(LoadRequest.LOAD, "language", "cmn"))
        assertTrue("the Cantonese engine is not kept for Mandarin", engines[0].closed)
    }

    @Test
    fun anEngineInUseIsNeitherLentNorClosed() {
        cache.acquire(qwen)
        assertThrows(EngineInUse::class.java) { cache.acquire(qwen) }
        assertFalse("a read is running: the engine stays", cache.release())
        assertFalse(engines.single().closed)
        cache.done()
        assertTrue("idle: release closes it", cache.release())
        assertTrue(engines.single().closed)
        assertFalse(cache.holds(qwen))
    }

    @Test
    fun aFailedLoadLeavesTheCacheFree() {
        var fail = true
        val flaky = EngineCache(TtsBinding { if (fail) error("no such file") else Engine() })
        assertThrows(IllegalStateException::class.java) { flaky.acquire(qwen) }
        fail = false
        flaky.acquire(qwen)
        assertTrue(flaky.busy)
    }
}
