---
type: Research Finding
title: Other on-device TTS on Android
description: The on-device text-to-speech engines people use on Android, with size, Cantonese support, system-engine status, speed, licence and Play ratings read on 2026-11-12.
tags: [android, research, competition]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-11-12T11:45:00-07:00 }
stale_after: 2027-05-12T00:00:00-07:00
sources:
  - { id: voiceping, resource: "https://voiceping-landingpage-prod.pages.dev/en/blog/research-offline-tts-eval/", title: "VoicePing offline TTS evaluation (Galaxy S10, 4 threads, Feb 2026)" }
  - { id: play-google, resource: "https://play.google.com/store/apps/details?id=com.google.android.tts", title: "Speech Recognition & Synthesis on Google Play" }
  - { id: samsung-yue, resource: "https://sysapps.bayton.org/packages/com.samsung.SMT.lang_zh_hk_f00", title: "SamsungTTS Cantonese Voice 1 package" }
  - { id: espeak-fdroid, resource: "https://f-droid.org/en/packages/com.reecedunn.espeak/", title: "eSpeak NG on F-Droid" }
  - { id: espeak-langs, resource: "https://github.com/espeak-ng/espeak-ng/blob/master/docs/languages.md", title: "eSpeak NG languages" }
  - { id: rhvoice-play, resource: "https://play.google.com/store/apps/details?id=com.github.olga_yakovleva.rhvoice.android", title: "RHVoice on Google Play" }
  - { id: sherpa-apk, resource: "https://k2-fsa.github.io/sherpa/onnx/tts/apk-engine.html", title: "sherpa-onnx TTS engine APKs" }
  - { id: sherpa-hf, resource: "https://huggingface.co/csukuangfj/sherpa-onnx-apk/tree/main/tts-engine-new", title: "sherpa-onnx engine APK sizes" }
  - { id: sherpatts, resource: "https://f-droid.org/en/packages/org.woheller69.ttsengine/", title: "SherpaTTS on F-Droid" }
  - { id: voxsherpa-play, resource: "https://play.google.com/store/apps/details?id=com.CodeBySonu.VoxSherpa", title: "VoxSherpa TTS on Google Play" }
  - { id: voxsherpa-gh, resource: "https://github.com/CodeBySonu95/VoxSherpa-TTS", title: "VoxSherpa TTS README" }
  - { id: marmalade, resource: "https://f-droid.org/en/packages/app.marmalade.tts/", title: "Marmalade TTS on F-Droid" }
  - { id: supertonic-play, resource: "https://play.google.com/store/apps/details?id=com.brahmadeo.supertonic.tts", title: "Supertonic TTS on Google Play" }
  - { id: tobesaid-play, resource: "https://play.google.com/store/apps/details?id=ai.lookbe.tts", title: "ToBe SAID on Google Play" }
  - { id: vocalizer-play, resource: "https://play.google.com/store/apps/details?id=es.codefactory.vocalizertts", title: "Vocalizer TTS on Google Play" }
  - { id: kokoro, resource: "https://huggingface.co/hexgrad/Kokoro-82M", title: "Kokoro-82M model card" }
  - { id: voicebag, resource: "https://github.com/Renakoni/VoiceBag", title: "VoiceBag README, mobile benchmarks (Xiaomi 14), read 2026-12-04" }
  - { id: arm-qwen3, resource: "https://huggingface.co/Arm/qwen3-tts-0-6b-base-mix-precision", title: "Arm Qwen3-TTS 0.6B mixed-precision model card, read 2026-12-04" }
  - { id: swift-qwen3, resource: "https://atomgradient.github.io/swift-qwen3-tts", title: "Swift/MLX Qwen3-TTS benchmarks on Apple silicon, read 2026-12-04" }
  - { id: phonon, resource: "https://gradium.ai/blog/release-phonon-open-weight", title: "Phonon open-weight release (2026-10-20)" }
  - { id: neutts-2e, resource: "https://huggingface.co/qualcomm/NeuTTS-2E", title: "Qualcomm AI Hub NeuTTS-2E model card, read 2026-12-04" }
  - { id: apple-tts, resource: "https://machinelearning.apple.com/research/audio-synthesis-diffusion-transformers", title: "Apple ML research: audio synthesis with diffusion transformers (Jul 2026)" }
---
# Method

A research pass on 2026-11-12, cross-checked where marked:
- Ratings and install counts come from each public Google Play listing (en-US), read that day.
- Sizes and licences come from F-Droid listings and project pages.
- Speeds come from one published benchmark on a Galaxy S10 (4 threads) and from developers' own tables.

