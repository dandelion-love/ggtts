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
 *
 * #756: `accel npu` compiles the model for the Qualcomm NPU (HTP) on the phone, with no fallback to the CPU, so a graph
 * the NPU cannot run whole is refused rather than timed on the CPU. It needs the app built with
 * `-Pggtts.litertNpu=true`. `--ez filled true` fills the code predictor's inputs with a fixed, seeded case (a causal
 * mask over the rows' slots, Gaussian embeddings and cache) instead of zeros, and writes every output of each signature
 * as `<tag>-<signature>-o<i>.f32`, so two accelerators' outputs on the same inputs can be compared
 * (`scripts/litert/cp_npu_parity.py`). `inputs=DIR` (`--es inputs DIR`) instead reads input n of signature s from
 * `DIR/<s>-i<n>.bin`, raw little-endian words, refusing a file whose size is not the buffer's, and writes the outputs
 * the same way; a case built in torch (`scripts/litert/cp_npu_case.py`) then gives a reference that does not depend on
 * either accelerator. `spec=K` (`adb shell` only) times a whole speculative verify pass of K rows instead, in parts
 * (#756): the cache copy, the inputs, the trunk on `accel`, the hidden rows read back, and K heads plus K - 1 drafter
 * heads on LiteRT's CPU.
 *
 * The same run from `adb shell`, with no activity, which a phone's background freezer cannot stop while the screen is
 * locked ([Main]): every extra as `key=value`, the output written to `out` (default `/data/local/tmp/litertbench`).
 *
 *     L=$(dirname $(pm path ggtts.litertbench.npu | cut -d: -f2))/lib/arm64
 *     LD_LIBRARY_PATH=$L CLASSPATH=$(pm path ggtts.litertbench.npu | cut -d: -f2) app_process /system/bin \
 *         ggtts.litertbench.Main libs=$L model=/sdcard/m.tflite accel=npu signatures=v1,v4 filled=true tag=npu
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
        val filled = x.getBooleanExtra("filled", false)
        val htp = x.getStringExtra("htp") ?: "burst"
        val inputsDir = x.getStringExtra("inputs")
        val out = getExternalFilesDir(null) ?: return fail("no external files directory")
        Thread {
            val report = try {
                Bench.bench(this, applicationInfo.nativeLibraryDir, model, accel, threads, runs, signatures, precision, codesFile, framesExtra, out, tag, cycle, xnnFlags, weightCache, warm, filled, htp, inputsDir)
            } catch (e: Throwable) {
                Log.e(Bench.TAG, "failed", e)
                "{\"error\": ${Bench.quote(e.toString())}}"
            }
            File(out, "$tag.json").writeText(report)
            Log.i(Bench.TAG, "done $tag: $report")
            runOnUiThread { finish() }
        }.start()
    }

    private fun fail(why: String) {
        Log.e(Bench.TAG, why)
        finish()
    }
}

/** #756: the activity's run from `adb shell` through `app_process`, with `key=value` arguments (see [LiteRtBench]). */
object Main {
    @JvmStatic
    fun main(argv: Array<String>) {
        val a = argv.associate { it.substringBefore('=') to it.substringAfter('=', "") }
        val tag = a["tag"] ?: a["accel"] ?: "cpu"
        val out = File(a["out"] ?: "/data/local/tmp/litertbench").apply { mkdirs() }
        val report = try {
            Bench.bench(
                null, a["libs"] ?: error("libs=<the app's native library directory> is needed"),
                a["model"] ?: error("model= is needed"), a["accel"] ?: "cpu", a["threads"]?.toInt() ?: 4,
                a["runs"]?.toInt() ?: 5, (a["signatures"] ?: "t64,t128,t192").split(',').filter { it.isNotBlank() },
                a["precision"] ?: "fp16", a["codes"], a["frames"]?.toInt() ?: 0, out, tag, a["cycle"] == "true",
                a["xnnflags"]?.toInt(), a["wcache"], a["warm"]?.toInt() ?: 1, a["filled"] == "true", a["htp"] ?: "burst", a["inputs"], a["spec"]?.toInt() ?: 0,
                a["batch"] == "true", a["heads"],
            )
        } catch (e: Throwable) {
            e.printStackTrace()
            "{\"error\": ${Bench.quote(e.toString())}}"
        }
        File(out, "$tag.json").writeText(report)
        println(report)
    }
}

