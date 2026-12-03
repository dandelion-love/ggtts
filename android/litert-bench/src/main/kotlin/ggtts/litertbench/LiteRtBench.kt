package ggtts.litertbench

import android.app.Activity
import android.os.Bundle
import android.util.Log
import com.google.ai.edge.litert.Accelerator
import com.google.ai.edge.litert.CompiledModel
import com.google.ai.edge.litert.Environment
import com.google.ai.edge.litert.TensorBuffer
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Times a LiteRT model's signatures on this phone (#584): the codec decoder exported by
 * `scripts/litert/codec_export_shared.py`, whose signatures `t64`, `t128` and `t192` each take codes `[1, 16, T]`
 * int32 and give samples `[1, 1, T * 1920]` float32.
 *
 *     adb shell am start -W -n ggtts.litertbench/.LiteRtBench \
 *         --es model /sdcard/Android/data/ggtts.litertbench/files/codec.tflite --es accel cpu --ei threads 4 \
 *         --ei runs 5 --es signatures t64,t128,t192 [--es codes FILE] [--es precision fp16|fp32] [--es tag NAME]
 *         [--ei frames N]
 *
 * For each signature it runs once to warm up, then `runs` times, and writes `<tag>.json` (create time, each run's wall
 * and native time, peak RSS) and each signature's last output as `<tag>-<signature>.f32` to the app's external files
 * directory, for `adb pull` and a parity check against the CPU's output. `codes`, a raw little-endian int32 file of
 * frame-major codes (16 per frame), fills the input; without it the input is a fixed pattern. `accel gpu` lets LiteRT
 * run what the GPU cannot on the CPU. `frames` gives the input's frame count for signatures not named `t<frames>`
 * (the cut signatures of `scripts/litert/codec_bisect_export.py`).
 */
