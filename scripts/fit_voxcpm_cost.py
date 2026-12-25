#!/usr/bin/env python3
"""Calibrate one VoxCPM device/configuration on the independent HK size ladder.

Collect one completed ggtts-render run per label in LABEL/timing.json (or
LABEL/report/timing.json) and LABEL/trace.jsonl. Save --log-level info
--log-format json stderr as LABEL/render.log. Keep different models, flow
settings, schedulers, device temperatures and narrator conditions in separate
input directories. See --allow-partial for smoke runs.

The fit estimates aggregate recurring compute, using measured patches per
spoken character and stage milliseconds per patch. It reports held-out error
by fixture suffix. Prefill, decoding and narrator preparation are measured
separately. Gap replay starts at the first engine piece and assumes immediate
consumption and no initial hold. It measures neither PCM writer latency nor
audible device gaps.
"""
import argparse
import importlib.util
import json
import math
from pathlib import Path
from statistics import median

from fit_stream_rate import ROOT, spoken, text_folds

_flows_spec = importlib.util.spec_from_file_location(
    "ggtts_device_flows", ROOT / "apps/flutter/tool/device_flows.py"
)
_flows = importlib.util.module_from_spec(_flows_spec)
_flows_spec.loader.exec_module(_flows)

FIXTURE = ROOT / "crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json"
RECURRING = ("flow_solve", "local_encoder", "lm_step")
REFERENCE = ("reference_encode", "reference_prime", "reference_cache_hit", "reference_cache_miss")


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def piece_gaps(path, timing):
    pieces, starts, ends = [], [], []
    for line in path.read_text(encoding="utf-8-sig").splitlines():
        if not line.lstrip().startswith("{"):
            continue
        row = json.loads(line)
        if row.get("format") == "ggtts-log/1" and row.get("component") == "render":
            events = {"start": starts, "piece": pieces, "end": ends}
            if row["event"] in events:
                events[row["event"]].append(row["fields"])
    if not pieces or len(starts) != 1 or len(ends) != 1 or ends[0]["outcome"] != "done":
        raise ValueError(f"{path}: incomplete or mixed piece logs")
    if ends[0]["pieces"] != len(pieces) or timing["stream"]["writes"] != len(pieces):
        raise ValueError(f"{path}: piece count differs from completed render")
    start = starts[0]
    if start["backend"] != timing["backend"] or any(
        start["settings"][key] != timing[key] for key in ("sampling", "scheduler")
    ):
        raise ValueError(f"{path}: render start differs from timing report")
    last_arrival = 0.0
    nonempty = []
    for index, piece in enumerate(pieces, 1):
        arrival, duration = piece["at_s"], piece["audio_s"]
        if (piece["index"] != index or not math.isfinite(arrival) or arrival < last_arrival
                or not math.isfinite(duration) or duration < 0):
            raise ValueError(f"{path}: invalid piece {index}")
        last_arrival = arrival
        if duration:
            nonempty.append(dict(wall_s=arrival, audio_s=duration))
    if not nonempty or not math.isclose(
        sum(piece["audio_s"] for piece in nonempty), timing["audio_seconds"], abs_tol=0.005
    ):
        raise ValueError(f"{path}: PCM duration differs from completed render")
    gaps = _flows.silences(nonempty)
    read = {"engine": {"silences_s": gaps}}
    return dict(pieces=len(pieces), count=sum(gap > 0 for gap in gaps),
                count_over_0_8s=sum(gap > 0.8 for gap in gaps), total_s=_flows.silence_s(read),
                worst_s=_flows.longest_gap_s(read)), start, pieces


def read_trace(path, timing, text):
    with path.open(encoding="utf-8-sig") as stream:
        first = json.loads(next(stream, "{}"))
        if first.get("ev") != "trace" or first.get("format") != "ggtts-trace/3":
            raise ValueError(f"{path}: expected a VoxCPM trace/3")
        last, frames, decode, chunks = {}, [], [], []
        for line in stream:
            last = json.loads(line)
            if last["ev"] == "chunk_begin":
                chunks.append(last["text"])
            if last["ev"] == "chunk_end":
                frames.append(dict(chunk=last["chunk"], draw=last["draw"], frames=last["frames"]))
            if last["ev"] == "timing" and last.get("stage") == "decode_in_generate":
                decode.append(last["ms"])
    if last.get("ev") != "end" or not frames:
        raise ValueError(f"{path}: incomplete trace")
    if len(decode) != len(frames) or any(f["chunk"] != i or f["draw"] for i, f in enumerate(frames)):
        raise ValueError(f"{path}: expected one frame decode timer per ordered chunk without redraws")
    if "".join("".join(chunks).split()) != "".join(text.split()):
        raise ValueError(f"{path}: trace text differs from size fixture or includes redraws")
    if sum(row["frames"] for row in frames) != timing["frames_generated"]:
        raise ValueError(f"{path}: frame total differs from timing report")
    models = sorted((model["role"], model["sha256"]) for model in timing["models"])
    if (not models or not any(role == "model" for role, _ in models)
            or any(len(digest) != 64 or any(c not in "0123456789abcdef" for c in digest) for _, digest in models)
            or sorted((model["role"], model["sha256"]) for model in first["models"]) != models
            or any(first[key] != timing[key] for key in ("engine", "backend", "sampling", "units"))):
        raise ValueError(f"{path}: trace provenance differs from timing report")
    return models, frames, sum(decode)


