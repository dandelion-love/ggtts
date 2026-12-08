// The screen's side of the system TTS engine (AppTtsService), on the ggtts/system_engine channel:
// - publishVoice: the voice the screen last loaded successfully, saved for the service. Its model files are named by
//   lasting locations (shared-folder documents), never by the descriptor paths the screen's read used.
// - readStarted / readEnded: the screen's reads and the service's take turns (ReadGate.PROCESS). readStarted answers
//   false while the service is reading, and the screen shows a refusal; when it answers true, the service's engine is
//   released, so the model is not resident twice while the screen reads on its own engine.
package dev.ggtts.ggtts_app

import android.content.Context
import ggtts.system.PublishedVoice
import ggtts.system.ReadGate
import ggtts.system.SharedEngines
import ggtts.system.SystemTtsService
import ggtts.system.VoiceStore
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel

object SystemEngineChannel {
    const val NAME = "ggtts/system_engine"

    fun handle(context: Context, call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "publishVoice" -> {
                val json = call.argument<String>("document")
                if (json == null) {
                    result.error("invalid", "No voice document.", null)
                    return
                }
                try {
                    VoiceStore(SystemTtsService.prefs(context)).save(PublishedVoice.parse(json))
                    result.success(true)
                } catch (e: IllegalArgumentException) {
                    result.error("invalid", e.message ?: "The voice cannot be used by Android's text-to-speech.", null)
                }
            }
            "readStarted" -> {
                val entered = ReadGate.PROCESS.enterApp()
                if (entered) releaseEngine()
                result.success(entered)
            }
            "readEnded" -> {
                ReadGate.PROCESS.exitApp()
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }

    /** Close the service's engine unless it is reading. */
    fun releaseEngine() {
        SharedEngines.peek()?.release()
    }
}
