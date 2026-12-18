#!/usr/bin/env bash
# Run in an isolated subshell so the pinned Python environment stays local.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export QWEN="$work/qwentts.cpp" ENCODERS="$work/weights"
cd "$work"
fetch() {
    local name=$1 url=$2 bytes=$3 digest=$4
    curl --fail --silent --show-error --location --retry 4 --retry-all-errors \
        --proto '=https' --range "0-$((bytes-1))" --max-filesize "$bytes" "$url" -o "$name"
    echo "$digest  $name" | sha256sum -c -
}
# These safetensors revisions put the entire speaker encoder first. Download
# just the header and those tensors. Refuse a different range or revision.
fetch small "https://huggingface.co/Qwen/Qwen3-TTS-12Hz-0.6B-Base/resolve/5d83992436eae1d760afd27aff78a71d676296fc/model.safetensors" \
    17766928 80738014edd917b1ff7418bc2bdd5433614858ef3e972267fb2ba02b834bdb79
fetch large "https://huggingface.co/Qwen/Qwen3-TTS-12Hz-1.7B-Base/resolve/fd4b254389122332181a7c3db7f27e918eec64e3/model.safetensors" \
    24061040 6f0c979914635259a77c56b31ab9d3cda4faacc1f466ba5e26f06ce6fc8b1661
fetch tokenizer "https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF/resolve/3fc8293176c9208354759510817cfccc161dabbb/qwen-tokenizer-12hz-q8_0.gguf" \
    291150624 7771c653aea5d26cdbf461cf00279b78e6c97af5f313da3a8cb3d2b61b837824
python3 -m venv venv
venv/bin/pip install --disable-pip-version-check --no-cache-dir gguf==0.19.0 numpy==2.2.6
venv/bin/python "$here/prepare.py" --prefix small large tokenizer "$ENCODERS"
(cd "$ENCODERS" && sha256sum -c "$here/encoders.sha256")
git init -q "$QWEN"
git -C "$QWEN" fetch --depth 1 https://github.com/ServeurpersoCom/qwentts.cpp.git 95b4840ad3722b0b67acb945cd57682aae1ac9ca
git -C "$QWEN" checkout --detach FETCH_HEAD
git -C "$QWEN" submodule update --init --depth 1 ggml
bash "$here/android.sh"
