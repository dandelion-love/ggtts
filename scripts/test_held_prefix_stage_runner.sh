#!/usr/bin/env bash
set -euo pipefail
root=$(mktemp -d "${TMPDIR:-/tmp}/ggtts-stage-test.XXXXXXXX")
case "$root" in "${TMPDIR:-/tmp}"/ggtts-stage-test.*) ;; *) exit 1;; esac
trap 'rm -rf -- "$root"' EXIT
export RUNNER_TEMP="$root" GGTTS_TINY_TALKER=unused GGTTS_CODEC=unused
export GGTTS_PROBE_REVISION=$(git rev-parse HEAD)
before=$(sha256sum crates/ggtts-qwen3-tts/src/codec.rs scripts/held_prefix_probe.rs)
printf 'sentinel\n' > "$root/sentinel"
bash scripts/run_held_prefix_stage.sh --verify-only
[[ "$before" == "$(sha256sum crates/ggtts-qwen3-tts/src/codec.rs scripts/held_prefix_probe.rs)" ]]
[[ "$(cat "$root/sentinel")" == sentinel ]]
[[ "$(find "$root" -mindepth 1 -maxdepth 1 | wc -l)" == 1 ]]
if GGTTS_PROBE_REVISION=invalid bash scripts/run_held_prefix_stage.sh --verify-only; then
  echo 'wrong revision unexpectedly accepted' >&2; exit 1
fi
if bash scripts/run_held_prefix_stage.sh --not-an-option; then
  echo 'invalid option unexpectedly accepted' >&2; exit 1
fi
[[ "$(cat "$root/sentinel")" == sentinel ]]
[[ "$(find "$root" -mindepth 1 -maxdepth 1 | wc -l)" == 1 ]]
echo 'isolated stage runner test passed'
