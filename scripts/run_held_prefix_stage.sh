#!/usr/bin/env bash
# Local/hosted research only. Keep the original checkout immutable.
set -euo pipefail
if [[ $# -gt 1 || ( $# -eq 1 && "$1" != --verify-only ) ]]; then echo 'invalid runner argument' >&2; exit 1; fi
: "${RUNNER_TEMP:?set an existing disposable temporary root}"
: "${GGTTS_PROBE_REVISION:?set exact committed source revision}"
: "${GGTTS_TINY_TALKER:?set pinned tiny talker}"
: "${GGTTS_CODEC:?set pinned codec}"
[[ -d "$RUNNER_TEMP" && ! -L "$RUNNER_TEMP" ]] || { echo 'unsafe temporary root' >&2; exit 1; }
[[ "$(git rev-parse HEAD)" == "$GGTTS_PROBE_REVISION" ]] || { echo 'source revision mismatch' >&2; exit 1; }
root=$(cd "$RUNNER_TEMP" && pwd -P)
[[ "$root" != / ]] || { echo 'unsafe temporary root' >&2; exit 1; }
scratch=$(mktemp -d "$root/ggtts-stage.XXXXXXXX")
case "$scratch" in "$root"/ggtts-stage.*) ;; *) echo 'unsafe scratch directory' >&2; exit 1;; esac
cleanup() { rm -rf -- "$scratch"; }
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

git archive "$GGTTS_PROBE_REVISION" | tar -x -C "$scratch"
mkdir -p "$scratch/crates/ggtts-ggml-sys/ggml"
pin=$(sed -n 's/^pub const GGML_COMMIT: &str = "\([0-9a-f]\{40\}\)";$/\1/p' "$scratch/crates/ggtts-ggml-sys/src/lib.rs")
[[ "$pin" =~ ^[0-9a-f]{40}$ ]] || { echo 'invalid ggml pin' >&2; exit 1; }
[[ "$(git -C crates/ggtts-ggml-sys/ggml rev-parse HEAD)" == "$pin" ]] || { echo 'ggml pin mismatch' >&2; exit 1; }
git -C crates/ggtts-ggml-sys/ggml archive "$pin" | tar -x -C "$scratch/crates/ggtts-ggml-sys/ggml"
cd "$scratch"
sha256sum -c <<'PINS'
fccbb55f7d777238140a0d6479e3fc3ed0b7d0196142718cf9e6f1bdb4f34d34  scripts/held_prefix_stage.patch.in
7632f4c90a818679be7c2eed555b25772730f9f99fd656fe9d833154b756f383  crates/ggtts-qwen3-tts/src/codec.rs
aa423ef11b7c3ccdc9a0c7364f1d7acc8c296bb97b362bfef949035bd6c73576  scripts/held_prefix_probe.rs
PINS
python3 scripts/decode_held_prefix_stage_patch.py scripts/held_prefix_stage.patch.in "$scratch/decoded.patch"
git apply --check "$scratch/decoded.patch"
git apply "$scratch/decoded.patch"
sha256sum -c <<'PINS'
7b23a31b80083dd6af8ad2c97004ee8a9f486c6d358b1d350acc0309a661d891  crates/ggtts-qwen3-tts/src/codec.rs
081ccf6ce037bb7cf1ade9ff0616d3af5978c0da5905b38a90e451058f12dbfc  scripts/held_prefix_probe.rs
PINS
if [[ "${1:-}" == --verify-only ]]; then echo 'stage injection dry run passed'; exit 0; fi
export CARGO_TARGET_DIR="$scratch/target"
export GGTTS_PROBE_STAGE_DIR="$scratch/stages"
export GGTTS_PROBE_REQUIRE_CODES_SHA256=996f0d7a0ae5cb40719793ec1bce0a6ea2e2f0e90de7350aa8523c707b19b0f0
set +e
bash scripts/run_held_prefix_probe.sh 2>&1 | tee "$scratch/probe.log"
probe_status=${PIPESTATUS[0]}
set -e
python3 scripts/check_held_prefix_stage_result.py "$probe_status" "$scratch/probe.log"
# The ignored real-model invocation does not run these nonignored guard plants.
plant_file=crates/ggtts-qwen3-tts/tests/held_prefix_probe.rs
ln scripts/held_prefix_probe.rs "$plant_file" || { echo 'plant test path exists' >&2; exit 1; }
for plant in stage_probe_rejects_wrong_code_hash stage_tap_rejects_perturbed_pcm; do
  timeout 120s cargo test --locked -p ggtts-qwen3-tts --features ggml,plant --release \
    --test held_prefix_probe -- --exact "$plant" --list | tee "$scratch/$plant.list"
  python3 scripts/check_held_prefix_stage_plant.py list "$plant" "$scratch/$plant.list"
  timeout 120s cargo test --locked -p ggtts-qwen3-tts --features ggml,plant --release \
    --test held_prefix_probe -- --exact "$plant" --nocapture | tee "$scratch/$plant.run"
  python3 scripts/check_held_prefix_stage_plant.py run "$plant" "$scratch/$plant.run"
done
rm -- "$plant_file"
python3 scripts/diagnostic_stage_summary.py "$scratch/stages" --start 4 --end 16 \
  --expected latent,pre_conv,transformer_0,transformer_1,transformer_2,transformer_3,transformer_4,transformer_5,transformer_6,transformer_7,transformer_output,upsample_0,upsample_1,decoder_0,decoder_1,decoder_2,decoder_3
exit "$probe_status"