def measure(path, run, fixture):
    timing = read_json(path)
    units = timing.get("units") or {}
    if timing.get("format") != "ggtts-timing/3" or timing.get("engine") != "voxcpm" or units.get("kind") != "latents":
        raise ValueError(f"{path}: expected a VoxCPM timing/3 with latent units")
    patches, remainder = divmod(timing["frames_generated"], units["frames_per_step"])
    if patches <= 0 or remainder or any(not math.isfinite(v) or v <= 0 for v in
                                        (units["frame_s"], timing["audio_seconds"], timing["render_rtf"])):
        raise ValueError(f"{path}: expected a completed render with PCM and integral patches")

    def component(name):
        value = components.get(name, {})
        ns, calls = value.get("ns"), value.get("calls")
        ms = None if ns is None else ns / 1e6
        return dict(ms=ms, calls=calls, ms_per_call=ms / calls if calls and ms is not None else None)

    components = {entry["name"]: entry for entry in timing["components"]}
    recurring = {name: component(name) for name in RECURRING}
    narrator = {name: component(name) for name in REFERENCE}
    prefill = component("text_read")
    if any(stage["ms"] is None or not math.isfinite(stage["ms"]) or stage["ms"] < 0
           or stage["calls"] is None or stage["calls"] < 0
           for stage in (*recurring.values(), *narrator.values(), prefill)):
        raise ValueError(f"{path}: missing generation or reference timers")
    if not recurring["flow_solve"]["calls"] or not recurring["flow_solve"]["ms"]:
        raise ValueError(f"{path}: unmeasured flow solve")
    stream = timing["stream"] or {}
    if stream.get("first_audio_ms") is None or timing["stages"]["decode_ns"] is None:
        raise ValueError(f"{path}: missing first PCM or decode timer")
    models, chunk_frames, nested_decode = read_trace(run / "trace.jsonl", timing, fixture["text"])
    gaps, log_start, pieces = piece_gaps(run / "render.log", timing)
    unit = log_start["settings"]["stream_unit"]
    if (unit.get("name") if isinstance(unit, dict) else unit) != "frame_all":
        raise ValueError(f"{path}: expected frame_all with decode_in_generate timing")
    if len(chunk_frames) != len(log_start["chunk_chars"]):
        raise ValueError(f"{path}: chunk count differs from plan")
    # A fresh story sets its own narrator after the opener. A supplied voice or a missing
    # reference must not look like a warm cache or a free handoff.
    miss = narrator["reference_cache_miss"]["calls"]
    hits = narrator["reference_cache_hit"]["calls"]
    if miss != int(len(chunk_frames) > 1) or hits != max(0, len(chunk_frames) - 2):
        raise ValueError(f"{path}: expected one automatic narrator per multi-chunk story")
    if any(narrator[name]["calls"] != miss for name in ("reference_encode", "reference_prime")):
        raise ValueError(f"{path}: inconsistent narrator counters")
    return dict(
        label=fixture["id"], target=fixture["target"], spoken_chars=spoken(fixture["text"]),
        backend=timing["backend"], scheduler=timing["scheduler"], patches=patches,
        models=models, sampling=timing["sampling"], stream_unit=log_start["settings"]["stream_unit"],
        chunk_chars=log_start["chunk_chars"], chunk_frames=chunk_frames,
        chunk_count=len(log_start["chunk_chars"]),
        first_frames=chunk_frames[0]["frames"],
        frame_s=units["frame_s"], step_audio_s=units["frame_s"] * units["frames_per_step"],
        load_ms=timing["load_ms"], render_ms=timing["render_ms"],
        first_pcm_ms=stream.get("first_audio_ms"), audio_s=timing["audio_seconds"],
        rtf=timing["render_rtf"], engine_piece_gaps=gaps, engine_pieces=pieces,
        recurring=recurring, recurring_ms=math.fsum(stage["ms"] for stage in recurring.values()),
        text_prefill=prefill, decode_ms=timing["stages"]["decode_ns"] / 1e6,
        narrator=narrator, decode_in_generate_ms=nested_decode,
    )


