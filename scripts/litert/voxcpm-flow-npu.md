# VoxCPM2 LocDiT on Qualcomm HTP

This bench-only probe replays one production flow-head call at a time. It uses the existing Android LiteRT bench with Qualcomm HTP, CPU fallback disabled, and the same graph and inputs on the CPU. A pass establishes one guided LocDiT invocation's feasibility. End-to-end synthesis speed and audio parity require separate measurements.

## Collect the native reference and export

Use the same VoxCPM2 F16 or F32 GGUF for both commands. The export refuses quantized LocDiT tensors. Keep the model, trace, and export hashes with the evidence, and record the revision and exact commands.

```sh
cargo build --offline --release -p ggtts-voxcpm --features ggml --example voxcpm_flow_trace
target/release/examples/voxcpm_flow_trace MODEL.gguf 'ä½ å¥½ã€‚' trace.f32 --seed 20261218 --threads 4 --max-calls 27
python scripts/litert/voxcpm_flow_export.py MODEL.gguf flow.tflite --rows 1 --check trace.f32
python scripts/litert/voxcpm_flow_parity.py flow.tflite trace.f32 --solve
python scripts/litert/voxcpm_flow_parity.py flow.tflite trace.f32 --plant
python scripts/litert/voxcpm_flow_npu_case.py prepare trace.f32 case-0 --call 0
python scripts/litert/voxcpm_flow_npu_case.py prepare trace.f32 plant-0 --call 0 --plant
```

Also prepare calls 8, 13, and 26 the same way under case-8, case-13, and case-26. The first patch occupies calls 0–8. The case files use the export signature's tensor numbering (args_0 through args_3 and output_0 through output_1). The matched CPU readback tests those bindings, including the equal-sized noisy and previous patches. Planting reverses the noisy patch's four frames and retains the native reference.

## Qualify a device

Use the isolated APK and serial-specific shell procedure already documented in [the Qualcomm bench](../../docs/android/knowledge/research/npu-verify-on-the-phone.md), with LiteRT 2.4.1, QNN 2.52.0, and a supported device. Samsung Fold5 and Tab S9 have already exercised this build on Snapdragon 8 Gen 2. A Fold3 is Snapdragon 888 (SM8350), which is absent from [Google's documented Qualcomm SoCs](https://developers.google.com/edge/litert/next/qualcomm). It cannot substitute for the supported-device run.

Build and install the isolated bench only under the existing benchmarking authorization. Run these host commands from the checkout after setting SERIAL and placing flow.tflite and the case directories in this directory. Use a fresh remote directory name each round to keep outputs distinct.

```sh
mkdir -p target/npu-1290/empty
gradle --offline -p android -Pggtts.litertBench=true -Pggtts.litertNpu=true \
  -Pggtts.jniLibs="$PWD/target/npu-1290/empty" -Pggtts.meta="$PWD/target/npu-1290/empty" \
  :litert-bench:assembleDebug
adb -s "$SERIAL" install android/litert-bench/build/outputs/apk/debug/litert-bench-debug.apk
D=/data/local/tmp/voxcpm-1290-round1
adb -s "$SERIAL" shell mkdir "$D"
adb -s "$SERIAL" push flow.tflite case-0 case-8 case-13 case-26 plant-0 "$D/"
adb -s "$SERIAL" shell
```

Run inside that device shell:

```sh
D=/data/local/tmp/voxcpm-1290-round1
APK=$(pm path ggtts.litertbench.npu | cut -d: -f2)
L=$(dirname "$APK")/lib/arm64
export LD_LIBRARY_PATH="$L" ADSP_LIBRARY_PATH="$L" CLASSPATH="$APK"
for CASE in case-0 case-8 case-13 case-26 plant-0; do
  for ACCEL in cpu npu; do
    app_process /system/bin ggtts.litertbench.Main libs="$L" \
      model="$D/flow.tflite" accel="$ACCEL" htp=burst signatures=r1g threads=4 runs=20 \
      inputs="$D/$CASE" out="$D/$CASE/out" tag="$ACCEL" 2>&1 |
      tee "$D/$CASE/$ACCEL.shell.log"
  done
done
exit
```

Pull the run directory with `adb -s "$SERIAL" pull "$D" .` and retain the corresponding, timestamped logcat. Reverse the CPU/NPU order in a second round and use a distinct round id throughout. The ordinary signature path does one warm-up invocation. Read each report for errors because the shell bench also writes JSON on failure. Record the device, SoC, Android build, HTP mode, temperature, artifact pins and SHA-256 hashes.

Numerical acceptance needs both readback outputs. HTP proof additionally needs Qualcomm compiler/dispatch evidence that the invoked r1g graph was assigned in full to HTP and successfully executed, with fallback disabled. Record selected versus total operations and partitions where logged. The JSON's accel field alone only records the request. A skipped or rejected run, partial delegation, or missing backend evidence yields no NPU speed reading.

After copying the two output files per invocation back, verify each arm:

```sh
python scripts/litert/voxcpm_flow_npu_case.py verify trace.f32 CPU_OUTPUT_DIR --call 0 --tag cpu
python scripts/litert/voxcpm_flow_npu_case.py verify trace.f32 NPU_OUTPUT_DIR --call 0 --tag npu
python scripts/litert/voxcpm_flow_npu_case.py verify trace.f32 PLANTED_OUTPUT_DIR --call 0 --tag npu --plant
```

The default gate is 0.01 maximum absolute error, consistent with the existing host flow parity gate, plus 1% relative L2 error per velocity. Both real outputs must pass, and each planted output must fail. Compare warm invocation wall times in alternating CPU/NPU rounds only after parity. Report initialization separately. The bench prepares its input buffers once, so wall time here excludes re-packing each solver call's inputs and consuming outputs. Measure those costs and replay full patches with backend-produced intermediate states before proposing integration. If NPU compilation succeeds and parity fails, grouped-query attention's K/V expansion is the first cut to inspect, based on the prior Qualcomm bench.


## Host evidence for issue 1290

On WSL Ubuntu, the native trace command above generated 4 audio patches and 36 flow calls and retained the first 27 calls. The fresh F32 LiteRT export used litert-torch 0.9.1 and gguf 0.19.0. Host readback used ai-edge-litert 2.1.5 with XNNPACK (4 threads).

| Artifact | SHA-256 |
| --- | --- |
| Source F16 GGUF | cd6f8aa2f8c4117a5dba199ccc3d56fca3aa27ca0ced58cf0eda0c69e6f7c1b0 |
| Native trace | d5e9bf14bd880d5ad244e4553d66eec4be6375f2f6b324346ffff6bf576d6743 |
| F32 export, 840,039,936 bytes | d7cfbc44be537470fb15196130a76acca471b42ff5d3b7e3fa143757778e119c |

The host interpreter consumed the case files by signature name and checked both output files against the native trace. Calls 0, 8, 13, and 26 passed, with maximum absolute error 0.002553 and relative L2 at most 0.000466. The frame-reversal plant at call 0 failed on both velocities (maximum absolute error above 3.65 and relative L2 above 1.39). The full host checker measured all 27 calls within 0.00441 absolute and three iterative patches within 0.00238. All 27 planted calls exceeded 0.01. Run the offline regressions with `python scripts/litert/test_voxcpm_flow_npu_case.py`.

This host run establishes float32 graph parity, checks the binary case inputs and output mapping against the host interpreter, and measures the planted defect on the same graph. Android buffer order is subject to the Android CPU control. HTP compilation, delegation, numerical parity, and latency are pending a supported-device run.
