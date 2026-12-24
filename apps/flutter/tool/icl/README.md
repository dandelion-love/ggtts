# On-device Qwen voice cloning

The [Flutter Android release](../../../../scripts/release_android.sh) includes the Qwen reference encoder.
Expand the model row, then choose **Voice → Add or manage voices…**.
Record the guided sentence or import a clip and type the exact words. Use a single consenting
speaker, ideally 5–10 seconds in a quiet room. Save, then tap **Use**. The selected voice
applies to reading and offline export until you change voices or restart the app.
Deleting a reference deletes its prepared file. Previously exported audio remains.

### Story reads

A prepared Qwen voice uses sentence boundaries by default for live reading and export.
The model uses its 26-character passage limit and splits longer sentences at clause
boundaries where possible. The Android scheduler can
batch those chunks. Named voices keep their usual playback plan. Waiting for a complete
sentence can delay first audio, but avoids isolating a short introductory clause from
the rest of its sentence. Explicit chunking options still apply.

## Build

The Android release recipe calls `apps/flutter/tool/build_app.sh android-icl`. It fetches the pinned speaker tensor ranges and tokenizer, verifies their hashes and checks the three converted files against [the encoder manifest](encoders.sha256). The APK check verifies both native libraries, assets and notices. A plain local `build_app.sh android` on a fresh checkout omits this step.

For a manual build from complete checkpoints, use Linux, the normal Flutter Android prerequisites, CMake, Ninja, the NDK and a Python
environment with torch, safetensors and gguf 0.19.0. Supply local model files from
Qwen/Qwen3-TTS-12Hz-0.6B-Base (5d83992436eae1d760afd27aff78a71d676296fc)
and Qwen/Qwen3-TTS-12Hz-1.7B-Base (fd4b254389122332181a7c3db7f27e918eec64e3),
plus the ggtts 12 Hz Q8_0 tokenizer including tok_enc weights.
The encoder uses a pinned recursive checkout of
[ServeurpersoCom/qwentts.cpp](https://github.com/ServeurpersoCom/qwentts.cpp).
Run from the repository root with absolute paths.

```bash
export QWEN=/path/to/qwentts.cpp
git -C "$QWEN" checkout 95b4840ad3722b0b67acb945cd57682aae1ac9ca
git -C "$QWEN" submodule update --init --recursive
export ENCODERS="$PWD/target/reference-weights"
python apps/flutter/tool/icl/prepare.py "$SMALL/model.safetensors" "$LARGE/model.safetensors" "$TOKENIZER" "$ENCODERS"
bash apps/flutter/tool/build_native.sh android-icl
cd apps/flutter
flutter pub get
flutter build apk --debug --target-platform android-arm64,android-x64
```

The encoder build stages about 166 MiB of encoder weights, two native libraries and notices.
Use a clean checkout for a build without those generated assets. The reader still requires
its usual talker and decoder. Android copies encoder assets into private cache on first use.
To test on a dedicated device use a separate application ID and run
`flutter test --dart-define=GGTTS_TEST_ICL=true integration_test/voice_encoder_test.dart`.
The test creates a synthetic WAV and checks codebook shape and cache reuse.

## Native interface

Give the path of the private JSON file as `load.voice` or `ggtts-render --voice`.
Leave `speaker` unset. The format field is `ggtts-qwen-icl-v1`. The transcript is
UTF-8, speakers maps the decimal talker width to an array of floats, and codes is
a frame-major array of 16 integer IDs per frame (0 through 2047). Treat the file as
sensitive voice data. Keep it out of logs and version control.

The talker overlays projected transcript and target tokens on codec BOS and the summed
reference frames. Extra text continues during generation. The decoder receives generated
frames only. The recording is never appended to playback. The Android reader uses
MediaCodec for imported files, so codec support depends on the device.
