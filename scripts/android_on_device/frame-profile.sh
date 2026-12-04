#!/system/bin/sh
# frame-profile.sh VARIANT TALKER CODEC [TAG]: what one generated Qwen3-TTS frame spends its time on, on this phone.
#
# Two builds of ggtts-render from one rc commit sit in /data/local/tmp/ggtts: ggtts-render-timed (the per-component
# timers, ggtts-timing/2) and ggtts-render-untimed (built with ggtts-qwen3-tts/untimed, timers compiled out). The
# same line is rendered as one chunk at one seed, 4 threads, in the order timed, untimed, three times: the timed runs
# give the split, and every untimed run's audio must be byte-identical to the timed runs' (the no-op control).
#
# VARIANT is the ggml CPU variant every run is forced to (GGTTS_CPU_VARIANT, such as android_armv9.2_2), so both
# arms run the same kernels and the variant is recorded, not inferred; a variant this CPU cannot run fails the run.
#
# Rejection: a run that starts with the thermal status above 0 (normal) is discarded and named, never averaged in;
# the script then cools for 120 s and repeats it, at most twice. A run that fails is reported and fails the script.
# Each kept run writes TAG-ARM-N.{log,timing.json,flac,mem,rss}; frame-profile.stdout gets the hashes and statuses.
cd /data/local/tmp/ggtts || exit 1
variant=${1:?variant}; talker=${2:?talker gguf}; codec=${3:?codec gguf}; tag=${4:-fp}
line='今日天氣好好，我哋一齊去海邊行下，順便食個午餐，然後返屋企休息一陣先。'
seed=20261129
export GGTTS_CPU_VARIANT=$variant
status() { dumpsys thermalservice 2>/dev/null | awk '/^Thermal Status:/ { print $3; exit }'; }
echo "== frame-profile variant=$variant talker=$(basename $talker) seed=$seed threads=4"
echo "timed   $(sha256sum ggtts-render-timed | cut -c1-16)"
echo "untimed $(sha256sum ggtts-render-untimed | cut -c1-16)"
fail=0
for n in 1 2 3; do
    for arm in timed untimed; do
        run=$tag-$arm-$n
        tries=0
        while :; do
            st=$(status)
            [ -n "$st" ] || { echo "$run: no thermal status" >&2; exit 1; }
            if [ "$st" -gt 0 ]; then
                echo "$run: REJECTED thermal status $st before the run; cooling 120 s"
                tries=$((tries + 1))
                [ $tries -le 2 ] || { echo "$run: still hot after two waits" >&2; exit 1; }
                sleep 120
                continue
            fi
            break
        done
        cp ggtts-render-$arm ggtts-render
        ./run-mem.sh $run --model "$talker" --codec "$codec" --offline --threads 4 --text "$line" --seed $seed \
            --timing-report $run.timing.json --out $run.flac || fail=1
        after=$(status)
        echo "$run thermal before=$st after=$after flac $(sha256sum $run.flac | cut -c1-16)"
        [ "${after:-0}" -gt 0 ] && echo "$run: REJECTED thermal status $after after the run (not averaged in)"
        sleep 30
    done
done
# The no-op control: every run's audio is the same bytes.
n=$(sha256sum $tag-*-[123].flac | cut -c1-64 | sort -u | wc -l)
echo "distinct flac hashes across the six runs: $n"
[ "$n" = 1 ] || { echo "frame-profile.sh: the timers changed the audio" >&2; fail=1; }
[ $fail = 0 ] || { echo "frame-profile.sh: FAILED" >&2; exit 1; }
echo FRAME_PROFILE_DONE