def cold_cost(row):
    """One automatic narrator per story. Use generated opener length as a proxy for kept audio."""
    ref = row["narrator"]
    if ref["reference_cache_miss"]["calls"] != 1:
        return None
    # pipeline::anchor_of caps the first kept clip at ANCHOR_S.
    seconds = min(10.0, row["first_frames"] * row["frame_s"])
    return seconds, ref["reference_encode"]["ms"], ref["reference_prime"]["ms"]


def coefficients(rows):
    patches = sum(row["patches"] for row in rows)
    cold = [cost for row in rows if (cost := cold_cost(row))]
    seconds = math.fsum(cost[0] for cost in cold)
    evals = sum(row["recurring"]["flow_solve"]["calls"] for row in rows)
    hits = [row["narrator"]["reference_cache_hit"] for row in rows]
    count = sum(hit["calls"] for hit in hits)
    return dict(
        step_audio_s=rows[0]["step_audio_s"],
        flow_evals_per_patch=evals / patches,
        flow_ms_per_eval=math.fsum(r["recurring"]["flow_solve"]["ms"] for r in rows) / evals,
        prefill_ms_per_chunk=math.fsum(r["text_prefill"]["ms"] for r in rows) / sum(r["chunk_count"] for r in rows),
        decode_ms_per_patch=sum(r["decode_in_generate_ms"] for r in rows) / patches,
        patches_per_spoken_char=patches / sum(row["spoken_chars"] for row in rows),
        recurring_ms_per_patch=math.fsum(row["recurring_ms"] for row in rows) / patches,
        component_ms_per_patch={
            name: math.fsum(row["recurring"][name]["ms"] for row in rows) / patches for name in RECURRING
        },
        cold_reads=len(cold), hits=count,
        encode_ms_per_opener_s=math.fsum(c[1] for c in cold) / seconds if seconds else None,
        prime_ms_per_opener_s=math.fsum(c[2] for c in cold) / seconds if seconds else None,
        lookup_ms_per_hit=math.fsum(hit["ms"] for hit in hits) / count if count else None,
    )


def summarize(rows, missing):
    if not rows:
        raise ValueError("no fixture measurements found")
    if any(row[key] != rows[0][key] for row in rows[1:]
           for key in ("models", "sampling", "scheduler", "backend", "stream_unit", "step_audio_s")):
        raise ValueError("mixed model, sampling, scheduler, backend or stream unit")
    first_calls = rows[0]["recurring"]["flow_solve"]["calls"]
    first_patches = rows[0]["patches"]
    if any(row["recurring"]["flow_solve"]["calls"] * first_patches != first_calls * row["patches"]
           for row in rows[1:]):
        raise ValueError("mixed flow_solve calls per patch; do not pool differing count semantics")
    held_out = {}
    for suffix, train, test in text_folds(rows, "label"):
        rate = coefficients(train)
        per_char = rate["patches_per_spoken_char"] * rate["recurring_ms_per_patch"]
        errors = [abs(r["spoken_chars"] * per_char / r["recurring_ms"] - 1) for r in test]
        cold_errors = []
        if rate["cold_reads"]:
            per_second = rate["encode_ms_per_opener_s"] + rate["prime_ms_per_opener_s"]
            for row in test:
                if cost := cold_cost(row):
                    duration, encode, prime = cost
                    cold_errors.append(abs(duration * per_second - encode - prime))
        held_out[suffix] = dict(samples=len(errors), median_absolute_relative_error=median(errors),
                                cold_reads=len(cold_errors),
                                median_cold_error_ms=median(cold_errors) if cold_errors else None)
    return dict(format="ggtts-voxcpm-cost/1", missing_labels=missing,
                fit=coefficients(rows), held_out=held_out, runs=rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--allow-partial", action="store_true")
    parser.add_argument("--summary", action="store_true", help="omit individual piece arrivals but retain all fit inputs")
    args = parser.parse_args()
    rows, missing = [], []
    try:
        for fixture in read_json(FIXTURE):
            run = args.directory / fixture["id"]
            candidates = [path for path in (run / "timing.json", run / "report/timing.json") if path.is_file()]
            if len(candidates) > 1:
                raise ValueError(f"{run}: multiple timing reports")
            if candidates:
                rows.append(measure(candidates[0], run, fixture))
            else:
                missing.append(fixture["id"])
        if missing and not args.allow_partial:
            raise ValueError(f"missing fixture labels: {', '.join(missing)}")
        report = summarize(rows, missing)
        if args.summary:
            for row in rows:
                del row["engine_pieces"]
        print(json.dumps(report, indent=2, allow_nan=False))
    except (OSError, KeyError, ValueError, TypeError, ZeroDivisionError) as error:
        parser.exit(1, f"calibration failed: {error}\n")


if __name__ == "__main__":
    main()
