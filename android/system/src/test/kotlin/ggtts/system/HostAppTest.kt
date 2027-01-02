// What a host app with an engine of its own needs from the system engine, on the host JVM: the read gate between the
// app's reads and the system engine's, the voice the app publishes, and a model file that cannot be opened.
package ggtts.system

import ggtts.Pcm
import java.io.FileNotFoundException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class HostAppTest {
    private class MapKv : KeyValue {
        val m = mutableMapOf<String, String>()
        override fun get(key: String) = m[key]
        override fun put(key: String, value: String) { m[key] = value }
    }

    private class Out : SynthesisOut {
        override val maxBytes = 4096
        val events = mutableListOf<String>()
        override fun start(sampleRate: Int) { events += "start" }
        override fun audio(pcm16: ByteArray, offset: Int, length: Int) {
            if (events.lastOrNull() != "audio") events += "audio"
        }
        override fun done() { events += "done" }
        override fun error(code: Int) { events += "error $code" }
    }

    private class Engine(val during: () -> Unit = {}) : TtsEngine {
        override fun render(text: String, seed: Long): Pcm = error("streams")
        override fun renderStream(text: String, seed: Long, onPiece: (FloatArray, Int) -> Boolean): Boolean {
            during()
            return onPiece(FloatArray(240), 24000)
        }
        override fun close() {}
    }

    private val voices = VoiceStore(MapKv()).also {
        it.save(LoadRequest("qwen3-tts", "content://tree/talker.gguf", "content://tree/codec.gguf", null, null, 4))
    }

    @Test
    fun theGateLetsOneSideReadAtATime() {
        val g = ReadGate()
        assertTrue(g.enterApp())
        assertFalse("the system engine waits for the app's read", g.enterSystem())
        assertTrue("a restarted chapter overlaps the read it follows", g.enterApp())
        g.exitApp()
        assertFalse(g.enterSystem())
        g.exitApp()
        assertTrue(g.enterSystem())
        assertFalse("the app waits for the system engine's read", g.enterApp())
        assertFalse(g.enterSystem())
        g.exitSystem()
        assertTrue(g.enterApp())
        g.exitApp()
        g.exitApp()
        assertFalse("an extra exit does not go below zero", g.busy)
    }

    @Test
    fun aModelLoadTakesItsTurnButHoldsNoUpdateBack() {
        val g = ReadGate()
        assertTrue(g.enterApp(load = true))
        assertFalse("no second model beside it", g.enterSystem())
        assertTrue(g.busy)
        assertFalse("an update may end a load", g.reading)
        assertEquals("system=0 reads=0 loads=1", g.holders)
        assertTrue(g.enterApp())
        assertTrue("and not a read", g.reading)
        g.exitApp(load = true)
        assertTrue("a load's end is not the read's", g.reading)
        g.exitApp()
        assertFalse(g.busy)
    }

    @Test
    fun aSystemReadIsRefusedWhileTheAppReads() {
        val gate = ReadGate()
        var loads = 0
        val s = SynthesisSession({ loads++; Engine() }, voices, gate = gate)
        gate.enterApp()
        val out = Out()
        s.synthesize("yue", "HKG", "你好", 1, out)
        assertEquals(listOf("error ${TtsCodes.ERROR_SERVICE}"), out.events)
        assertEquals("nothing is loaded beside the app's engine", 0, loads)
        gate.exitApp()
        val next = Out()
        s.synthesize("yue", "HKG", "你好", 1, next)
        assertEquals(listOf("start", "audio", "done"), next.events)
        assertFalse("the gate is free after the read", gate.busy)
    }

    @Test
    fun theAppIsRefusedWhileTheSystemEngineReads() {
        val gate = ReadGate()
        var appRefused: Boolean? = null
        val s = SynthesisSession({ Engine(during = { appRefused = !gate.enterApp() }) }, voices, gate = gate)
        s.synthesize("yue", "HKG", "你好", 1, Out())
        assertEquals(true, appRefused)
        assertFalse(gate.busy)
    }

    @Test
    fun aModelFileThatCannotBeOpenedIsNotInstalledAndTheGateIsFreed() {
        val gate = ReadGate()
        val s = SynthesisSession({ throw FileNotFoundException("the grant was revoked") }, voices, gate = gate)
        val out = Out()
        s.synthesize("yue", "HKG", "你好", 1, out)
        assertEquals(listOf("error ${TtsCodes.ERROR_NOT_INSTALLED_YET}"), out.events)
        assertFalse(gate.busy)
        val denied = SynthesisSession({ throw SecurityException("no permission") }, voices, gate = gate)
        val out2 = Out()
        denied.synthesize("yue", "HKG", "你好", 1, out2)
        assertEquals(listOf("error ${TtsCodes.ERROR_NOT_INSTALLED_YET}"), out2.events)
    }

    @Test
    fun noPublishedVoiceIsNotInstalled() {
        val s = SynthesisSession({ Engine() }, VoiceStore(MapKv()), gate = ReadGate())
        val out = Out()
        s.synthesize("yue", "HKG", "你好", 1, out)
        assertEquals(listOf("error ${TtsCodes.ERROR_NOT_INSTALLED_YET}"), out.events)
        assertEquals(TtsCodes.LANG_MISSING_DATA, s.availability("yue", "HKG"))
    }

    @Test
    fun aPublishedVoiceKeepsLastingLocationsOnly() {
        val ok = PublishedVoice.parse(
            """{"load":{"engine":"qwen3-tts","model":"content://t/doc/talker","codec":"content://t/doc/codec",""" +
                """"codec_litert":"content://t/doc/litert","speaker":"hk_voice_343"}}""",
        )
        assertEquals("content://t/doc/talker", ok.model)
        assertEquals("hk_voice_343", ok.speaker)
        for (bad in listOf(
            """{"load":{"engine":"qwen3-tts","model":"/proc/self/fd/41"}}""",
            """{"load":{"engine":"qwen3-tts","model":"content://t/m","codec_litert":"/proc/self/fd/7"}}""",
            """{"load":{"engine":"qwen3-tts"}}""",
            """{"load":{"model":"content://t/m"}}""",
            """{"load":{"engine":"other","model":"content://t/m"}}""",
        )) {
            try {
                PublishedVoice.parse(bad)
                fail("accepted $bad")
            } catch (_: IllegalArgumentException) {
            }
        }
    }

    @Test
    fun theVoiceDataCheckListsOnlyLanguagesWithASavedVoice() {
        assertEquals(listOf("yue-HKG"), VoiceData.available(voices))
        assertEquals(emptyList<String>(), VoiceData.available(VoiceStore(MapKv())))
        val refused = VoiceStore(MapKv()).also {
            it.save(LoadRequest("qwen3-tts", "content://t/m", null, null, null, 4))
            it.refuse("qwen3-tts", "cannot open")
        }
        assertEquals("a voice marked unusable is not offered", emptyList<String>(), VoiceData.available(refused))
        assertEquals(listOf("yue-HKG", "eng-USA"), VoiceData.all())
    }
}
