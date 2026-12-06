// The app as Android's system TTS engine. Other apps reach ggtts through the platform's TextToSpeech API; this
// service starts without the app's screen. It speaks with the voice the app last loaded successfully, which the
// screen publishes on the ggtts/system_engine channel (SystemEngineChannel): the model files are the documents in the
// app's shared model folder, opened through the folder's persisted grant. The app's own reads run on its Dart engine,
// so the two take turns through ReadGate.PROCESS, and the service releases its engine when an app read starts.
package dev.ggtts.ggtts_app

import android.content.ComponentCallbacks2
import android.util.Log
import ggtts.system.EngineCache
import ggtts.system.GgttsBinding
import ggtts.system.GrantedFolderPaths
import ggtts.system.ReadGate
import ggtts.system.SharedEngines
import ggtts.system.SynthesisSession
import ggtts.system.SystemTtsService
import ggtts.system.VoiceStore
import java.io.File

class AppTtsService : SystemTtsService() {
    override fun createSession(voices: VoiceStore): SynthesisSession {
        val binding = GgttsBinding(File(filesDir, "ggtts-cache").path, GrantedFolderPaths(this))
        return SynthesisSession(
            binding,
            voices,
            log = { log(it) },
            cache = SharedEngines.get { EngineCache(binding) { log(it) } },
            gate = ReadGate.PROCESS,
        )
    }

    override fun log(line: String) {
        Log.i(TAG, line)
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        // The model is about 1.6 GB resident: give it back as soon as Android asks, unless a read is using it.
        if (level >= ComponentCallbacks2.TRIM_MEMORY_BACKGROUND) SystemEngineChannel.releaseEngine()
    }

    override fun onDestroy() {
        SystemEngineChannel.releaseEngine()
        super.onDestroy()
    }

    companion object {
        const val TAG = "ggtts-system-tts"
    }
}
