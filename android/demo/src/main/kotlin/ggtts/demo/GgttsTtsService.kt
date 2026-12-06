// The demo as Android's system TTS engine: the shared SystemTtsService, with the demo's model files (a picked folder
// or file, as ContentPaths opens them) and the engine its own screen loaded, so one model is resident, not two.
package ggtts.demo

import android.content.Context
import android.util.Log
import ggtts.system.GgttsBinding
import ggtts.system.KeyValue
import ggtts.system.SynthesisSession
import ggtts.system.SystemTtsService
import ggtts.system.VoiceStore
import java.io.File

class GgttsTtsService : SystemTtsService() {
    override fun createSession(voices: VoiceStore) = SynthesisSession(
        GgttsBinding(File(filesDir, "ggtts-cache").path, ContentPaths(this)),
        voices,
        log = { log(it) },
        // The engine the demo's screen loaded, if it is the same request: one model resident, not two.
        cache = Reader.shared(this),
    )

    override fun log(line: String) {
        Log.i(MainActivity.TAG, line)
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        Reader.trim(this, level)
    }

    companion object {
        fun prefs(context: Context): KeyValue = SystemTtsService.prefs(context)
    }
}
