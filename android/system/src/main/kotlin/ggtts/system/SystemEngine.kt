// ggtts as Android's system TTS engine, apart from Android: which engine speaks which language, which model files
// each uses (the voice its host app last saved), and one synthesis streamed to the platform's callback chunk by chunk.
// The host's service (the Flutter app's AppTtsService) adapts this to TextToSpeechService; the tests drive it directly.
package ggtts.system

import ggtts.Ggtts
import ggtts.GgttsException
import java.util.Locale

/** A small string store (SharedPreferences on a device, a map in tests). */
interface KeyValue {
    fun get(key: String): String?
    fun put(key: String, value: String)
}

/**
 * The request each engine last spoke with in the app; the system engine uses the same. Stored as its options
 * document, so whatever the request carries (an instruction, steering, a stream mode) is saved with it. A voice saved
 * before the document, as the old positional list (model, codec, voice, speaker, threads on five lines), still loads as
 * the same request.
 *
 * A saved voice the binding refuses (an unknown key, say) is marked unusable with the binding's message, not dropped:
 * [load] then gives null, [unusable] says why, and the next [save] for that engine clears it.
 */
class VoiceStore(private val kv: KeyValue) {
    fun save(request: LoadRequest) {
        kv.put("voice." + request.engine, request.options.toJson())
        kv.put("voice.${request.engine}.unusable", "")
    }

    fun load(engine: String): LoadRequest? {
        if (unusable(engine) != null) return null
        val stored = kv.get("voice.$engine") ?: return null
        return try {
            read(engine, stored)
        } catch (e: IllegalArgumentException) {
            refuse(engine, "the saved voice is not an options document: ${e.message}")
            null
        }
    }

    /** Why [engine]'s saved voice is unusable, or null when it is not marked. */
    fun unusable(engine: String): String? = kv.get("voice.$engine.unusable")?.ifEmpty { null }

    /** Mark [engine]'s saved voice unusable, for [why] (the binding's message). */
    fun refuse(engine: String, why: String) = kv.put("voice.$engine.unusable", why)

    companion object {
        /** A stored voice of [engine]: an options document, or the positional list from before it. */
        fun read(engine: String, stored: String): LoadRequest? {
            if (stored.trimStart().startsWith("{")) {
                val r = LoadRequest(Options.parse(stored))
                return when (r.options[LoadRequest.LOAD, "engine"]) {
                    null -> r.with(LoadRequest.LOAD, "engine", engine)
                    engine -> r
                    else -> throw IllegalArgumentException("it is saved for $engine and names ${r.engine}")
                }
            }
            val parts = stored.split("\n")
            if (parts.size != 5) return null
            fun s(i: Int) = parts[i].ifEmpty { null }
            return LoadRequest(engine, s(0), s(1), s(2), s(3), parts[4].toIntOrNull() ?: LoadRequest.DEFAULT_THREADS)
        }
    }
}

/**
 * A voice a host app publishes for the system engine: the options document its last successful load used, with each
 * model file named by a location that outlives the app's read (a path or a `content://` document), never by the
 * descriptor path the app read through (`/proc/self/fd/N`), which is gone once that read's lease is released.
 */
object PublishedVoice {
    private val FILE_KEYS = listOf("model", "codec", "codec_litert", "voice")

    /** The request to save for [json], or an IllegalArgumentException saying why it cannot be. */
    fun parse(json: String): LoadRequest {
        val r = LoadRequest(Options.parse(json))
        val engine = r.options[LoadRequest.LOAD, "engine"] as? String
        require(engine != null && Languages.speaks(engine)) { "the voice names no engine the system engine speaks with" }
        require(r.model != null) { "the voice names no model file" }
        for (key in FILE_KEYS) {
            val location = r.options[LoadRequest.LOAD, key] as? String ?: continue
            require(!location.startsWith("/proc/")) { "load.$key is a descriptor path, not a lasting location" }
        }
        return r
    }
}

/** Android's TextToSpeech codes the system engine reports (the platform's values). */
object TtsCodes {
    const val ERROR_SYNTHESIS = -3
    const val ERROR_SERVICE = -4
    const val ERROR_INVALID_REQUEST = -8
    const val ERROR_NOT_INSTALLED_YET = -9
    const val LANG_COUNTRY_AVAILABLE = 1
    const val LANG_AVAILABLE = 0
    const val LANG_MISSING_DATA = -1
    const val LANG_NOT_SUPPORTED = -2
}

