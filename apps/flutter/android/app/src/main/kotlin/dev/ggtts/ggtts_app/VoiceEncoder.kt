package dev.ggtts.ggtts_app

import android.content.Context
import android.media.AudioFormat
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.os.SystemClock
import java.io.File
import java.nio.ByteOrder
import org.json.JSONArray
import org.json.JSONObject

internal object VoiceEncoder {
    private external fun encode(root: String, pcm: FloatArray, speakers: FloatArray, codes: IntArray): Int

    @Synchronized
    fun prepare(context: Context, path: String, transcript: String): String {
        val source = File(path).canonicalFile
        require(source.path.startsWith(context.filesDir.canonicalPath + "/") && source.isFile)
        require(transcript.isNotBlank() && transcript.toByteArray().size <= 4096)
        val output = File(source.parentFile, "icl-v1.json")
        if (output.isFile) return output.path
        System.loadLibrary("ggtts_reference")
        val root = File(context.cacheDir, "icl-v1").apply { mkdirs() }
        for (name in listOf("1024.gguf", "2048.gguf", "codec.gguf")) {
            val file = File(root, name)
            if (!file.exists()) {
                val part = File(root, "$name.part")
                context.assets.open("icl/$name").use { input ->
                    part.outputStream().use { input.copyTo(it) }
                }
                check(part.renameTo(file))
            }
        }
        val pcm = decode(source)
        require(pcm.any { kotlin.math.abs(it) > 0.001f })
        val speakers = FloatArray(3072)
        val codes = IntArray(6000)
        val count = encode(root.path, pcm, speakers, codes)
        check(count in 1..375 && speakers.all { it.isFinite() })
        val frames = JSONArray()
        for (t in 0 until count) {
            val row = JSONArray()
            for (k in 0 until 16) row.put(codes[k * count + t])
            frames.put(row)
        }
        val doc = JSONObject().put("format", "ggtts-qwen-icl-v1")
            .put("transcript", transcript).put("codes", frames)
            .put("speakers", JSONObject()
                .put("1024", JSONArray(speakers.copyOfRange(0, 1024)))
                .put("2048", JSONArray(speakers.copyOfRange(1024, 3072))))
        val tmp = File(source.parentFile, "icl-v1.part")
        tmp.writeText(doc.toString())
        check(tmp.renameTo(output))
        return output.path
    }

    // Decode the private copy only. Bound both decoded duration and decoder stalls.
    private fun decode(source: File): FloatArray {
        val input = MediaExtractor()
        try {
            input.setDataSource(source.path)
            val track = (0 until input.trackCount).first {
                input.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith("audio/") == true
            }
            input.selectTrack(track)
            val format = input.getTrackFormat(track)
            val codec = MediaCodec.createDecoderByType(format.getString(MediaFormat.KEY_MIME)!!)
            try {
                codec.configure(format, null, null, 0)
                codec.start()
                val info = MediaCodec.BufferInfo()
                val mono = FloatArray(720000)
                var n = 0
                var done = false
                var phase = 0L
                val deadline = SystemClock.elapsedRealtime() + 30000
                while (SystemClock.elapsedRealtime() < deadline) {
                    val i = if (done) -1 else codec.dequeueInputBuffer(10000)
                    if (i >= 0) {
                        val size = input.readSampleData(codec.getInputBuffer(i)!!, 0)
                        done = size < 0
                        codec.queueInputBuffer(i, 0, maxOf(0, size), maxOf(0L, input.sampleTime),
                            if (done) MediaCodec.BUFFER_FLAG_END_OF_STREAM else 0)
                        if (!done) input.advance()
                    }
                    val j = codec.dequeueOutputBuffer(info, 10000)
                    if (j < 0) continue
                    if (info.size > 0) {
                        val fmt = codec.outputFormat
                        val rate = fmt.getInteger(MediaFormat.KEY_SAMPLE_RATE)
                        val channels = fmt.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
                        require(rate in 8000..192000 && channels in 1..8)
                        val encoding = if (fmt.containsKey(MediaFormat.KEY_PCM_ENCODING))
                            fmt.getInteger(MediaFormat.KEY_PCM_ENCODING) else AudioFormat.ENCODING_PCM_16BIT
                        val floats = encoding == AudioFormat.ENCODING_PCM_FLOAT
                        require(floats || encoding == AudioFormat.ENCODING_PCM_16BIT)
                        val data = codec.getOutputBuffer(j)!!.order(ByteOrder.LITTLE_ENDIAN)
                        while (data.hasRemaining()) {
                            var sum = 0f
                            repeat(channels) { sum += if (floats) data.float else data.short / 32768f }
                            require(sum.isFinite())
                            phase += 24000
                            while (phase >= rate) {
                                require(n < mono.size)
                                mono[n++] = sum / channels
                                phase -= rate
                            }
                        }
                    }
                    codec.releaseOutputBuffer(j, false)
                    if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) {
                        require(n >= 24000)
                        return mono.copyOf(n)
                    }
                }
                error("Recording timed out")
            } finally {
                codec.release()
            }
        } finally {
            input.release()
        }
    }
}