The Play ratings for Google, RHVoice, VoxSherpa, Supertonic, ToBe SAID and Vocalizer were re-read from the saved
pages before this was written. "Unverified" means no source was found, not that the thing is absent.

The package id `com.k2fsa.sherpa.onnx.tts.engine` on Play belongs to an unrelated app. sherpa-onnx itself
distributes its engine APKs on GitHub and Hugging Face.

# Comparison

| Engine | Model or download | Cantonese offline | System TTS engine | Speed (RTF; lower is faster) | Licence | Rating (Play, 2026-11-12) |
|---|---|---|---|---|---|---|
| Google Speech Recognition & Synthesis | unverified | Cantonese (HK) is supported; an offline voice is unverified | yes | unverified | proprietary | 4.0, 4.37M reviews, 10B+ installs[^play-google] |
| The device's system TTS on a Galaxy S10 (the benchmark's "Android System TTS", engine not named; likely Samsung's) | built in | not tested | yes | 0.058; a whole utterance in 440 ms (median)[^voiceping] | proprietary | not applicable |
| Samsung TTS | Cantonese voice pack about 69.5 MB[^samsung-yue] | yes, Galaxy only | yes | unverified | proprietary | preinstalled; not on Play |
| eSpeak NG | 9 MiB APK[^espeak-fdroid] | lists `yue`, quality undocumented[^espeak-langs] | yes | unverified (formant synthesis, fast) | GPL-3.0+ | F-Droid only |
| RHVoice | 15 MiB plus voices | no | yes | "begin talking instantly"[^rhvoice-play]; no figure | GPL-3.0+ | 3.1, 1.84K reviews, 100K+ installs[^rhvoice-play] |
| sherpa-onnx engine APKs (Piper, VITS, Matcha, Kokoro) | 41 to 343 MiB per APK; Cantonese VITS 121 MB[^sherpa-hf] | yes, a VITS Cantonese APK[^sherpa-apk] (model licence unverified) | yes | Piper 0.077, Matcha 0.135, Kokoro 1.1 to 2.4[^voiceping] | Apache-2.0 code, per-model licences | GitHub and Hugging Face only |
| SherpaTTS | 86 MiB plus a model[^sherpatts] | unverified | yes | unverified | GPL-3.0 | F-Droid only |
| VoxSherpa TTS (Kokoro, Piper, Supertonic, cloning) | about 500 MB free recommended[^voxsherpa-gh] | no | yes | Kokoro 20 to 40 s per minute of audio on a flagship (RTF about 0.3 to 0.7)[^voxsherpa-gh] | GPL-3.0 | 4.0, 113 reviews, 10K+ installs[^voxsherpa-play] |
| Marmalade TTS (Kokoro, Pocket TTS) | 106 MiB plus on-demand engines[^marmalade] | no | yes | unverified | GPL-3.0+ | F-Droid only |
| Supertonic TTS | unverified | unverified | yes | "minimal latency" (no figure) | unverified | 4.7, 77 reviews, 5K+ installs[^supertonic-play] |
| ToBe SAID | English built in, more downloadable | unverified | yes | unverified | unverified | 4.5, 68 reviews, 5K+ installs[^tobesaid-play] |
| Code Factory Vocalizer | paid voice packs | yes, Cantonese (HK) for purchase | yes | unverified | proprietary | 2.8, 9.31K reviews, 1M+ installs[^vocalizer-play] |
| **ggtts (this track)** | **2.3 to 2.5 GB, user-supplied** | **yes: a Hong Kong Cantonese Qwen3-TTS voice** | **yes, in PR 235, not yet merged (declares `LATENCY_VERY_HIGH`)** | **7 (Qwen3-TTS) and 12 (Kitten-TTS 2) on a Galaxy Z Fold5** | Apache-2.0 code; models' own licences | not published |

# What it shows

- **No shipping Android TTS runs a model of 1B parameters or more.** Kokoro-82M is the largest in common use, and
  on a Galaxy S10 it already runs slower than real time.[^voiceping][^kokoro] ggtts's engines are 1.4B (Kitten-TTS 2,
  ternary) and 1.7B (Qwen3-TTS) parameters.
- **Offline Cantonese is scarce.** It is confirmed only in Samsung's OEM pack, Code Factory's paid voice and
  sherpa-onnx's VITS APK. eSpeak NG lists `yue`, with undocumented quality.
- **No engine here publishes a time to first audio.** The one benchmark times whole utterances: a median of 440 ms
  for the device's system TTS, and 8.2 s and 15.3 s for Kokoro, on a Galaxy S10.[^voiceping] ggtts on a phone takes
  tens of seconds before its first chunk plays ([limitations](/research/limitations.md)), more than the whole
  utterance takes on the slowest of them.