/** Which engine speaks a language: the Hong Kong Cantonese voice for Cantonese, Kitten-TTS 2 for English. */
object Languages {
    /** [iso3] is a three-letter language code as Android passes it (yue, zho, eng); [country] may be empty. */
    fun engineFor(iso3: String, country: String): String? = when (iso3.lowercase()) {
        "yue" -> "qwen3-tts"
        // Chinese with no region is what a reading app asks for a Chinese book; ggtts answers it with the Cantonese
        // voice rather than refusing, so the app does not fall back to another engine. A named region other than Hong
        // Kong (CN, TW) asks for Mandarin, which ggtts does not speak, so it stays refused.
        "zho", "chi" -> if (country.isEmpty() || country.uppercase() in setOf("HK", "HKG")) "qwen3-tts" else null
        "eng" -> "kitten-tts-2"
        else -> null
    }

    /** The country each engine's voice speaks for, in the two- and three-letter forms Android may pass. */
    fun countriesOf(engine: String): Set<String> = when (engine) {
        "qwen3-tts" -> setOf("HK", "HKG")
        "kitten-tts-2" -> setOf("US", "USA")
        else -> emptySet()
    }

    /** Whether the system engine speaks with [engine] for some language. */
    fun speaks(engine: String): Boolean = countriesOf(engine).isNotEmpty()
}

/**
 * The sentence Settings plays for "Listen to an example", which asks the engine through
 * `android.speech.tts.engine.GET_SAMPLE_TEXT` (see [SampleTextActivity]). The platform has no Cantonese sample of its
 * own, so without this answer Play makes no sound.
 */
object SampleText {
    const val CANTONESE = "你好，我係 ggtts，而家用廣東話讀出呢段文字。"
    const val ENGLISH = "Hello, this is ggtts, reading this sentence aloud."

    /**
     * The sample for [language]/[country] as the request carries them: Settings sends a two-letter code (zh, en),
     * other callers may send three (yue, zho, eng). Null when ggtts does not speak the language.
     */
    fun forRequest(language: String?, country: String?): String? {
        val lang = iso3Language(language ?: "")
        return when (Languages.engineFor(lang, country ?: "")) {
            "qwen3-tts" -> CANTONESE
            "kitten-tts-2" -> ENGLISH
            else -> null
        }
    }

    private fun iso3Language(code: String): String =
        if (code.length == 2) {
            try {
                Locale(code).isO3Language
            } catch (e: java.util.MissingResourceException) {
                code
            }
        } else {
            code
        }
}

/**
 * The system engine's voices: name, locale, and the engine that speaks it.
 *
 * The Cantonese voice is listed twice, under Cantonese (yue-HK) and under Chinese (zh-HK): a reading app that detects
 * Chinese text and offers only voices with a Chinese locale (ReadEra's multilingual mode) never asks the engine, so a
 * voice listed only as yue-HK is never offered for it. Both entries select the same engine and model. No voice is
 * listed for zh-CN or zh-TW, so Mandarin is not answered with the Cantonese voice.
 */
object SystemVoices {
    val ALL = listOf(
        Triple("yue-hk-ggtts-qwen3", Locale("yue", "HK"), "qwen3-tts"),
        Triple("zh-hk-ggtts-qwen3", Locale("zh", "HK"), "qwen3-tts"),
        Triple("en-us-ggtts-kitten", Locale.US, "kitten-tts-2"),
    )

    /**
     * The voice that answers [lang]/[country] as `onGetDefaultVoiceNameFor` is asked (three-letter codes, as Android
     * passes them), or null when ggtts does not speak it. Chinese gets the voice listed under Chinese (zh-HK) and
     * Cantonese the one listed under Cantonese (yue-HK): a client that sets a Chinese language on ggtts then holds a voice
     * whose locale is the language it asked for. Mandarin (zho-CHN, zho-TWN) gets none.
     */
    fun defaultFor(lang: String, country: String): String? {
        val engine = Languages.engineFor(lang, country) ?: return null
        val asked = lang.lowercase()
        return (ALL.firstOrNull { it.third == engine && it.second.isO3Language == asked }
            ?: ALL.firstOrNull { it.third == engine })?.first
    }

    /** A voice is usable when its engine's model files are known: the rule onGetVoices lists voices by. */
    fun usable(name: String?, voices: VoiceStore): Boolean {
        val v = ALL.firstOrNull { it.first == name } ?: return false
        return voices.load(v.third) != null
    }
}

/**
 * One read at a time between a host app's own reads and the system engine, in one process. The app may run several
 * reads in a row (a stopped book chapter restarts the next one before the last one has finished closing), so its
 * side is a count; the system engine reads one request at a time, so its side is a flag. Each refuses while the
 * other is in. A model load of the app takes its turn like a read, and is counted apart: unlike a read, nothing a
 * person listens to or made is lost when it ends early.
 */
