// The reading service's lifecycle and the shared engine, on the host JVM: the service always goes foreground before
// it is stopped (a read that fails fast must not crash the app), it stops when a read ends, the notification's Stop
// ends a read the way the screen's does, and the shared engine is never released while a read holds it.
package ggtts.demo

import ggtts.system.*
import ggtts.Ggtts
import ggtts.Pcm
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ReadingLifecycleTest {
    // ---- the service's start and stop

    private val events = mutableListOf<String>()
    private val gate = ForegroundGate(startService = { events += "start" }, stopService = { events += "stop" })
    private fun command(action: String? = null, stopRead: () -> Unit = { events += "stopRead" }) =
        gate.onCommand(action, stopRead, goForeground = { events += "foreground" }, control = { events += "control $it" })

    /** Plant: Pause or Play treated as a start. Neither may start the service or go foreground; each is a control. */
    @Test
    fun theNotificationsPauseAndPlayAreControlsNotStarts() {
        gate.readStarted()
        command()
        events.clear()
        command(ForegroundGate.ACTION_PAUSE)
        command(ForegroundGate.ACTION_PLAY)
        assertEquals(listOf("control ${ForegroundGate.ACTION_PAUSE}", "control ${ForegroundGate.ACTION_PLAY}"), events)
    }

    /** Plant: a stale Pause left running. One that reaches a service with no read stops it again, as a stale Stop does. */
    @Test
    fun aPauseThatReachesAServiceWithNoReadStopsItAgain() {
        command(ForegroundGate.ACTION_PAUSE)
        assertEquals(listOf("control ${ForegroundGate.ACTION_PAUSE}", "stop"), events)
    }

    @Test
    fun aReadThatFailsFastStopsTheServiceOnlyAfterItWentForeground() {
        gate.readStarted()
        gate.readEnded() // before Android ran onStartCommand
        assertEquals("not stopped yet: Android would crash the app", listOf("start"), events)
        command()
        assertEquals(listOf("start", "foreground", "stop"), events)
    }

    @Test
    fun theServiceStopsWhenTheReadEnds() {
        gate.readStarted()
        command()
        gate.readEnded()
        assertEquals(listOf("start", "foreground", "stop"), events)
        gate.onDestroy()
        gate.readStarted()
        command()
        assertEquals("a second read starts it again", listOf("start", "foreground", "stop", "start", "foreground"), events)
    }

    @Test
    fun aSecondStartWhileStartingIsNotAnotherService() {
        gate.readStarted()
        gate.readEnded()
        gate.readStarted()
        command()
        assertEquals("one start, foreground, and it stays: a read runs", listOf("start", "foreground"), events)
    }

    @Test
    fun aStopThatReachesAServiceWithNoReadStopsItAgain() {
        command(ForegroundGate.ACTION_STOP)
        assertEquals("the read is asked to stop, and the service it started goes", listOf("stopRead", "stop"), events)
    }

    @Test
    fun theNotificationsStopEndsTheReadAsTheScreensDoes() {
        val statuses = mutableListOf<String>()
        val view = object : DemoView {
            override fun setBusy(busy: Boolean) {}
            override fun showStatus(text: String) { statuses += text }
            override fun showError(text: String) { statuses += "error: $text" }
        }
        val queued = mutableListOf<Runnable>()
        val c = DemoController(TtsBinding { Engine() }, view, Audio(), { queued += it }, { it.run() })
        gate.readStarted()
        command()
        c.speak(qwen, "今日天氣好好。", Ggtts.DEFAULT_SEED)
        command(ForegroundGate.ACTION_STOP, stopRead = { c.stop() })
        queued.single().run()
        assertEquals("Stopped after 0 chunk(s).", statuses.last())
        assertEquals("the Stop command never goes foreground again", 1, events.count { it == "foreground" })
    }

    // ---- the shared engine

    private val qwen = LoadRequest("qwen3-tts", "/m/talker.gguf", "/m/codec.gguf", null, "hk_voice_343", 4)
    private val loads = mutableListOf<LoadRequest>()
    private val engines = mutableListOf<Engine>()

    private inner class Engine(val during: () -> Unit = {}) : TtsEngine {
        var closed = false
        override fun render(text: String, seed: Long): Pcm = error("streams")
        override fun renderStream(text: String, seed: Long, onPiece: (FloatArray, Int) -> Boolean): Boolean {
            check(!closed) { "rendered on a closed engine" }
            during()
            check(!closed) { "closed during its own read" }
            return onPiece(FloatArray(100), 24000)
        }
        override fun close() { closed = true }
    }

    private class Audio : AudioOut {
        override fun begin(rate: Int) {}
        override fun play(samples: FloatArray) {}
        override fun finish() {}
        override fun stop() {}
        override fun save(samples: FloatArray, rate: Int, engine: String) = "/x.wav"
    }

    @Test
    fun releaseRefusesWhileAReadHoldsTheEngine() {
        val cache = EngineCache(TtsBinding { r -> loads += r; Engine().also { engines += it } })
        cache.acquire(qwen)
        assertFalse("a read holds it: refused", cache.release())
        assertFalse("and nothing closed", engines.single().closed)
        assertTrue(cache.holds(qwen))
        cache.done()
        assertTrue("idle: released", cache.release())
        assertTrue(engines.single().closed)
    }

    @Test
    fun aTrimDuringAReadDoesNotEvenTryToRelease() {
        // The trim's own busy check, apart from release()'s guard: during a read it must not call release() at all,
        // which the cache would log as a refusal.
        val log = mutableListOf<String>()
        val cache = EngineCache(TtsBinding { r -> loads += r; Engine().also { engines += it } }) { log += it }
        cache.acquire(qwen)
        assertFalse(TrimPolicy.trim(TrimPolicy.RUNNING_CRITICAL, false, cache))
        assertFalse("not tried: $log", log.any { it.startsWith("release refused") })
        assertFalse(engines.single().closed)
    }
}
