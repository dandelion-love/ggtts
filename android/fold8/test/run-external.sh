#!/usr/bin/env bash
# Pass a dedicated working directory containing the three official source files.
set -euo pipefail
cd "$(dirname "$0")/.."
root=${EVAL_DIR:?Set EVAL_DIR to an absolute path outside the checkout}
model=${MODEL_DIR:?Set MODEL_DIR to the GGUF directory}/d1-omni-600M-Q8_0.gguf
exe=${EVAL_BIN:-"$PWD/build/host/eval_choice"}
part() {
  python3 test/external.py "$1" "$root" "$model" "$exe" "$root/$1.$2" 2 0 4 \
    --shard "$2" --shards "$3" 2>"$root/$1.$2.log"
}
pids=()
part novel 0 1 & pids+=("$!")
for shard in 0 1 2; do
  part cped "$shard" 3 & pids+=("$!")
done
failed=0
for pid in "${pids[@]}"; do wait "$pid" || failed=1; done
if ((failed)); then echo "Incomplete run. Check worker logs." >&2; exit 1; fi
cat "$root/novel.0" >"$root/novel.jsonl"
cat "$root"/cped.{0,1,2} >"$root/cped.jsonl"
python3 test/score_external.py "$root" "$root/report.json"