class ReadGate {
    private var appReads = 0
    private var appLoads = 0
    private var systemRead = false

    /** The app starts a read. False while the system engine is reading: the app shows a refusal instead. */
    @Synchronized
    fun enterApp(load: Boolean = false): Boolean {
        if (systemRead) return false
        if (load) appLoads++ else appReads++
        return true
    }

    /** An app read from [enterApp] ended (finished, stopped or failed). */
    @Synchronized
    fun exitApp(load: Boolean = false) {
        if (load) {
            if (appLoads > 0) appLoads--
        } else if (appReads > 0) {
            appReads--
        }
    }

    /** The system engine starts a read. False while any app read runs. */
    @Synchronized
    fun enterSystem(): Boolean {
        if (systemRead || appReads > 0 || appLoads > 0) return false
        systemRead = true
        return true
    }

    @Synchronized
    fun exitSystem() {
        systemRead = false
    }

    /** Whether either side is in now, to read or to load a model. */
    val busy: Boolean
        @Synchronized get() = systemRead || appReads > 0 || appLoads > 0

    /** Whether either side is reading now: what ends this process, an update of the app, waits for that (#1479). */
    val reading: Boolean
        @Synchronized get() = systemRead || appReads > 0

    /** Who is in, for a log. */
    val holders: String
        @Synchronized get() = "system=${if (systemRead) 1 else 0} reads=$appReads loads=$appLoads"

    companion object {
        /** The process's gate: the app's channel and its TextToSpeechService share this one. */
        val PROCESS = ReadGate()
    }
}

/** Where a synthesis goes: the platform's SynthesisCallback on a device. */
interface SynthesisOut {
    /** Most bytes one [audio] call may take. */
    val maxBytes: Int
    fun start(sampleRate: Int)
    fun audio(pcm16: ByteArray, offset: Int, length: Int)
    fun done()
    fun error(code: Int)
}

