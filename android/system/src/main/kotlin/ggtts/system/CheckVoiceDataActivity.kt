// Answers Settings' voice-data check (android.speech.tts.engine.CHECK_TTS_DATA) with the languages that have a saved
// voice. Settings fills its Language list from this and asks for a sample sentence only after it passes. A language
// with no voice yet is reported unavailable, so Settings shows it as needing data rather than offering a silent Play.
package ggtts.system

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.speech.tts.TextToSpeech

class CheckVoiceDataActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val available = VoiceData.available(VoiceStore(SystemTtsService.prefs(this)))
        val missing = VoiceData.all() - available.toSet()
        setResult(
            if (available.isEmpty()) TextToSpeech.Engine.CHECK_VOICE_DATA_FAIL else TextToSpeech.Engine.CHECK_VOICE_DATA_PASS,
            Intent()
                .putStringArrayListExtra(TextToSpeech.Engine.EXTRA_AVAILABLE_VOICES, ArrayList(available))
                .putStringArrayListExtra(TextToSpeech.Engine.EXTRA_UNAVAILABLE_VOICES, ArrayList(missing)),
        )
        finish()
    }
}
