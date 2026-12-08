package dev.ggtts.ggtts_app

import ggtts.system.Languages
import ggtts.system.SampleText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * The app compiles the shared system engine (android/system) and the Kotlin binding (android/ggtts) from their own
 * sources. This test uses both from the app's own test source set, so a build that drops the link fails here.
 */
class SystemEngineLinkTest {
    @Test
    fun cantoneseIsSpokenByQwenAndHasASample() {
        assertEquals("qwen3-tts", Languages.engineFor("yue", "HK"))
        assertEquals(SampleText.CANTONESE, SampleText.forRequest("yue", "HK"))
    }

    @Test
    fun mandarinIsNotAnsweredWithTheCantoneseVoice() {
        assertNull(Languages.engineFor("zho", "CN"))
        assertNull(SampleText.forRequest("zh", "TW"))
    }

    @Test
    fun theBindingClassIsOnTheAppsClasspath() {
        // Not initialized, so the native library is not loaded on the host JVM.
        Class.forName("ggtts.Ggtts", false, javaClass.classLoader)
    }
}
