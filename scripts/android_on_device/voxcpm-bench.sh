#!/system/bin/sh
# voxcpm-bench.sh TAG MODEL STEPS CFG: the device half of voxcpm-timing.sh. Times one VoxCPM GGUF at one flow setting
# with the two programs of the VoxCPM.cpp port, in /data/local/tmp/voxcpm:
#   voxcpm_benchmark  each part alone (LM steps, local encoder, flow head, VAE decode, prefill), 5 runs after 2 warm-ups
#   voxcpm_tts        three whole reads (15, 60 and 150 characters), with the peak resident memory of each
# Every run starts only at thermal status 0, and the status before and after is written beside it. The benchmark's own
# whole-read case is left out: it ends in a segmentation fault on the commit this was written for.
# Writes TAG-parts-l1.json, TAG-parts-l2.json, TAG-read-N.log, TAG-read-N.mem and TAG.status. Exits 0 when every run did.
# The last line of TAG.status is `complete exit=N`, written only after every run: a status file without it is a run that
# stopped partway, and the host runs it again. VOXCPM_DIR moves the working folder, for the host's own tests.
cd "${VOXCPM_DIR:-/data/local/tmp/voxcpm}" || exit 2
tag=$1
model=$2
steps=$3
cfg=$4
prompt_text=$(cat prompt.txt)
: > "$tag.status"
fail=0

status() { dumpsys thermalservice 2>/dev/null | awk '/^Thermal Status:/ { print $3; exit }'; }

# wait up to 10 minutes for thermal status 0; a run that would start hot is recorded as skipped, not measured
cool() {
    n=0
    while [ "$(status)" != "0" ]; do
        n=$((n + 1))
        [ $n -gt 60 ] && return 1
        sleep 10
    done
    return 0
}

run_parts() { # LEVEL EXTRA_ARGS...
    level=$1
    shift
    if ! cool; then echo "parts-$level skipped: thermal status $(status) after 10 minutes" >> "$tag.status"; fail=1; return; fi
    before=$(status)
    ./voxcpm_benchmark --model-path "models/$model" --prompt-audio prompt.wav --prompt-text "$prompt_text" \
        --text "$(cat text-100.txt)" --backend cpu --threads 4 --repeat 5 --warmup 2 --level "$level" "$@" \
        --inference-timesteps "$steps" --cfg-value "$cfg" --output-json "$tag-parts-$level.json" \
        > "$tag-parts-$level.log" 2>&1
    rc=$?
    echo "parts-$level rc=$rc thermal_before=$before thermal_after=$(status)" >> "$tag.status"
    [ $rc -eq 0 ] || fail=1
}

run_read() { # CHARS
    n=$1
    if ! cool; then echo "read-$n skipped: thermal status $(status) after 10 minutes" >> "$tag.status"; fail=1; return; fi
    before=$(status)
    start=$(cut -d' ' -f1 /proc/uptime)
    ./voxcpm_tts --model-path "models/$model" --text "$(cat "text-$n.txt")" --output "$tag-read-$n.wav" \
        --backend cpu --threads 4 --inference-timesteps "$steps" --cfg-value "$cfg" > "$tag-read-$n.log" 2>&1 &
    pid=$!
    hwm=0
    while kill -0 $pid 2>/dev/null; do
        h=$(awk '/^VmHWM/ { print $2 }' /proc/$pid/status 2>/dev/null)
        [ -n "$h" ] && [ "$h" -gt "$hwm" ] && hwm=$h
        sleep 0.25
    done
    wait $pid
    rc=$?
    end=$(cut -d' ' -f1 /proc/uptime)
    bytes=$(wc -c < "$tag-read-$n.wav" 2>/dev/null || echo 0)
    echo "rc=$rc vmhwm_kb=$hwm wall_s=$(awk -v a="$start" -v b="$end" 'BEGIN { printf "%.2f", b - a }') wav_bytes=$bytes" > "$tag-read-$n.mem"
    echo "read-$n $(cat "$tag-read-$n.mem") thermal_before=$before thermal_after=$(status)" >> "$tag.status"
    rm -f "$tag-read-$n.wav"   # the audio is not kept: its size gives the seconds
    [ $rc -eq 0 ] || fail=1
}

run_parts l2 --scenario medium
run_parts l1 --scenario all --benchmarks audio_vae.encode,audio_vae.decode,voxcpm.prefill,voxcpm.decode_step.early,voxcpm.decode_step.mid,voxcpm.decode_step.late,voxcpm.decode_loop_total
for n in 015 060 150; do run_read $n; done
echo "complete exit=$fail" >> "$tag.status"
cat "$tag.status"
exit $fail