class SynthesisSession(
    private val binding: TtsBinding,
    private val voices: VoiceStore,
    log: (String) -> Unit = {},
    /** Where engines are loaded and held; an app that reads through the same cache passes it. */
    private val cache: EngineCache = EngineCache(binding, log),
    /**
     * The host app's own reads and the system engine take turns through this, when the app reads on an engine of
     * its own (the Flutter app's Dart engine): a system read is refused with ERROR_SERVICE while an app read runs.
     * Null when the app reads through [cache] itself.
     */
    private val gate: ReadGate? = null,
) {
    private val log = bestEffortLog(log)

    @Volatile
    private var stopped = false

    /**
     * Whether [iso3]/[country] is spoken, and whether its model files are known. The country counts only when it is
     * the voice's own: English asked for Britain is English, available, not British English.
     */
    fun availability(iso3: String, country: String): Int {
        val e = Languages.engineFor(iso3, country) ?: return TtsCodes.LANG_NOT_SUPPORTED
        if (voices.load(e) == null) return TtsCodes.LANG_MISSING_DATA
        return if (country.uppercase() in Languages.countriesOf(e)) TtsCodes.LANG_COUNTRY_AVAILABLE
        else TtsCodes.LANG_AVAILABLE
    }

    /** Called from another thread by the platform: end the synthesis at the next chunk. */
    fun stop() {
        stopped = true
    }

    /**
     * Synthesize [text] in [iso3]/[country] into [out], streaming each chunk as it is ready. Blocks.
     *
     * [rate] and [pitch] are the platform's speech rate and pitch, 100 being normal. ggtts has no rate or pitch
     * option, so both are refused: a read asked at another value is rendered as at 100, and says so in one log line.
     */
    fun synthesize(
        iso3: String,
        country: String,
        text: String,
        seed: Long,
        out: SynthesisOut,
        rate: Int = NORMAL,
        pitch: Int = NORMAL,
    ) {
        stopped = false
        ignored(rate, pitch)?.let(log)
        val name = Languages.engineFor(iso3, country) ?: return out.error(TtsCodes.ERROR_INVALID_REQUEST)
        val request = voices.load(name) ?: run {
            val why = voices.unusable(name)
            if (why != null) {
                log("system_engine outcome=voice_unusable")
                return out.error(TtsCodes.ERROR_INVALID_REQUEST)
            }
            log("system_engine outcome=voice_missing")
            return out.error(TtsCodes.ERROR_NOT_INSTALLED_YET)
        }
        if (gate != null && !gate.enterSystem()) {
            log("system_engine outcome=busy reason=app_read")
            return out.error(TtsCodes.ERROR_SERVICE)
        }
        try {
            synthesizeWith(name, request, text, seed, out)
        } finally {
            gate?.exitSystem()
        }
    }

    private fun synthesizeWith(name: String, request: LoadRequest, text: String, seed: Long, out: SynthesisOut) {
        val tts = try {
            cache.acquire(request)
        } catch (e: EngineInUse) {
            log("system_engine outcome=busy")
            return out.error(TtsCodes.ERROR_SERVICE)
        } catch (e: GgttsException) {
            if (refused(name, e)) return out.error(TtsCodes.ERROR_INVALID_REQUEST)
            log("system_engine_load outcome=failure")
            return out.error(TtsCodes.ERROR_NOT_INSTALLED_YET)
        } catch (e: Exception) {
            // A model file that cannot be opened (a revoked folder grant, a moved file) is an IOException or a
            // SecurityException from the content resolver: the voice is not installed, and the service stays up.
            log("system_engine_load outcome=failure")
            return out.error(TtsCodes.ERROR_NOT_INSTALLED_YET)
        }
        var ok = false
        try {
            ok = stream(name, tts, text, seed, out)
        } finally {
            cache.done(failed = !ok)
        }
    }

    /**
     * A refusal of the saved voice's document: the binding's argument error naming a key. The voice is marked
     * unusable with the binding's message and the read reports it, rather than the key being dropped.
     */
    private fun refused(engine: String, e: GgttsException): Boolean {
        val key = e.key
        if (e.code != Ggtts.ERR_ARG || key == null) return false
        voices.refuse(engine, e.message ?: key)
        log("system_engine outcome=voice_unusable")
        return true
    }

    /** Stream one render into [out]. Returns false when the render failed (the engine is then closed). */
    private fun stream(engine: String, tts: TtsEngine, text: String, seed: Long, out: SynthesisOut): Boolean {
        var started = false
        val finished = try {
            tts.renderStream(text, seed) { samples, rate ->
                if (stopped) return@renderStream false
                if (!started) {
                    out.start(rate)
                    started = true
                }
                val bytes = pcm16(samples)
                var at = 0
                while (at < bytes.size && !stopped) {
                    val n = minOf(out.maxBytes, bytes.size - at)
                    out.audio(bytes, at, n)
                    at += n
                }
                true
            }
        } catch (e: GgttsException) {
            if (refused(engine, e)) {
                out.error(TtsCodes.ERROR_INVALID_REQUEST)
                return false
            }
            log("system_engine_render outcome=failure")
            out.error(TtsCodes.ERROR_SYNTHESIS)
            return false
        } catch (e: RuntimeException) {
            log("system_engine_render outcome=failure")
            out.error(TtsCodes.ERROR_SYNTHESIS)
            return false
        }
        if (!finished || stopped) {
            log("system engine: stopped")
            return true
        }
        out.done()
        return true
    }

    companion object {
        /** The platform's normal speech rate and pitch (SynthesisRequest.getSpeechRate and getPitch). */
        const val NORMAL = 100

        /** The log line for a read asked at a rate or pitch ggtts cannot give, or null when both are normal. */
        fun ignored(rate: Int, pitch: Int): String? {
            val asked = listOfNotNull(
                if (rate != NORMAL) "speech rate $rate" else null,
                if (pitch != NORMAL) "pitch $pitch" else null,
            )
            if (asked.isEmpty()) return null
            return "system engine: ignored ${asked.joinToString(" and ")} ($NORMAL is normal): " +
                "ggtts has no rate or pitch option, so this read is rendered at $NORMAL"
        }

        /** Float samples as 16-bit little-endian PCM, the format the session starts its stream in. */
        fun pcm16(samples: FloatArray): ByteArray {
            val b = ByteArray(samples.size * 2)
            for (i in samples.indices) {
                val v = (samples[i].coerceIn(-1f, 1f) * 32767f).toInt()
                b[2 * i] = (v and 0xff).toByte()
                b[2 * i + 1] = (v shr 8 and 0xff).toByte()
            }
            return b
        }
    }
}

/**
 * The answer to Settings' voice-data check (`android.speech.tts.engine.CHECK_TTS_DATA`, see [CheckVoiceDataActivity]):
 * the languages with a voice saved for their engine, as `iso3-ISO3` strings. Settings lists these under Language and
 * fetches its sample sentence only after the check passes, so without it Play makes no sound.
 */
object VoiceData {
    private val LOCALES = listOf("yue-HKG" to "qwen3-tts", "eng-USA" to "kitten-tts-2")

    fun available(voices: VoiceStore): List<String> = LOCALES.filter { voices.load(it.second) != null }.map { it.first }

    /** Every language the engine can speak once its voice is saved. */
    fun all(): List<String> = LOCALES.map { it.first }
}