object Bench {
    fun bench(
        context: android.content.Context?,
        libs: String,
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
        filled: Boolean = false,
        htp: String = "burst",
        inputsDir: String? = null,
        spec: Int = 0,
        batch: Boolean = false,
        headsPath: String? = null,
    ): String {
        val env = if (accel == "npu") {
            // The HTP's skeleton library is loaded by the DSP from ADSP_LIBRARY_PATH.
            android.system.Os.setenv("ADSP_LIBRARY_PATH", libs, true)
            Environment.create(
                mapOf(Environment.Option.DispatchLibraryDir to libs, Environment.Option.CompilerPluginLibraryDir to libs)
            )
        } else if (context != null) Environment.create(context) else Environment.create(emptyMap())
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
            "npu" -> CompiledModel.Options(Accelerator.NPU).disableAutoFallbackToCpu().apply {
                qualcommOptions = CompiledModel.QualcommOptions(
                    htpPerformanceMode = when (htp) {
                        "burst" -> CompiledModel.QualcommOptions.HtpPerformanceMode.BURST
                        "high" -> CompiledModel.QualcommOptions.HtpPerformanceMode.HIGH_PERFORMANCE
                        "sustained" -> CompiledModel.QualcommOptions.HtpPerformanceMode.SUSTAINED_HIGH_PERFORMANCE
                        else -> CompiledModel.QualcommOptions.HtpPerformanceMode.DEFAULT
                    },
                )
            }
            else -> throw IllegalArgumentException("accel is cpu, gpu or npu, not $accel")
        }
        val t0 = System.nanoTime()
        val model = CompiledModel.create(path, options, env)
        val createMs = (System.nanoTime() - t0) / 1e6
        val codes = codesFile?.let { readInts(File(it)) }
        val rows = mutableListOf<String>()
        model.use { m ->
            if (spec > 0) rows += passLoop(m, headsPath ?: path, env, spec, runs, warm, inputsDir, threads, batch)
            else if (cycle) rows += cycled(m, signatures, runs, warm)
            else for (sig in signatures) {
                // A codec signature is `t<frames>`, and so is any signature when `--ei frames N` is given (the
                // decoder cut at a stage, #747: codes [1, 16, N] in). Any other signature (the code predictor's
                // `v<rows>` and `head`, #585) gets zeros in every input, which is enough to time it.
                val codec = framesExtra > 0 || (sig.startsWith("t") && sig.drop(1).all { it.isDigit() })
                val frames = if (framesExtra > 0) framesExtra else if (codec) sig.drop(1).toInt() else 0
                val inputs = m.createInputBuffers(sig)
                val outputs = m.createOutputBuffers(sig)
                if (codec) inputs[0].writeInt(inputFor(codes, frames))
                else if (inputsDir != null) readCase(inputs, File(inputsDir), sig)
                else if (filled) fillCase(inputs, sig)
                else inputs.forEach { zero(it) }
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
                if (filled || inputsDir != null) outputs.forEachIndexed { i, b -> writeFloats(File(out, "$tag-$sig-o$i.f32"), b.readFloat()) }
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

    /**
     * #793: a whole speculative verify pass of `k` rows, as a frame would run it, `runs` times after `warm` passes. Each
     * pass copies the previous pass's cache outputs into its cache inputs (`cache`), writes the rows' embeddings,
     * positions and mask (`write`), runs `v<k>` on this model's accelerator (`trunk`), reads the hidden rows back
     * (`read`), runs one head per row on LiteRT's CPU with an argmax over its logits (`heads`), and runs k - 1 more
     * head calls for the next pass's drafts (`drafter`). Every part is timed on the wall clock; `total` is the pass.
     * With `batch`, `heads` is one call of `hb<k>` (all k verify heads and the k - 1 drafter heads, exported with
     * `--batched-heads`) with the argmax of its verify rows, and `drafter` is the argmax of its draft rows. Before
     * timing, both ways run once on the same rows and `hb_vs_head` is their worst difference over the largest logit.
     * `path` is the model the heads load from on the CPU: the trunk's own file, or `heads=<file>` (`--heads-only`).
     */
    private fun passLoop(m: CompiledModel, path: String, env: Environment, k: Int, runs: Int, warm: Int, inputsDir: String?, threads: Int, batch: Boolean = false): String {
        val sig = "v$k"
        val cpu = CompiledModel.create(path, CompiledModel.Options(Accelerator.CPU).apply {
            cpuOptions = CompiledModel.CpuOptions(threads, null, null)
        }, env)
        val ins = m.createInputBuffers(sig)
        val outs = m.createOutputBuffers(sig)
        if (inputsDir != null) readCase(ins, File(inputsDir), sig) else fillCase(ins, sig)
        val embed = ins[0].readFloat()
        val pos = ins[1].readInt()
        val mask = ins[2].readFloat()
        val hIn = cpu.createInputBuffers("head")
        val hOut = cpu.createOutputBuffers("head")
        val bSig = "hb$k"
        val bIn = if (batch) cpu.createInputBuffers(bSig) else emptyList()
        val bOut = if (batch) cpu.createOutputBuffers(bSig) else emptyList()
        // hb's two outputs in either order: the verify logits are the k-row one.
        val (bV, bD) = if (batch && bOut[0].readFloat().size == k * 2048) Pair(0, 1) else Pair(1, 0)
        m.run(ins, outs, sig)
        val parts = listOf("cache", "write", "trunk", "read", "heads", "drafter", "total")
        val t = parts.map { DoubleArray(runs) }
        var sink = 0L
        fun head(row: FloatArray) {
            hIn[0].writeFloat(row)
            cpu.run(hIn, hOut, "head")
            val logits = hOut[0].readFloat()
            var best = 0
            for (i in logits.indices) if (logits[i] > logits[best]) best = i
            sink += best
        }
        fun argmaxRows(x: FloatArray, n: Int) {
            for (row in 0 until n) {
                var best = row * 2048
                for (i in row * 2048 until (row + 1) * 2048) if (x[i] > x[best]) best = i
                sink += best - row * 2048
            }
        }
        var hbVsHead = Double.NaN
        if (batch) {
            val h0 = outs[0].readFloat()
            bIn[0].writeFloat(h0)
            cpu.run(bIn, bOut, bSig)
            val bv = bOut[bV].readFloat()
            val bd = bOut[bD].readFloat()
            // Head 0 is the only single head exported, so compare row 0 of the verify logits; hb's export checks the rest.
            hIn[0].writeFloat(h0.copyOfRange(0, 1024))
            cpu.run(hIn, hOut, "head")
            val ref = hOut[0].readFloat()
            var diff = 0.0; var big = 0.0
            for (i in ref.indices) { diff = maxOf(diff, Math.abs((bv[i] - ref[i]).toDouble())); big = maxOf(big, Math.abs(ref[i].toDouble())) }
            hbVsHead = diff / big
            check(bd.size == (k - 1) * 2048) { "hb$k draft rows: ${bd.size}" }
        }
        for (r in -warm until runs) {
            val a = System.nanoTime()
            ins[3].writeFloat(outs[1].readFloat())
            ins[4].writeFloat(outs[2].readFloat())
            val b = System.nanoTime()
            ins[0].writeFloat(embed)
            ins[1].writeInt(pos)
            ins[2].writeFloat(mask)
            val c = System.nanoTime()
            m.run(ins, outs, sig)
            val d = System.nanoTime()
            val h = outs[0].readFloat()
            val e = System.nanoTime()
            val f: Long
            if (batch) {
                bIn[0].writeFloat(h)
                cpu.run(bIn, bOut, bSig)
                argmaxRows(bOut[bV].readFloat(), k)
                f = System.nanoTime()
                argmaxRows(bOut[bD].readFloat(), k - 1)
            } else {
                for (row in 0 until k) head(h.copyOfRange(row * 1024, (row + 1) * 1024))
                f = System.nanoTime()
                for (j in 0 until k - 1) head(h.copyOfRange(0, 1024))
            }
            val g = System.nanoTime()
            if (r >= 0) {
                val marks = longArrayOf(a, b, c, d, e, f, g)
                for (p in 0 until 6) t[p][r] = (marks[p + 1] - marks[p]) / 1e6
                t[6][r] = (g - a) / 1e6
            }
        }
        (ins + outs + hIn + hOut + bIn + bOut).forEach { it.close() }
        cpu.close()
        val medians = parts.indices.joinToString(", ") { "${quote(parts[it])}: ${t[it].sorted()[runs / 2]}" }
        return "{\"signature\": ${quote(sig)}, \"spec\": $k, \"batch\": $batch, \"hb_vs_head\": ${if (hbVsHead.isNaN()) "null" else hbVsHead}, \"passes\": $runs, \"median_ms\": {$medians}, " +
            "\"total_ms\": ${t[6].joinToString(prefix = "[", postfix = "]")}, \"argmax_sum\": $sink}"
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

    /**
     * #756: a fixed case for a code predictor signature (`scripts/litert/cp_verify_export.py`), told apart by size and
     * type: `pos` (int32, k) gets slots 1..k; `mask` (17k) is causal over those slots, with -30000 (finite in fp16)
     * where a row may not look; `embed` (1024k), the head's input (1024) and the caches (5 x 8 x 17 x 128 each) are
     * Gaussian, seeded by the signature, so every accelerator sees the same numbers.
     */
    private fun fillCase(inputs: List<TensorBuffer>, sig: String) {
        val rnd = java.util.Random(20261203L + sig.hashCode())
        val ints = inputs.mapNotNull { b -> try { b.readFloat(); null } catch (e: Exception) { b.readInt().size } }
        val k = ints.firstOrNull() ?: 1
        for (b in inputs) {
            val n = try { b.readFloat().size } catch (e: Exception) {
                b.writeInt(IntArray(b.readInt().size) { it + 1 })
                continue
            }
            val v = if (n == 17 * k && ints.isNotEmpty()) {
                FloatArray(n) { i -> if (i % 17 <= i / 17 + 1) 0f else -30000f }
            } else {
                FloatArray(n) { rnd.nextGaussian().toFloat() }
            }
            b.writeFloat(v)
        }
    }

    /** Input n of `sig` from `dir/<sig>-i<n>.bin`, bit for bit: an int32 buffer takes the words as ints, a float
     * buffer as floats. A file whose size is not the buffer's is refused. */
    private fun readCase(inputs: List<TensorBuffer>, dir: File, sig: String) {
        inputs.forEachIndexed { n, b ->
            val f = File(dir, "$sig-i$n.bin")
            val words = readInts(f)
            val floats = try { b.readFloat() } catch (e: Exception) { null }
            val size = floats?.size ?: b.readInt().size
            require(size == words.size) { "$f has ${words.size} words, input $n of $sig takes $size" }
            if (floats != null) b.writeFloat(FloatArray(size) { java.lang.Float.intBitsToFloat(words[it]) })
            else b.writeInt(words)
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

    fun quote(s: String) = "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"") + "\""

    const val TAG = "litertbench"
}
