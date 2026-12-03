#!/usr/bin/env bash
# Export the Qwen3-TTS 12 Hz codec decoder to LiteRT .tflite graphs of fixed window sizes, with Google's published
# recipe (litert-samples models/qwen/qwen3_tts/converted/export_codec.py) at a pinned commit.
#
#   scripts/litert/codec_export.sh SNAPSHOT_DIR OUT_DIR [FRAMES...]   # default FRAMES: 16 32 64
#
# SNAPSHOT_DIR holds speech_tokenizer/ from Qwen/Qwen3-TTS-12Hz-0.6B-Base. Every Qwen3-TTS 12 Hz model, the 1.7B and
# fine-tunes included, carries the same codec, so one export serves them all; the script refuses any other weights
# (by sha256). OUT_DIR gets codec_decode_t<FRAMES>.tflite for each window and SHA256SUMS. Nothing it writes is
# committed. Needs a Python (PYTHON, default python3) with litert-torch==0.9.1, torch==2.12, transformers==5.12.1,
# as the recipe's README pins, and git and the network once, to fetch the recipe into the cache.
set -euo pipefail

recipe_repo=https://github.com/google-ai-edge/litert-samples
recipe_pin=18bd7743e24e7c72ba89f7f4c39e5fd3b3b3400a   # last change to models/qwen/qwen3_tts/converted, 2026-11-11
codec_sha256=836b7b357f5ea43e889936a3709af68dfe3751881acefe4ecf0dbd30ba571258  # speech_tokenizer/model.safetensors
say() { echo "codec_export: $*" >&2; }

snap=${1:?usage: codec_export.sh SNAPSHOT_DIR OUT_DIR [FRAMES...]}
out=${2:?usage: codec_export.sh SNAPSHOT_DIR OUT_DIR [FRAMES...]}
shift 2
frames=("$@")
[ $# -gt 0 ] || frames=(16 32 64)
py=${PYTHON:-python3}

snap=$(cd "$snap" && pwd)
have=$(sha256sum "$snap/speech_tokenizer/model.safetensors" | cut -d' ' -f1)
if [ "$have" != "$codec_sha256" ]; then
    say "$snap/speech_tokenizer/model.safetensors is $have, not the Qwen3-TTS 12 Hz codec ($codec_sha256)"
    exit 1
fi

cache=${GGTTS_LITERT_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/ggtts-litert}/litert-samples-$recipe_pin
if [ ! -f "$cache/models/qwen/qwen3_tts/converted/export_codec.py" ]; then
    rm -rf "$cache"
    git clone -q --filter=blob:none --no-checkout "$recipe_repo" "$cache"
    git -C "$cache" sparse-checkout set models/qwen/qwen3_tts/converted
    git -C "$cache" checkout -q "$recipe_pin"
fi
[ "$(git -C "$cache" rev-parse HEAD)" = "$recipe_pin" ] || { say "$cache is not at $recipe_pin"; exit 1; }

mkdir -p "$out"
out=$(cd "$out" && pwd)
for t in "${frames[@]}"; do
    say "exporting the decoder at $t frames"
    (cd "$cache/models/qwen/qwen3_tts/converted" && T=$t QWEN3_TTS_SNAPSHOT=$snap "$py" export_codec.py)
    cp "$cache/models/qwen/qwen3_tts/converted/out/codec/codec_decode_t$t.tflite" "$out/"
done
(cd "$out" && sha256sum codec_decode_t*.tflite > SHA256SUMS && cat SHA256SUMS) >&2
say "recipe $recipe_repo@$recipe_pin, codec $codec_sha256 -> $out"
