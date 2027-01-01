// The screen's side of the system TTS engine (AppTtsService), on the ggtts/system_engine channel:
// - publishVoice: the voice the screen last loaded successfully, saved for the service. Its model files are named by
//   lasting locations (shared-folder documents), never by the descriptor paths the screen's read used.
// - readStarted / readEnded: the screen's reads and the service's take turns (ReadGate.PROCESS). readStarted answers
//   false while the service is reading, and the screen shows a refusal; when it answers true, the service's engine is
//   released, so the model is not resident twice while the screen reads on its own engine. {load: true} is a model
//   load, which takes its turn in the same way. What a screen still holds when it goes for good is given back
//   (screenGone): its engine ends with it, and nothing else would.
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

    /** The turns each screen holds: reads, then model loads. Used on the main thread. */
    private val turns = java.util.WeakHashMap<Any, IntArray>()

    internal fun enter(screen: Any, load: Boolean, gate: ReadGate = ReadGate.PROCESS): Boolean {
        if (!gate.enterApp(load)) return false
        turns.getOrPut(screen) { IntArray(2) }[if (load) 1 else 0]++
        return true
    }

    internal fun exit(screen: Any, load: Boolean, gate: ReadGate = ReadGate.PROCESS) {
        val held = turns[screen] ?: return
        val kind = if (load) 1 else 0
        if (held[kind] == 0) return
        held[kind]--
        gate.exitApp(load)
    }

    /** [screen] is gone for good. */
    fun screenGone(screen: Any, gate: ReadGate = ReadGate.PROCESS) {
        val held = turns.remove(screen) ?: return
        repeat(held[0]) { gate.exitApp(false) }
        repeat(held[1]) { gate.exitApp(true) }
    }

    fun handle(context: Context, screen: Any, call: MethodCall, result: MethodChannel.Result) {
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
                val entered = enter(screen, call.argument<Boolean>("load") == true)
                if (entered) releaseEngine()
                result.success(entered)
            }
            "readEnded" -> {
                exit(screen, call.argument<Boolean>("load") == true)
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
