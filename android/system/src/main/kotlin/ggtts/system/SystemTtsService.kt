// Android's TextToSpeechService over SynthesisSession: other apps reach ggtts through the platform's TextToSpeech API.
// A host app subclasses it and says where its voice and model files come from; everything else is here, once.
//
// It declares every voice LATENCY_VERY_HIGH: the first audio takes seconds on a phone, and a client that reads voice
// latency can see that before choosing it. It is not meant for screen readers.
package ggtts.system

import android.content.Context
import android.media.AudioFormat
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.speech.tts.SynthesisCallback
import android.speech.tts.SynthesisRequest
import android.speech.tts.TextToSpeech
import android.speech.tts.TextToSpeechService
import android.speech.tts.Voice
import ggtts.Ggtts

abstract class SystemTtsService : TextToSpeechService() {
    protected lateinit var voices: VoiceStore
        private set
    private lateinit var session: SynthesisSession
    private var current = arrayOf("yue", "HKG", "")

    /** The session this host synthesizes with, over [voices]. Called once, in onCreate. */
    protected abstract fun createSession(voices: VoiceStore): SynthesisSession

    /** One log line from the engine (logcat, under the host's tag). */
    protected abstract fun log(line: String)

    override fun onCreate() {
        voices = VoiceStore(prefs(this))
        session = createSession(voices)
        super.onCreate()
    }

    override fun onIsLanguageAvailable(lang: String?, country: String?, variant: String?): Int =
        session.availability(lang ?: "", country ?: "")

    override fun onGetLanguage(): Array<String> = current

    override fun onLoadLanguage(lang: String?, country: String?, variant: String?): Int {
        val r = onIsLanguageAvailable(lang, country, variant)
        if (r >= TtsCodes.LANG_AVAILABLE) current = arrayOf(lang ?: "", country ?: "", "")
        return r
    }

    override fun onStop() = session.stop()

    override fun onSynthesizeText(request: SynthesisRequest, callback: SynthesisCallback) {
        val text = request.charSequenceText?.toString() ?: request.text ?: ""
        log("system_render outcome=start chars=${text.length}")
        val out = object : SynthesisOut {
            override val maxBytes = callback.maxBufferSize
            override fun start(sampleRate: Int) {
                callback.start(sampleRate, AudioFormat.ENCODING_PCM_16BIT, 1)
            }
            override fun audio(pcm16: ByteArray, offset: Int, length: Int) {
                callback.audioAvailable(pcm16, offset, length)
            }
            override fun done() {
                callback.done()
            }
            override fun error(code: Int) {
                callback.error(code)
            }
        }
        // The framework's speech rate and pitch: refused (ggtts has neither), with a log line when not normal.
        session.synthesize(
            request.language ?: "",
            request.country ?: "",
            text,
            Ggtts.DEFAULT_SEED,
            out,
            rate = request.speechRate,
            pitch = request.pitch,
        )
    }

    override fun onGetVoices(): List<Voice> = SystemVoices.ALL.mapNotNull { (name, locale, _) ->
        if (!SystemVoices.usable(name, voices)) return@mapNotNull null
        Voice(name, locale, Voice.QUALITY_VERY_HIGH, Voice.LATENCY_VERY_HIGH, false, emptySet())
    }

    override fun onIsValidVoiceName(voiceName: String?): Int =
        if (SystemVoices.usable(voiceName, voices)) TextToSpeech.SUCCESS else TextToSpeech.ERROR

    override fun onLoadVoice(voiceName: String?): Int {
        if (!SystemVoices.usable(voiceName, voices)) return TextToSpeech.ERROR
        val v = SystemVoices.ALL.first { it.first == voiceName }
        current = arrayOf(v.second.isO3Language, v.second.isO3Country, "")
        return TextToSpeech.SUCCESS
    }

    override fun onGetDefaultVoiceNameFor(lang: String?, country: String?, variant: String?): String? {
        val engine = Languages.engineFor(lang ?: "", country ?: "") ?: return null
        return SystemVoices.ALL.firstOrNull { it.third == engine }?.first
    }

    companion object {
        /** The store the system engine's voices live in: the host's own SharedPreferences, readable with no UI. */
        fun prefs(context: Context): KeyValue {
            val p = context.getSharedPreferences("ggtts-system-engine", Context.MODE_PRIVATE)
            return object : KeyValue {
                override fun get(key: String) = p.getString(key, null)
                override fun put(key: String, value: String) {
                    p.edit().putString(key, value).apply()
                }
            }
        }
    }
}

/**
 * Model files in a folder the user granted (a persisted document-tree permission), opened from a service with no UI:
 * each `content://` location becomes `/proc/self/fd/<n>`, held open until the engine that loaded it is closed. A plain
 * path passes through. A document whose descriptor cannot seek is refused rather than copied: a local folder gives a
 * seekable one, and a model is read at offsets. A revoked grant or a moved file throws, and the session reports the
 * voice as not installed.
 */
class GrantedFolderPaths(context: Context) : PathResolver {
    private val resolver = context.applicationContext.contentResolver

    override fun open(location: String): Opened {
        if (!location.startsWith("content://")) return Opened(location)
        val pfd = resolver.openFileDescriptor(Uri.parse(location), "r")
            ?: throw IllegalStateException("the model file could not be opened")
        if (!seekable(pfd)) {
            pfd.close()
            throw IllegalStateException("the model file's provider gives no seekable descriptor")
        }
        return Opened("/proc/self/fd/${pfd.fd}", pfd)
    }

    private fun seekable(pfd: ParcelFileDescriptor): Boolean =
        runCatching { android.system.Os.lseek(pfd.fileDescriptor, 0, android.system.OsConstants.SEEK_CUR) }.isSuccess
}
