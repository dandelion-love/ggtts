#!/usr/bin/env bash
# Render the six fixture texts and a story with the voxcpm engine through ggtts-render, each with its trace, timing
# report and instruments, and print one line a render.
#
#   tools/render_fixtures.sh GGTTS_RENDER MODEL.gguf OUT_DIR [THREADS]
#
# The six texts are lines 1, 2, 3, 7, 13 and 25 of fixtures/tokens/texts.txt (the generator parity fixtures' texts);
# the story is the Qwen3-TTS crate's fixture story, rendered once chunk by chunk and once frame by frame, each
# with its raw stream.
# Every render uses seed 20261218. The commands are written to OUT_DIR/commands.txt as they run.
set -euo pipefail
render=$1 model=$2 out=$3 threads=${4:-6}
here=$(cd "$(dirname "$0")/.." && pwd)
texts=$here/fixtures/tokens/texts.txt
story=$here/../ggtts-qwen3-tts/fixtures/story/outing.txt
# The shipped instruments, unless the caller names another directory.
export GGTTS_INSTRUMENTS_DIR=${GGTTS_INSTRUMENTS_DIR:-$here/../../instruments}
mkdir -p "$out"
: > "$out/commands.txt"
run() {
    printf '%q ' "$@" >> "$out/commands.txt"
    printf '\n' >> "$out/commands.txt"
    "$@"
}
common=(--engine voxcpm --model "$model" --threads "$threads" --trace-level 1
    --instrument render-totals --instrument draws --instrument edge-trim --instrument audio-levels
    --instrument p-stop-early --instrument render-timing)
for n in 1 2 3 7 13 25; do
    id=$(printf 't%02d' "$n")
    text=$(sed -n "${n}p" "$texts")
    run "$render" "${common[@]}" --text "$text" --seed 20261218 --out "$out/$id.flac" --trace "$out/$id.trace.jsonl" \
        --timing-report "$out/$id.timing.json" --report "$out/$id.report" > "$out/$id.log" 2>&1 \
        || { echo "$id FAILED"; tail -5 "$out/$id.log"; continue; }
    grep -E 'ggtts-render: (wrote|[0-9]+ frames)' "$out/$id.log" | sed "s/^/$id /"
done
# Both story renders also write the stream a listener would hear, before the level step (--stream-raw), so the two
# can be compared sample for sample and the first-audio time is recorded.
for unit in chunk frame; do
    id=story-$unit
    run "$render" "${common[@]}" --story "$story" --seed 20261218 --stream-unit "$unit" --out "$out/$id.flac" \
        --stream "$out/$id.stream.wav" --stream-raw \
        --trace "$out/$id.trace.jsonl" --timing-report "$out/$id.timing.json" --report "$out/$id.report" \
        > "$out/$id.log" 2>&1 || { echo "$id FAILED"; tail -5 "$out/$id.log"; continue; }
    grep -E 'ggtts-render: wrote|render: read done' "$out/$id.log" | sed "s/^/$id /"
done
# A stream handed out as it is made is trimmed and joined as it goes, so it is not the chunked stream byte for byte;
# the two lengths are printed.
wc -c "$out"/story-*.stream.wav | sed 's/^/story stream bytes: /'
grep -ho '"ms":[0-9]*,"stage":"first_audio"' "$out"/story-*.trace.jsonl | sed 's/^/story first audio: /' || true
