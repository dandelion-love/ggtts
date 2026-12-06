package ggtts.stateprobe

import com.google.ai.edge.litert.Accelerator
import com.google.ai.edge.litert.CompiledModel
import com.google.ai.edge.litert.Environment
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

object Main {
    @JvmStatic fun main(args: Array<String>) {
        val root = File(args[0]); val modelPath = args[1]
        val bytes = File(root, "full.bin").readBytes()
        val raw = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN).asIntBuffer()
        val codes = IntArray(raw.remaining()); raw.get(codes)
        require(codes.isNotEmpty() && codes.size % 16 == 0) { "expected whole 16-code frames" }
        val frames = codes.size / 16
        val env = Environment.create(emptyMap())
        val opts = CompiledModel.Options(Accelerator.GPU, Accelerator.CPU).apply {
            gpuOptions = CompiledModel.GpuOptions(null,null,null,CompiledModel.GpuOptions.Precision.FP16,null,null,null,null,null,null,null,null,null,null,null)
            cpuOptions = CompiledModel.CpuOptions(4,null,null)
        }
        val model = CompiledModel.create(modelPath, opts, env)
        val sig="b16"
        val inputNames=(0..38).map { "args_$it" }.sorted()
        val outputNames=(0..37).map { "output_$it" }.sorted()
        val ins=inputNames.associateWith { model.createInputBuffer(it,sig) }
        val outs=outputNames.associateWith { model.createOutputBuffer(it,sig) }
        val initial=mutableMapOf<Int,FloatArray>()
        for(i in 2..38) {
            val b=ByteBuffer.wrap(File(root,"state-$i.bin").readBytes()).order(ByteOrder.LITTLE_ENDIAN).asFloatBuffer()
            val data=FloatArray(b.remaining()); b.get(data); initial[i]=data; ins.getValue("args_$i").writeFloat(data)
        }
        val audio=ArrayList<Float>(); val start=System.nanoTime()
        for(pos in 0 until frames step 16) {
            if(args.size>2 && args[2]=="reset") for(i in 2..38) ins.getValue("args_$i").writeFloat(initial.getValue(i))
            val input=IntArray(16*16)
            for(f in 0 until 16) for(c in 0 until 16) if(pos+f<frames) input[c*16+f]=codes[(pos+f)*16+c]
            ins.getValue("args_0").writeInt(input); ins.getValue("args_1").writeInt(intArrayOf(pos))
            val t=System.nanoTime()
            model.run(ins,outs,sig)
            val samples=outs.getValue("output_0").readFloat(); val actual=minOf(16,frames-pos)
            for(j in 0 until actual*1920) audio.add(samples[j])
            for(i in 2..38) ins.getValue("args_$i").writeFloat(outs.getValue("output_${i-1}").readFloat())
            println("block=$pos elapsed_ms="+((System.nanoTime()-t)/1e6))
        }
        val data=ByteBuffer.allocate(audio.size*4).order(ByteOrder.LITTLE_ENDIAN)
        audio.forEach { data.putFloat(it) }; File(root,if(args.size>2 && args[2]=="reset") "state-reset-gpu.f32" else "state-gpu.f32").writeBytes(data.array())
        println("total_ms="+((System.nanoTime()-start)/1e6)+" samples="+audio.size)
        ins.values.forEach { it.close() }; outs.values.forEach { it.close() }; model.close(); env.close()
    }
}
