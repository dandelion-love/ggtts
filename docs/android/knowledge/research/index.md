# Research

* [Where a Kitten-TTS 2 generation step goes](/research/kitten-step-profile.md) - products, head and V-cache copying each about a third or a fifth; TQ1_0 is slow on the phone from its kernel, not its padding; a head for 6,571 rows is exact on 44 lines and about 1.2x faster
* [ggml's ARM dot-product and matrix features on a phone](/research/arm-features-on-the-phone.md) - built for armv8.6-a, the released TQ1_0 LM is 1.23x faster with identical audio; needs run-time variants to ship
* [The Qwen3-TTS codec decoder on LiteRT](/research/litert-codec.md) - Google's recipe exports it; decoded a chunk at a time it matches ggml within 0.0024 RMS, in Google's 25-frame windows it does not; one 231 MB fp16 file serves 64 to 192 frames
* [The LiteRT codec decoder on a phone](/research/litert-codec-on-the-phone.md) - on a Fold5 LiteRT's CPU decodes about 1.7x faster than ggml's with the same audio; its GPU is about 5.5x faster again but gives wrong audio
* [Why LiteRT's GPU decoded the codec wrong, and the export that fixes it](/research/litert-gpu-codec-fix.md) - a broadcast multiply in the ConvNeXt blocks and float-minimum attention masks; rewritten, the GPU at fp32 matches ggml and is 2.5 to 2.9x faster than LiteRT's CPU
* [The code predictor's k-row verify on LiteRT, on a phone](/research/litert-verify-on-the-phone.md) - LiteRT's CPU verify is flat to 8 rows but its one row is twice ggml's, so speculative codebooks still do not pay; the GPU is slower than both
* [Where a 1.7B frame's time goes on the phone](/research/cp-frame-on-the-phone.md) - per second of audio the 1.7B q8_0 spends about 0.5 s in the talker, 0.8 to 1.0 s in the code predictor and 1.0 to 1.2 s in the decoder; the predictor's step is not bound by weight reads, and on q8_0 one thread runs it faster than four on the S9
* [The Qwen3-TTS talker on LiteRT, on a phone](/research/litert-talker-on-the-phone.md) - on a Tab S9 no LiteRT export of the 0.6B talker steps faster than ggml q8_0 (16.4 ms); only fp16 matches torch, at 56 ms on the CPU and 33.7 ms on the GPU, where 8 rows cost what 1 does
* [ggtts renders with the LiteRT codec decoder on a phone](/research/litert-codec-in-ggtts.md) - `load.codec_runtime litert-cpu` on a Fold5: the decoder about 1.5x faster than ggml's with the same codes, RTF 2.3 against 2.9; peak memory 3.80 GB against 3.28 with XNNPACK's weight cache, 4.6 without
* [Kitten-TTS 2's memory, and the released TQ1_0 model on a phone](/research/kitten-memory-and-tq1.md) - TQ1_0 saves 195 MB and is 24 to 35% slower; the 3.78 GB peak is a load-time spike
* [On-device parity and resource budget](/research/on-device-parity-and-budget.md) - a Galaxy Z Fold5 against desktop CPU: no exact parity, budget fails on memory, speed and first audio
* [Threads on the phone](/research/threads-on-the-phone.md) - what more CPU threads buy for each engine
* [Off-screen reads run on the little cores](/research/off-screen-reads.md) - off screen the app gets three little cores, and more threads than cores stalls
* [Other on-device TTS on Android](/research/android-tts-landscape.md) - Google, Samsung, eSpeak NG, RHVoice, sherpa-onnx and the Kokoro apps, with Play ratings and speeds
* [Our limitations](/research/limitations.md) - where ggtts on a phone stands against those engines, stated plainly
* [How read-aloud apps lay out their screens](/research/tts-app-screens.md) - ten apps screen by screen: they are built around a player, not a form; the wait shown as a job, the sentence being read highlighted, a docked player, voice cards with samples
* [What a store app would need that this one lacks](/research/store-readiness.md) - eight gaps ranked, from a stated purpose (done) to getting a voice in the app, and what they say about the models