- **Almost every app is a system TTS engine** (an Android `TextToSpeechService`), so screen readers and other apps
  can use it. ggtts becomes one with PR 235 (open), with its voices declared as very high latency.

# Update 2026-12-04: large TTS models measured on phones

A second pass, asking one question: does any TTS of 0.5B parameters or more run at or faster than real time (RTF at or
below 1) on a phone? It covered research papers and preprints, open-source projects, and phone and chip vendors. Every
row comes from a page that was opened, and every figure is the publisher's own; none was reproduced here.

| Model | Size | Phone (SoC) | Precision | RTF | Who measured |
|---|---|---|---|---|---|
| Qwen3-TTS 0.6B Base, in the VoiceBag app | 0.6B | Xiaomi 14 (Snapdragon 8 Gen 3) | Q4_K_M talker on 4 CPU threads; codec on Vulkan, or Hexagon NPU added | GPU: 1.105 short, 0.781 long. GPU+NPU: 0.991 short, 0.707 long. Warm, no reference clip: 0.799 / 0.651, first PCM 0.31 to 0.32 s | the project, mean of 10 warm runs[^voicebag] |
| CosyVoice3 0.5B, VoxCPM 1.5, Ming-TTS 0.5B, in VoiceBag | 0.5B (VoxCPM size not stated) | Xiaomi 14 | mixed | CosyVoice3 0.61 to 0.73; VoxCPM 1.5 0.46 to 0.87; Ming-TTS 0.57 to 1.82 | the project[^voicebag] |
| Qwen3-TTS 0.6B Base, Arm | 0.6B | vivo X300, one CPU core with SME2 | talker and code predictor Q8_0, decoder TFLite fp16 | 1.394 | Arm, 30 runs after 5 warm-ups[^arm-qwen3] |
| Qwen3-TTS, about 1.7B, Swift/MLX | about 1.7B | Apple silicon, not a phone | bf16, 4-bit | 0.68 to 0.74 | the project[^swift-qwen3] |
| NeuTTS-2E (Qwen3 LM backbone) | 236M | Snapdragon 8 Elite Gen 5 NPU | float | no RTF; 17 to 38 ms per token | Qualcomm[^neutts-2e] |
| Phonon | 31M / 40M | Snapdragon 8 Elite Gen 5 | q8 | about 0.04 ("24x faster than real time") | the vendor[^phonon] |
| **ggtts, Qwen3-TTS 1.7B, HK Cantonese** | **1.7B** | **Galaxy Tab S9 and Z Fold5 (Snapdragon 8 Gen 2)** | **Q4_0 talker, LiteRT GPU fp16 codec** | **app 1.16 to 1.36 (S9) and 1.29 (Fold5); command line with the batched scheduler 0.71 (S9)** | **this project** |

What it shows:
- **At 0.5B to 0.6B, real time on a phone is done.** VoiceBag runs Qwen3-TTS 0.6B, the same architecture as ggtts's
  model at a third of its size, under RTF 1 on long passages on a Snapdragon 8 Gen 3. Its short sentences reach 1 only
  with the NPU.[^voicebag]
- **At 1B or more, no phone measurement was found.** The one 1.7B-class Qwen3-TTS under RTF 1 runs on Apple silicon,
  not a phone.[^swift-qwen3] Apple's "1B activation size" for Siri's expressive voices is its language model, and its
  16x real-time figure is for the detokenizer alone.[^apple-tts] Google, Samsung, Huawei, Honor, Xiaomi and MediaTek
  publish no TTS parameter counts, so a hidden large model cannot be ruled out; nothing public shows one.
- **So a 1.7B TTS under RTF 1 on a phone app would be the first found.** ggtts's command line reaches 0.71 on a Tab S9
  with the batched scheduler, on an older SoC than VoiceBag's. The app does not yet: it reads at 1.16 to 1.36.
- **First audio is where the peers lead.** VoiceBag reports its first PCM at about 0.3 s, warm, with no reference clip,
  timed from the start of inference rather than a tap (about 1.5 s with a reference clip). ggtts's app gives first
  audio 14 to 18 s after Speak on a story at its defaults.
- **Cantonese is still absent** from every large model's phone demo found; Google's ML Kit GenAI TTS lists no Chinese
  variant.

Not covered: sherpa-onnx, MLC-LLM, ExecuTorch and MNN benchmarks (none surfaced), Reddit and GitHub threads, and
conference papers read directly. Several leads were search snippets only and are left out: a second Arm page whose
"1.2x" metric is ambiguous, a news summary of it, and a LiteRT community figure (1.24 to 1.29 on a Galaxy S26). A
paper with phone numbers could have been missed.
