#!/usr/bin/env bash
# One text, one runner, identical saved codes; diagnostic only, not a gate.
set -euo pipefail
: "${RUNNER_TEMP:?set an existing disposable temporary root}"
: "${GGTTS_PROBE_REVISION:?set exact source revision}"
: "${GGTTS_TINY_TALKER:?set pinned tiny talker}"
: "${GGTTS_CODEC:?set pinned codec}"
[[ -d "$RUNNER_TEMP" && ! -L "$RUNNER_TEMP" ]] || { echo 'unsafe temporary root' >&2; exit 1; }
[[ "$(git rev-parse HEAD)" == "$GGTTS_PROBE_REVISION" ]] || { echo 'source revision mismatch' >&2; exit 1; }
root=$(cd "$RUNNER_TEMP" && pwd -P)
[[ "$root" != / ]] || { echo 'unsafe temporary root' >&2; exit 1; }
scratch=$(mktemp -d "$root/ggtts-native-portable.XXXXXXXX")
case "$scratch" in "$root"/ggtts-native-portable.*) ;; *) echo 'unsafe scratch directory' >&2; exit 1;; esac
cleanup() { rm -rf -- "$scratch"; }
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
codes="$scratch/codes.bin"
[[ ! -e "$codes" && ! -L "$codes" ]] || { echo 'codes path already exists' >&2; exit 1; }
unset GGTTS_PROBE_INPUT_CODES GGML_PORTABLE
export GGTTS_PROBE_BUILD_MODE=native CARGO_TARGET_DIR="$scratch/native-target" GGTTS_PROBE_SAVE_CODES="$codes"
echo 'arm=native'
set +e
bash scripts/run_held_prefix_probe.sh 2>&1 | tee "$scratch/native.log"
native_status=${PIPESTATUS[0]}
set -e
native_result=$(python3 scripts/check_native_portable_probe.py "$native_status" "$scratch/native.log" "$codes")
echo "native_result=$native_result"
if [[ "$native_result" != mismatch ]]; then
  echo 'INCONCLUSIVE: native strict mismatch not reproduced; portable arm not run'
  exit 78
fi
native_codes_sha=$(sha256sum "$codes" | cut -d ' ' -f1)
chmod a-w "$codes"
unset GGTTS_PROBE_SAVE_CODES
export GGTTS_PROBE_INPUT_CODES="$codes" GGTTS_PROBE_BUILD_MODE=portable GGML_PORTABLE=1 CARGO_TARGET_DIR="$scratch/portable-target"
echo 'arm=portable'
set +e
bash scripts/run_held_prefix_probe.sh 2>&1 | tee "$scratch/portable.log"
portable_status=${PIPESTATUS[0]}
set -e
portable_result=$(python3 scripts/check_native_portable_probe.py "$portable_status" "$scratch/portable.log" "$codes")
[[ "$(sha256sum "$codes" | cut -d ' ' -f1)" == "$native_codes_sha" ]] || { echo 'saved codes changed during replay' >&2; exit 1; }
echo "portable_result=$portable_result"
if [[ "$portable_result" != match ]]; then
  echo 'Portable strict parity also failed on the same saved codes' >&2
  exit 1
fi
echo 'Portable matched this one reproduced native failure; full gate and other CPUs remain unproven.'
