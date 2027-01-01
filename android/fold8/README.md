# ggtts Fold Lab 0.5.0

Fold8 CPU inference pilot for [#1506](https://github.com/dandelion-love/ggtts/issues/1506) and [#1507](https://github.com/dandelion-love/ggtts/issues/1507). The app interprets fixed Cantonese passages. Speech playback, live TTS contention and GitHub submission belong to later stories. There is no background report upload.

## Audiobook direction

Install the signed Fold Lab update and keep the existing d1-omni-600M Q8_0 weights. Save your previous report. Select **Audiobook direction · 12 pairs** and keep the app in front. Open **Inspect case results** to compare the model, rules and editorial reference. Use **Review & save JSON** once for the full 24-line report.

Each pair repeats one Cantonese line in different scenes. The five independent questions share one batched CPU call per line. They estimate speaker identity, pace, volume, pause **before** the target, and whether the line tells, asks or urges. The input consists only of preceding context and the target. Unknown speaker counts as a miss on these named or narrated cases.

The provisional ggtts-fold-direction/1 JSON includes bounded predictions, controls and timings. The direction section counts correct lines per axis. For changed_pairs only, model_pairs and rules_pairs count how often both readings match. Intent stays fixed within each pair, so only line accuracy applies there. No text, model prose, or audio is exported. Use `./test-inference.sh direction` to run the same JNI path on host.

D01–D24 are original synthetic Cantonese examples under the repository license. Columns in assets/direction-v1.tsv are ID, context, target and five labels in the order above. Labels are subjective, especially pauses and pace. The same author wrote the examples and cue rules. Punctuation directly signals most intents. This is an exploratory engineering check. Test independently labelled natural passages and listen to rendered speech before drawing conclusions about immersion.

## Test hybrid routing on Fold8 (#1524)

Install the signed update over the existing Fold Lab app. Save any previous report before starting. Use **Fresh 24 · hybrid or d1** with d1-omni-600M Q8_0. Choose **d1 only**, then **Review & save JSON**. Repeat with **Hybrid** and save a second file. Leave the phone in the same charging and fold state. If repeating, cool down and reverse the order.

Both arms use the original emotion-only question. Hybrid bypasses inference for an explicit speech tag immediately preceding a quotation. Unmatched lines go to d1. Both reports include the same tag control with neutral fallback. The older Rules score is a separate, narrower control. B31–B54 are original synthetic dialogue with five single-label examples per class and four ambiguous examples scored separately. The same author designed the rules and examples. These exploratory results need independent labels and more natural prose.

The provisional ggtts-fold-hybrid/1 export includes routing, per-row route and tag_control, model_calls, skipped, and scores. Median time mixes rule and model rows. Use decision_ms, the sum of inference_ms across rows, for total decision work and inspect verify_ms and load_ms separately. Loading is still required. No end-to-end playback measurement is implied. Run `./test-inference.sh hybrid` with the host environment below for both arms.

Optional **Prepare character voices** uses an installed LFM3 or MiniCPM5 model with fixed fictional notes for three characters. Run twice to compare first preparation and reuse. The cache key includes the build revision, model digest and full character prompt. Profiles stay local. This exercise uses a sample cast, with no automatic book import, speech synthesis or upload.

## Test prompt changes with one saved report

Open **Compare prompts · d1-600M** after installing the 600M model. Choose **24 cases** for 96 emotion decisions. The four-case option is for a quick wiring check. Each case rotates which variant runs first. Stay in the app and save the report before another run. **Run a model** still runs the original five questions.

| Arm | Name | Change |
|---|---|---|
| 0 | Original | The 0.2.0 English question and answer choices |
| 4 | Focused | Ask about the target speaker, narration and negation with more specific options |
| 5 | Four examples | Add four labelled Cantonese cues to arm 4, leaving the options unchanged |
| 7 | Cue translation | A small handwritten dictionary supplies an English stage direction when recognized. The model still chooses the emotion |

Compare 4 against 5 to isolate the examples. Arm 7 is rule-assisted and can miss indirect cues or misread negation. None of these variants gets a reference label, case ID or earlier model decision as input. We have already examined the original 24 results. These comparisons are exploratory, and the dictionary in particular needs a fresh evaluation before deployment.

The ggtts-fold-prompts/1 export groups all arms for each completed case. It reports median inference time by arm and removes speaker metrics for emotion-only models. The rule and neutral controls retain their own speaker scores. Prompt comparisons only compute emotion, without the four additional sequences used by the original benchmark. Compare timings within this mode. Host runs use fixed arm order and can be affected by unrelated CPU work.

Reproduce with Python 3.11+ and the environment below. After configuring the host build, run:

```sh
cmake --build build/host --target check_prompts
python3 test/compare_prompts.py build/host/check_prompts "$MODEL_DIR/d1-omni-600M-Q8_0.gguf" tune > tuning.json
python3 test/compare_prompts.py build/host/check_prompts "$MODEL_DIR/d1-omni-600M-Q8_0.gguf" held > comparison.json
./test-inference.sh prompts
```

## On your Fold8

1. Open the signed APK in My Files. Update **ggtts Fold Lab** if an older test version is installed. The package is `dev.ggtts.fold8`. The regular ggtts reader and its files are separate.
2. Choose **Get or manage models**. Start with **d1-omni-600M-Q8_0**. Allow notifications for transfer progress. Download over Wi-Fi or import the matching GGUF from the document picker. The app verifies length and SHA-256 before installation. Existing Fold Lab model files can be reused. No vision or audio projectors are required.
3. When verification completes, tap **Run a model**, choose the installed file and select **4 cases**. Keep the app open. Review the predicted delivery in **Inspect case results**. The two controls can also run without a model.
4. Use **Review & save JSON** before starting another run. Choose your own file location. Repeat with **24 cases**. Save each report separately. You can share these files manually. Generated descriptions and speaker names stay in local app storage and do not appear in the export. The JSON includes the device model and Android API level.
5. Try **MiniCPM5-1B** or **LFM3-1.7B** to see generated Cantonese descriptions. For a fair comparison keep charging, temperature, background apps and screen state similar. The app never loads two models together.
6. To stop a run, tap **Cancel run**. If the app restarts after an interruption, save the partial report before retrying. Delete a model through its file menu to recover space. Removing Fold Lab deletes private app files. Saved external JSON remains.

## Model choices

| Model | Download (decimal) | Output |
|---|---:|---|
| [d1-omni-600M Q8_0](https://huggingface.co/LiquidAI/d1-omni-600M-GGUF) | 407 MB | One batched pass, five decisions |
| [d1-2B Q4_K_M](https://huggingface.co/LiquidAI/d1-2B-GGUF) | 1,100 MB | One scoped pass, five decisions |
| [LFM3-1.7B QAD Q4_0](https://huggingface.co/LiquidAI/LFM3-1.7B-GGUF) | 1,050 MB | Structured decision and voice description |
| [MiniCPM5-1B Q4_K_M](https://huggingface.co/openbmb/MiniCPM5-1B-GGUF) | 688 MB | Structured decision and voice description |
| [MiniCPM5-2B Q4_K_M](https://huggingface.co/openbmb/MiniCPM5-2B-GGUF) | 1,561 MB | Structured decision and voice description |

Exact weight pins are in assets/models.json. The APK contains the runtime and fixtures only. Read the model licences before downloading. The app requests additional space for file transfer, and RAM usage can exceed the weight size.

## Read the numbers

See [the fixture protocol](test/interpretation.md). The quick check uses four cases from the full 24. Run each model separately. Controls use the same cases. Labels are editorial and the fixture set is small. A high score does not establish listening quality. No thresholds have been calibrated for production steering.

- The provisional ggtts-fold-inference/1 report separates verification, load and inference. Verification reads the file and can warm the OS cache. Load includes session initialization and excludes verification. First inference can still incur lazy allocation. The median includes the first case. These runs do not measure cold disk speed.
- All models use four CPU threads. d1 reports forward time and confidence using the model-specific choice readout. Intensity is a three-level choice. Confidence values are not interchangeable across architectures.
- Generative models use a single user turn, thinking disabled, greedy grammar-constrained decoding and a 96-token output bound. The hint describes delivery only. Rejected or truncated hints count as abstentions. No generated text is executed. Times include prefill, first output token and subsequent decode. A 120-second generation deadline is checked cooperatively.
- max_case_end_pss_kib is the largest process PSS sample after a case. Transient allocation peaks can be higher. The app samples after timing inference. The current results do not include battery draw or simultaneous TTS playback.

## Rebuild

Use a Linux x86-64 host with a JDK, Bash, CMake, Ninja, platform 35, build tools 35.0.0 and NDK r28c. Set ANDROID_HOME and ANDROID_NDK_HOME. This standalone Android SDK app uses static CPU libraries and a single JNI shared object targeting arm64-v8a with Armv8.2 FP16 and dot product. Use a compatible phone. The shared object is linked for 16 KiB pages.

Run from android/fold8. Use a test keystore outside the repository. Set LAB_KEYSTORE to its path and LAB_PASS to the password, with one signing key using the same password. To create a new test key, run the keytool line once. Changing signers requires uninstalling the old test app after exporting any reports.

```sh
export LLAMA_DIR="$HOME/llama-fold"
git clone https://github.com/ggml-org/llama.cpp.git "$LLAMA_DIR"
git -C "$LLAMA_DIR" checkout 6515fc4bd96fbd8631027319b1a6be75eb0bf7d9
export LAB_KEYSTORE="$HOME/fold-lab.p12"
keytool -genkeypair -keystore "$LAB_KEYSTORE" -alias lab -keyalg RSA -keysize 3072 -validity 3650 -dname 'CN=Fold Lab Local Test'
read -rsp 'Test store password ' LAB_PASS
export LAB_PASS
./build.sh
unset LAB_PASS
```

Optional overrides include ECJ for the Eclipse compiler jar, ANDROID_JAR, BUILD_TOOLS and JOBS. The APK contains source digests, the local revision and the runtime revision. Outputs include build/ggtts-fold-lab.apk, its SHA-256 and the manifest dump. The APK uses the MIT-licensed llama.cpp and nlohmann/json. Their licences are included in assets.

For host tests set JSON_JAR to the org.json 20240303 jar. For real inference also set JNI_INCLUDE to the JDK include directory, MODEL_DIR to a directory containing the pinned files under the exact filenames, and LLAMA_DIR as above. The hybrid harness uses four threads. Run `./test-inference.sh cast` for a two-thread LFM3 check of the constrained tone, pitch and resonance phrases. It runs the same JNI adapter with the host CPU build. It cannot verify the phone ABI, performance, lifecycle or permissions.

```sh
./test.sh
./test-inference.sh 0 1 2 3 4
```

See [independent host evaluation](test/EXTERNAL.md) for the CPED and novel protocols.