class LiteRtBench : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val x = intent
        val model = x.getStringExtra("model") ?: return fail("no model path")
        val accel = x.getStringExtra("accel") ?: "cpu"
        val threads = x.getIntExtra("threads", 4)
        val runs = x.getIntExtra("runs", 5)
        val signatures = (x.getStringExtra("signatures") ?: "t64,t128,t192").split(',').filter { it.isNotBlank() }
        val precision = x.getStringExtra("precision") ?: "fp16"
        val tag = x.getStringExtra("tag") ?: accel
        // #585: `cycle` runs the signatures round-robin, one each per run, so each is timed with the others' weights
        // through the caches between its calls, as in a real frame; `xnnflags` and `wcache` are XNNPACK's flags and
        // weight-cache path (LiteRT's defaults when absent).
        val cycle = x.getBooleanExtra("cycle", false)
        // `warm`: warm-up rounds before a cycle is timed (default 1); a busy CPU's clock is part of what a frame sees.
        val warm = x.getIntExtra("warm", 1)
        val xnnFlags = if (x.hasExtra("xnnflags")) x.getIntExtra("xnnflags", 0) else null
        val weightCache = x.getStringExtra("wcache")
        val codesFile = x.getStringExtra("codes")
        val framesExtra = x.getIntExtra("frames", 0)
        val out = getExternalFilesDir(null) ?: return fail("no external files directory")
        Thread {
            val report = try {
                bench(model, accel, threads, runs, signatures, precision, codesFile, framesExtra, out, tag, cycle, xnnFlags, weightCache, warm)
            } catch (e: Throwable) {
                Log.e(TAG, "failed", e)
                "{\"error\": ${quote(e.toString())}}"
            }
            File(out, "$tag.json").writeText(report)
            Log.i(TAG, "done $tag: $report")
            runOnUiThread { finish() }
        }.start()
    }

    private fun fail(why: String) {
        Log.e(TAG, why)
        finish()
    }

    private fun bench(
        path: String,
        accel: String,
        threads: Int,
        runs: Int,
        signatures: List<String>,
        precision: String,
        codesFile: String?,
        framesExtra: Int,
        out: File,
        tag: String,
        cycle: Boolean = false,
        xnnFlags: Int? = null,
        weightCache: String? = null,
        warm: Int = 1,
    ): String {
        val env = Environment.create(this)
        val options = when (accel) {
            "cpu" -> CompiledModel.Options(Accelerator.CPU).apply {
                cpuOptions = CompiledModel.CpuOptions(threads, xnnFlags, weightCache)
            }
            "gpu" -> CompiledModel.Options(Accelerator.GPU, Accelerator.CPU).apply {
                gpuOptions = CompiledModel.GpuOptions(
                    null, null, null,
                    if (precision == "fp32") CompiledModel.GpuOptions.Precision.FP32
                    else CompiledModel.GpuOptions.Precision.FP16,
                    null, null, null, null, null, null, null, null, null, null, null,
                )
                cpuOptions = CompiledModel.CpuOptions(threads, xnnFlags, weightCache)
            }
            else -> throw IllegalArgumentException("accel is cpu or gpu, not $accel")
        }
        val t0 = System.nanoTime()
        val model = CompiledModel.create(path, options, env)
        val createMs = (System.nanoTime() - t0) / 1e6
        val codes = codesFile?.let { readInts(File(it)) }
        val rows = mutableListOf<String>()
        model.use { m ->
            if (cycle) rows += cycled(m, signatures, runs, warm)
            else for (sig in signatures) {
                // A codec signature is `t<frames>`, and so is any signature when `--ei frames N` is given (the
                // decoder cut at a stage, #747: codes [1, 16, N] in). Any other signature (the code predictor's
                // `v<rows>` and `head`, #585) gets zeros in every input, which is enough to time it.
                val codec = framesExtra > 0 || (sig.startsWith("t") && sig.drop(1).all { it.isDigit() })
                val frames = if (framesExtra > 0) framesExtra else if (codec) sig.drop(1).toInt() else 0
                val inputs = m.createInputBuffers(sig)
                val outputs = m.createOutputBuffers(sig)
                if (codec) inputs[0].writeInt(inputFor(codes, frames)) else inputs.forEach { zero(it) }
                val w0 = System.nanoTime()
                m.run(inputs, outputs, sig)
                val warmMs = (System.nanoTime() - w0) / 1e6
                val wall = DoubleArray(runs)
                val native = DoubleArray(runs)
                for (i in 0 until runs) {
                    val s = System.nanoTime()
                    m.run(inputs, outputs, sig)
                    wall[i] = (System.nanoTime() - s) / 1e6
                    native[i] = m.lastNativeInferenceDurationNanoseconds / 1e6
                }
                val samples = outputs[0].readFloat()
                writeFloats(File(out, "$tag-$sig.f32"), samples)
                inputs.forEach { it.close() }
                outputs.forEach { it.close() }
                val audioS = frames * 0.08
                val median = wall.sorted()[runs / 2]
                val perAudio = if (codec) median / audioS else 0.0
                rows += "{\"signature\": ${quote(sig)}, \"frames\": $frames, \"audio_s\": $audioS, " +
                    "\"warmup_ms\": $warmMs, \"wall_ms\": ${wall.joinToString(prefix = "[", postfix = "]")}, " +
                    "\"native_ms\": ${native.joinToString(prefix = "[", postfix = "]")}, " +
                    "\"median_ms\": $median, \"ms_per_audio_s\": $perAudio, \"samples\": ${samples.size}}"
                Log.i(TAG, "$tag $sig: median ${"%.1f".format(median)} ms for ${"%.2f".format(audioS)} s of audio")
            }
        }
        env.close()
        return "{\"model\": ${quote(path)}, \"accel\": ${quote(accel)}, \"threads\": $threads, " +
            "\"precision\": ${quote(precision)}, \"runs\": $runs, \"create_ms\": $createMs, " +
            "\"vm_hwm_kb\": ${vmHwm()}, \"signatures\": [${rows.joinToString(", ")}]}"
    }

    /** The first `frames` frames of `codes` (frame-major, 16 per frame), laid out `[16][frames]` and zero-padded, or a
     * fixed pattern when there are none. */
    private fun inputFor(codes: IntArray?, frames: Int): IntArray {
        val input = IntArray(16 * frames)
        for (f in 0 until frames) {
            for (c in 0 until 16) {
                val v = if (codes != null) {
                    if (f * 16 + c < codes.size) codes[f * 16 + c] else 0
                } else {
                    (f * 131 + c * 17) % 2048
                }
                input[c * frames + f] = v
            }
        }
        return input
    }

    /** Each signature run once per round, in order, `runs` rounds after `warm` warm-up rounds; zeros in every input. */
    private fun cycled(m: CompiledModel, signatures: List<String>, runs: Int, warm: Int = 1): List<String> {
        val ins = signatures.map { s -> m.createInputBuffers(s).also { b -> b.forEach { zero(it) } } }
        val outs = signatures.map { m.createOutputBuffers(it) }
        val wall = signatures.map { DoubleArray(runs) }
        val native = signatures.map { DoubleArray(runs) }
        for (round in -warm until runs) {
            for ((i, sig) in signatures.withIndex()) {
                val s = System.nanoTime()
                m.run(ins[i], outs[i], sig)
                if (round >= 0) {
                    wall[i][round] = (System.nanoTime() - s) / 1e6
                    native[i][round] = m.lastNativeInferenceDurationNanoseconds / 1e6
                }
            }
        }
        (ins + outs).forEach { l -> l.forEach { it.close() } }
        return signatures.mapIndexed { i, sig ->
            "{\"signature\": ${quote(sig)}, \"cycle\": true, \"wall_ms\": ${wall[i].joinToString(prefix = "[", postfix = "]")}, " +
                "\"native_ms\": ${native[i].joinToString(prefix = "[", postfix = "]")}, " +
                "\"median_ms\": ${wall[i].sorted()[runs / 2]}}"
        }
    }

    /** Zeros in a float or int32 buffer, sized by reading it back. */
    private fun zero(b: TensorBuffer) {
        try {
            b.writeFloat(FloatArray(b.readFloat().size))
        } catch (e: Exception) {
            b.writeInt(IntArray(b.readInt().size))
        }
    }

    private fun readInts(f: File): IntArray {
        val b = ByteBuffer.wrap(f.readBytes()).order(ByteOrder.LITTLE_ENDIAN)
        return IntArray(b.remaining() / 4) { b.getInt() }
    }

    private fun writeFloats(f: File, v: FloatArray) {
        val b = ByteBuffer.allocate(v.size * 4).order(ByteOrder.LITTLE_ENDIAN)
        v.forEach { b.putFloat(it) }
        f.writeBytes(b.array())
    }

    private fun vmHwm(): Long =
        File("/proc/self/status").readLines().firstOrNull { it.startsWith("VmHWM:") }
            ?.split(Regex("\\s+"))?.getOrNull(1)?.toLongOrNull() ?: -1

    private fun quote(s: String) = "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"") + "\""

    companion object {
        const val TAG = "litertbench"
    }
}
