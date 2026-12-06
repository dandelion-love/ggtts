// Answers Settings' "Listen to an example" (android.speech.tts.engine.GET_SAMPLE_TEXT) with the sentence SampleText
// picks for the requested language. Settings reads the result code as a TextToSpeech language code: LANG_AVAILABLE
// with the sentence, anything else means "no sample", so RESULT_OK (-1) would not do.
package ggtts.system

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.speech.tts.TextToSpeech

class SampleTextActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val text = SampleText.forRequest(intent.getStringExtra("language"), intent.getStringExtra("country"))
        if (text != null) {
            setResult(TextToSpeech.LANG_AVAILABLE, Intent().putExtra(TextToSpeech.Engine.EXTRA_SAMPLE_TEXT, text))
        } else {
            setResult(TextToSpeech.LANG_NOT_SUPPORTED)
        }
        finish()
    }
}
