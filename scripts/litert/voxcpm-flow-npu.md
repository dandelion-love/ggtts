# VoxCPM2 LocDiT on Qualcomm HTP

This bench-only probe replays one production flow-head call at a time. It uses the existing Android LiteRT bench with Qualcomm HTP, CPU fallback disabled, and the same graph and inputs on the CPU. A pass establishes one guided LocDiT invocation's feasibility. End-to-end synthesis speed and audio parity require separate measurements.

## Collect the native reference and export

Use the same VoxCPM2 F16 or F32 GGUF for both commands. The export refuses quantized LocDiT tensors. Keep the model, trace, and export hashes with the evidence, and record the revision and exact commands.

```sh
cargo build --offline --release -p ggtts-voxcpm --features ggml --example voxcpm_flow_trace
target/release/examples/voxcpm_flow_trace MODEL.gguf '你好。' trace.f32 --seed 20261218 --threads 4 --max-calls 27
python scripts/litert/voxcpm_flow_export.py MODEL.gguf flow.tflite --rows 1 --check trace.f32
python scripts/litert/voxcpm_flow_parity.py flow.tflite trace.f32 --solve
python scripts/litert/voxcpm_flow_parity.py flow.tflite trace.f32 --plant
python scripts/litert/voxcpm_flow_npu_case.py prepare trace.f32 case-0 --call 0
python scripts/litert/voxcpm_flow_npu_case.py prepare trace.f32 plant-0 --call 0 --plant
```

Also prepare middle and later calls from the trace, including a call after the first patch. The case files use the export signature's tensor numbering (args_0 through args_3 and output_0 through output_1). The matched CPU readback tests those bindings, including the equal-sized noisy and previous patches. Planting reverses the noisy patch's four frames and retains the native reference.

## Qualify a device

Use the isolated APK and serial-specific shell procedure already documented in [the Qualcomm bench](../../docs/android/knowledge/research/npu-verify-on-the-phone.md), with LiteRT 2.4.1, QNN 2.52.0, and a supported device. Samsung Fold5 and Tab S9 have already exercised this build on Snapdragon 8 Gen 2. A Fold3 is Snapdragon 888 (SM8350), which is absent from [Google's documented Qualcomm SoCs](https://developers.google.com/edge/litert/next/qualcomm). It cannot substitute for the supported-device run.

Use model=flow.tflite, signatures=r1g, inputs=CASE, warm=20, runs=20, and a distinct output directory for each call and each original or planted arm. Use accel=cpu tag=cpu and accel=npu tag=npu. Save stderr/logcat with the Qualcomm compiler and HTP execution evidence, and retain the bench JSON and both returned tensors. Record the device, SoC, Android build, HTP mode, temperature, pins and SHA-256 hashes. The NPU arm must report full delegation and successful invocation with fallback disabled. A skipped, rejected, or partially delegated run yields no NPU speed reading.

After copying the two output files per invocation back, verify each arm:

```sh
python scripts/litert/voxcpm_flow_npu_case.py verify trace.f32 CPU_OUTPUT_DIR --call 0 --tag cpu
python scripts/litert/voxcpm_flow_npu_case.py verify trace.f32 NPU_OUTPUT_DIR --call 0 --tag npu
python scripts/litert/voxcpm_flow_npu_case.py verify trace.f32 PLANTED_OUTPUT_DIR --call 0 --tag npu --plant
```

The default gate is 0.01 maximum absolute error, consistent with the existing host flow parity gate, plus 1% relative L2 error per velocity. Both real outputs must pass, and each planted output must fail. Compare warm invocation wall times in alternating CPU/NPU rounds only after parity. Report initialization separately. The bench prepares its input buffers once, so wall time here excludes re-packing each solver call's inputs and consuming outputs. Measure those costs and replay full patches with backend-produced intermediate states before proposing integration. If NPU compilation succeeds and parity fails, grouped-query attention's K/V expansion is the first cut to inspect, based on the prior Qualcomm bench.
