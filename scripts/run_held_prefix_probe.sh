#!/usr/bin/env bash
# Local/hosted diagnostic only. It does not run or replace the promotion gate.
set -euo pipefail
: "${GGTTS_TINY_TALKER:?set pinned tiny talker}"
: "${GGTTS_CODEC:?set pinned codec}"
: "${CARGO_TARGET_DIR:?use a dedicated target directory}"
: "${GGTTS_PROBE_REVISION:?record the caller-supplied source revision}"

printf 'caller_supplied_revision=%s\n' "$GGTTS_PROBE_REVISION"
uname -a
lscpu
rustc -Vv
cargo -V
cc --version
c++ --version
sha256sum "$GGTTS_TINY_TALKER" "$GGTTS_CODEC"

# The job uses a disposable checkout. Refuse an existing test file rather
# than overwriting it; the link creates our test atomically on the same volume.
probe_file=crates/ggtts-qwen3-tts/tests/held_prefix_probe.rs
if ! ln scripts/held_prefix_probe.rs "$probe_file"; then
  echo 'diagnostic test path already exists or cannot be created' >&2
  exit 1
fi
list_file=
run_file=
trap 'rm -f "$probe_file"; [[ -z "$list_file" ]] || rm -f "$list_file"; [[ -z "$run_file" ]] || rm -f "$run_file"' EXIT
list_file=$(mktemp)
run_file=$(mktemp)

timeout "${GGTTS_PROBE_BUILD_TIMEOUT:-300}" cargo test --locked -p ggtts-qwen3-tts \
  --features ggml,plant --release --test held_prefix_probe --no-run
python3 scripts/check_tiny_cpu_build.py "$CARGO_TARGET_DIR" native
timeout "${GGTTS_PROBE_BUILD_TIMEOUT:-300}" cargo test --locked -p ggtts-qwen3-tts \
  --features ggml,plant --release --test held_prefix_probe \
  -- --ignored --exact held_prefix_intervals_and_controls --list | tee "$list_file"
python3 scripts/check_held_prefix_probe.py list "$list_file"
timeout "${GGTTS_PROBE_RUN_TIMEOUT:-300}" cargo test --locked -p ggtts-qwen3-tts \
  --features ggml,plant --release --test held_prefix_probe \
  -- --ignored --exact held_prefix_intervals_and_controls --nocapture | tee "$run_file"
python3 scripts/check_held_prefix_probe.py run "$run_file"
