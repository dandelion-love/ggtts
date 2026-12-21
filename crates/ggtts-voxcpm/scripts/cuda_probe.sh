#!/usr/bin/env bash
# The VoxCPM engine on CUDA: the generator's parity check against the PyTorch dumps under fixtures/parity, rerun with
# the model on CUDA and the CPU's bars; the same check with TF32 forced back on (NVIDIA_TF32_OVERRIDE=1), which must be
# red, so a pass is not the instrument going blind; a render on CUDA; and a CUDA load with no device visible, which
# must be refused with the engine's log line, never moved to the CPU.
#
#   VOXCPM_PARITY_MODEL=<a 32-bit float VoxCPM GGUF; its version picks the dumps>
#   VOXCPM_GGUF=<a VoxCPM2 GGUF to render>   WORK=<scratch dir>   scripts/cuda_probe.sh
#
# Optional: THREADS (4), CUDA_HOME (/usr/local/cuda), CARGO_TARGET_DIR (WORK/target), NICE ("nice -n 19"),
# GPU_WAIT_FILE (wait while this file exists, before any GPU work). DEVICE and STEPS, which scripts/rc_gate.py
# passes to every probe, must be cuda and all. Exit 0 only when every check passes and the plant is red. Nothing it
# writes is committed: it reads the models and writes under WORK.
set -uo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$here/../.." && pwd)
[ "${DEVICE:-cuda}/${STEPS:-all}" = cuda/all ] || { echo "DEVICE=${DEVICE:-} STEPS=${STEPS:-}: cuda/all only" >&2; exit 2; }
: "${WORK:?}" "${VOXCPM_PARITY_MODEL:?}" "${VOXCPM_GGUF:?}"
nice=${NICE:-nice -n 19}
threads=${THREADS:-4}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$WORK/target}
export CUDA_HOME=${CUDA_HOME:-/usr/local/cuda}
export PATH=$CUDA_HOME/bin:$PATH
export CUDACXX=${CUDACXX:-$CUDA_HOME/bin/nvcc}
mkdir -p "$WORK"
status=0
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; status=1; }

test_args=(-j "$threads" --release --locked -p ggtts-voxcpm --features ggtts-voxcpm/cuda --test parity)
echo "== build (cuda feature)"
(cd "$root" && $nice cargo build -j "$threads" --release --locked -p ggtts-cli --features ggtts-cli/cuda \
  && $nice cargo test "${test_args[@]}" --no-run) > "$WORK/build.log" 2>&1 \
  || { echo "build failed: $WORK/build.log" >&2; exit 2; }
R=$CARGO_TARGET_DIR/release/ggtts-render

if [ -n "${GPU_WAIT_FILE:-}" ]; then
  while [ -e "$GPU_WAIT_FILE" ]; do echo "waiting: $GPU_WAIT_FILE"; sleep 30; done
fi

# The parity check on CUDA, its log in $WORK/$1.log; any further arguments are environment for it.
parity() {
  local log=$WORK/$1.log
  shift
  (cd "$root" && env GGTTS_VOXCPM_PARITY_MODEL="$VOXCPM_PARITY_MODEL" GGTTS_VOXCPM_PARITY_DEVICE=cuda "$@" \
    $nice cargo test "${test_args[@]}" the_generator_matches_the_reference -- --nocapture) > "$log" 2>&1
}

echo "== parity on CUDA (the CPU's bars)"
if parity parity && grep -q "parity on Cuda" "$WORK/parity.log"; then
  pass "parity on cuda ($(grep -m1 "test result" "$WORK/parity.log"))"
else
  fail "parity on cuda: $WORK/parity.log"
fi

echo "== plant: TF32 forced back on must be red"
if parity plant-tf32 NVIDIA_TF32_OVERRIDE=1; then
  fail "plant: parity passed with TF32 on, so the check cannot see it: $WORK/plant-tf32.log"
elif grep -q "parity on Cuda" "$WORK/plant-tf32.log"; then
  pass "plant red: TF32 on fails parity"
else
  fail "plant: the check did not run: $WORK/plant-tf32.log"
fi

echo "== render on CUDA"
audio=$WORK/render.flac
if $nice "$R" --engine voxcpm --model "$VOXCPM_GGUF" --device cuda --threads "$threads" \
    --text "Good morning. The train leaves at seven." --out "$audio" > "$WORK/render.log" 2>&1 \
  && [ "$(stat -c %s "$audio" 2>/dev/null || echo 0)" -gt 20000 ] \
  && grep -q "ggml-cuda" "$WORK/render.log"; then
  pass "render on cuda ($(grep -o "[0-9.]* s of audio in [0-9.]* s" "$WORK/render.log" | head -1), backend ggml-cuda)"
else
  fail "render on cuda: $WORK/render.log"
fi

echo "== no CUDA device visible: refused with a log line, not moved to the CPU"
if CUDA_VISIBLE_DEVICES= "$R" --engine voxcpm --model "$VOXCPM_GGUF" --device cuda --text "test" \
    --out "$WORK/refused.flac" > "$WORK/refused.log" 2>&1; then
  fail "a cuda load with no device rendered: $WORK/refused.log"
elif grep -q "load refused: voxcpm on cuda" "$WORK/refused.log"; then
  pass "refused with a log line"
else
  fail "refused without the log line: $WORK/refused.log"
fi

if [ "$status" = 0 ]; then echo "ALL PASS"; else echo "SOME FAILED"; fi
exit "$status"
