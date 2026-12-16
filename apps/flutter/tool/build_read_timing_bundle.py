#!/usr/bin/env python3
"""Package device_flows output with a verified public fixture catalog and text-free traces.

Example:
  python apps/flutter/tool/build_read_timing_bundle.py --out /tmp/read-timing \
    --run fold5 gate-1 /data/fold5-gate-1 \
    --run tabs9 gate-1 /data/tabs9-gate-1
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any

APP = Path(__file__).resolve().parents[1]
PROFILE = APP / "assets/benchmark/live-read-1.json"
OUTPUT_FIELDS = {"output_session", "clock_origin", "order", "piece_id", "callback_start_ms", "elapsed_ms", "sample_rate", "piece_samples", "piece_accepted_start_frame", "epoch", "accepted_frames", "written_frames", "fifo_pending_frames", "cursor_frames", "cursor_source", "track_pending_frames", "paused"}
EVENT_FIELDS = {
    "read_start": {"format", "ev", "read_id", "origin", "offset_ms"},
    "piece_plan": {"format", "ev", "read_id", "piece_id", "order", "chars", "planned_arrival", "source_span"},
    "piece_stage": {"format", "ev", "read_id", "piece_id", "order", "stage", "status", "offset_ms", "duration_ms"},
    "piece_delivery": {"format", "ev", "read_id", "piece_id", "order", "offset_ms", "frames", "stop", "decoded_samples", "decoded_sample_rate", "trim_lead_samples", "trim_tail_samples", "sample_rate", "delivered_samples", "ranges"},
    "output_observation": {"format", "ev", "read_id", *OUTPUT_FIELDS},
    "read_end": {"format", "ev", "read_id", "status", "delivered_samples", "generation_ms"},
}
SNAPSHOT_FIELDS = {
    "format", "read_id", "clock_origin", "completion", "presentation", "generation_ms",
    "retained_audio_ms", "retained_rtf", "legacy_rtf", "estimated_retained_sample_ms",
    "pieces", "app_clock_origin", "app_clock_ms", "output_observations",
}
PIECE_FIELDS = {
    "piece_id", "order", "characters", "source_span", "planned_arrival", "stages", "frames",
    "stop", "sample_rate", "delivered_samples", "ranges", "deadline_ms", "estimated_arrival_ms",
    "reserve_ms", "shortage_ms", "retained_ms", "delivered_audio_ms", "decoded_samples",
    "decoded_sample_rate", "trim_lead_samples", "trim_tail_samples",
}
DEVICE_ID_RE = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*$")
READ_ID_RE = re.compile(r"^r[0-9]{1,9}$")
PIECE_ID_RE = re.compile(r"^(?:0|[1-9][0-9]{0,8})$")
MODEL_ID_RE = re.compile(r"^[a-z0-9][a-z0-9._-]{0,127}$")
REVISION_RE = re.compile(r"^[0-9a-f]{40}$")
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
DECODERS = {"ggml", "litert-cpu", "litert-gpu", "litert-gpu-fp16"}
VOICES = {"hk_voice_343", "hk_voice_777"}
RANGE_KINDS = {"lead", "retained", "normal_punctuation", "extra_hold"}
TRACE_STAGES = {"generate", "decode", "judge", "trim", "ordered_wait", "row_completion", "piece_ready", "callback", "delivery"}
TRACE_STAGE_STATUSES = {"observed", "estimated", "unsupported", "not_applicable"}
GATE_STATES = {"pass", "fail", "incomplete"}


def canonical(value: Any) -> bytes:
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode("utf-8")


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def read_json(path: Path) -> dict[str, Any]:
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise SystemExit(f"bundle: cannot read {path.name}: {exc}") from exc
    if not isinstance(value, dict):
        raise SystemExit(f"bundle: {path.name} must contain an object")
    return value


def safe_id(value: str, label: str) -> str:
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]*", value) or ".." in value:
        raise SystemExit(f"bundle: unsafe {label}: {value!r}")
    return value


def require_id(value: Any, pattern: re.Pattern[str], label: str) -> str:
    if not isinstance(value, str) or not pattern.fullmatch(value):
        raise SystemExit(f"bundle: invalid {label}")
    return value


def require_int(value: Any, label: str, *, minimum: int = 0, maximum: int = 2**63 - 1) -> int:
    if not isinstance(value, int) or isinstance(value, bool) or not minimum <= value <= maximum:
        raise SystemExit(f"bundle: invalid {label}")
    return value


def require_number(value: Any, label: str, *, minimum: float = 0.0, maximum: float = 1e12) -> float:
    if not isinstance(value, (int, float)) or isinstance(value, bool) or not math.isfinite(value) or not minimum <= value <= maximum:
        raise SystemExit(f"bundle: invalid {label}")
    return float(value)


def optional_int(value: Any, label: str, **bounds: int) -> None:
    if value is not None:
        require_int(value, label, **bounds)


def optional_number(value: Any, label: str, **bounds: float) -> None:
    if value is not None:
        require_number(value, label, **bounds)


def allow_keys(value: dict[str, Any], allowed: set[str], label: str) -> None:
    extra = set(value) - allowed
    if extra:
        raise SystemExit(f"bundle: {label} contains unsupported fields: {sorted(extra)}")


def validate_output(value: Any, where: str) -> None:
    if not isinstance(value, dict):
        raise SystemExit(f"bundle: invalid {where} output observation")
    allow_keys(value, OUTPUT_FIELDS, f"{where} output observation")
    if value.get("output_session") != "0" or value.get("clock_origin") != "first_pcm_callback":
        raise SystemExit(f"bundle: invalid {where} output clock or session")
    for name in OUTPUT_FIELDS - {"output_session", "clock_origin", "piece_id", "cursor_source", "paused"}:
        optional_int(value.get(name), f"{where} output {name}")
    order = value.get("order")
    if value.get("piece_id") != (str(order) if order is not None else None):
        raise SystemExit(f"bundle: invalid {where} output piece")
    elapsed = require_int(value.get("elapsed_ms"), f"{where} output time")
    require_int(value.get("sample_rate"), f"{where} output sample rate", minimum=1, maximum=192000)
    start = value.get("callback_start_ms")
    samples = value.get("piece_samples")
    accepted_start = value.get("piece_accepted_start_frame")
    if order is None:
        if any(v is not None for v in (start, samples, accepted_start)):
            raise SystemExit(f"bundle: invalid {where} terminal output fields")
    elif start is None or start > elapsed or samples is None:
        raise SystemExit(f"bundle: incomplete {where} output callback fields")
    accepted, written, fifo = (value.get(k) for k in ("accepted_frames", "written_frames", "fifo_pending_frames"))
    cursor = value.get("cursor_frames")
    pending = value.get("track_pending_frames")
    source = value.get("cursor_source")
    paused = value.get("paused")
    if value.get("epoch") is None:
        if any(v is not None for v in (accepted, written, fifo, cursor, pending, source, paused, accepted_start)):
            raise SystemExit(f"bundle: unavailable {where} output has counters")
    elif (None in (accepted, written, fifo) or written + fifo != accepted or not isinstance(paused, bool)
          or (accepted_start is not None and not 0 <= accepted - accepted_start <= samples)):
        raise SystemExit(f"bundle: inconsistent {where} output counters")
    if cursor is not None:
        if source != "audio_track_head" or written is None or pending != written - cursor:
            raise SystemExit(f"bundle: inconsistent {where} output cursor")
    elif source is not None or pending is not None:
        raise SystemExit(f"bundle: unverified {where} output cursor")


def validate_snapshot(value: Any, where: str) -> None:
    if value is None:
        return
    if not isinstance(value, dict):
        raise SystemExit(f"bundle: {where} snapshot must be an object or null")
    allow_keys(value, SNAPSHOT_FIELDS, where)
    required = SNAPSHOT_FIELDS - {"app_clock_origin", "app_clock_ms", "output_observations"}
    if not required <= set(value):
        raise SystemExit(f"bundle: {where} snapshot is missing canonical fields")
    if ("app_clock_origin" in value) != ("app_clock_ms" in value):
        raise SystemExit(f"bundle: {where} app clock fields must appear together")
    if value["format"] != "ggtts-read-timeline/1":
        raise SystemExit(f"bundle: {where} snapshot format is unsupported")
    require_id(value["read_id"], READ_ID_RE, f"{where} snapshot read_id")
    if value["clock_origin"] != "read_start" or value["presentation"] != "unknown":
        raise SystemExit(f"bundle: {where} snapshot has an unsupported clock or presentation")
    if value["completion"] not in {"completed", "cancelled", "failed", "incomplete"}:
        raise SystemExit(f"bundle: {where} snapshot completion is invalid")
    optional_int(value["generation_ms"], f"{where} generation_ms")
    optional_int(value["retained_audio_ms"], f"{where} retained_audio_ms")
    optional_number(value["retained_rtf"], f"{where} retained_rtf", maximum=1e6)
    optional_number(value["legacy_rtf"], f"{where} legacy_rtf", maximum=1e6)
    optional_int(value["estimated_retained_sample_ms"], f"{where} estimated_retained_sample_ms")
    if "app_clock_ms" in value:
        clock = value["app_clock_ms"]
        if value["app_clock_origin"] != "read_tap" or not isinstance(clock, dict):
            raise SystemExit(f"bundle: invalid {where} app clock")
        clock_keys = {"tap", "model_ready", "first_software_callback"}
        allow_keys(clock, clock_keys, f"{where} app clock")
        if set(clock) != clock_keys or any(v is not None and (not isinstance(v, int) or isinstance(v, bool) or v < 0) for v in clock.values()) or clock["tap"] != 0:
            raise SystemExit(f"bundle: invalid {where} app clock values")
    if "output_observations" in value:
        rows = value["output_observations"]
        if not isinstance(rows, list) or len(rows) > 129:
            raise SystemExit(f"bundle: invalid {where} output observations")
        for row in rows:
            validate_output(row, where)
    if not isinstance(value["pieces"], list):
        raise SystemExit(f"bundle: {where} snapshot pieces must be an array")
    for piece in value["pieces"]:
        if not isinstance(piece, dict):
            raise SystemExit(f"bundle: {where} snapshot piece must be an object")
        allow_keys(piece, PIECE_FIELDS, f"{where} snapshot piece")
        require_id(piece.get("piece_id"), PIECE_ID_RE, f"{where} snapshot piece_id")
        require_int(piece.get("order"), f"{where} snapshot order")
        require_int(piece.get("characters"), f"{where} snapshot characters", minimum=1)
        for field, allowed in (("source_span", {"start_char", "end_char"}), ("planned_arrival", {"status", "offset_ms", "duration_ms"})):
            if field in piece:
                if not isinstance(piece[field], dict):
                    raise SystemExit(f"bundle: invalid {where} {field}")
                allow_keys(piece[field], allowed, f"{where} {field}")
                if field == "source_span":
                    start = require_int(piece[field].get("start_char"), f"{where} source start")
                    end = require_int(piece[field].get("end_char"), f"{where} source end", minimum=1)
                    if end <= start:
                        raise SystemExit(f"bundle: invalid {where} source span")
                else:
                    status = piece[field].get("status")
                    if status not in {"estimated", "unsupported"}:
                        raise SystemExit(f"bundle: invalid {where} planned arrival status")
                    if status == "unsupported":
                        if set(piece[field]) != {"status"}:
                            raise SystemExit(f"bundle: unsupported {where} planned arrival has values")
                    else:
                        require_int(piece[field].get("offset_ms"), f"{where} planned arrival offset")
                        optional_int(piece[field].get("duration_ms"), f"{where} planned arrival duration")
        stages = piece.get("stages")
        if not isinstance(stages, dict):
            raise SystemExit(f"bundle: invalid {where} snapshot stages")
        allow_keys(stages, TRACE_STAGES, f"{where} stages")
        for name, stage in stages.items():
            if not isinstance(stage, dict):
                raise SystemExit(f"bundle: invalid {where} snapshot stage")
            allow_keys(stage, {"status", "offset_ms", "duration_ms"}, f"{where} snapshot stage")
            status = stage.get("status")
            if status not in TRACE_STAGE_STATUSES:
                raise SystemExit(f"bundle: invalid {where} {name} status")
            if status in {"unsupported", "not_applicable"}:
                if len(stage) != 1:
                    raise SystemExit(f"bundle: unsupported {where} stage has values")
            elif "offset_ms" in stage:
                require_int(stage["offset_ms"], f"{where} {name} offset")
                optional_int(stage.get("duration_ms"), f"{where} {name} duration")
            elif "duration_ms" in stage:
                require_int(stage["duration_ms"], f"{where} {name} duration")
            else:
                raise SystemExit(f"bundle: measured {where} stage has no measurement")
        for name in ("frames", "sample_rate", "delivered_samples", "decoded_samples", "decoded_sample_rate", "trim_lead_samples", "trim_tail_samples"):
            if name in piece:
                minimum = 1 if name in {"sample_rate", "decoded_sample_rate"} else 0
                optional_int(piece[name], f"{where} {name}", minimum=minimum)
        if piece.get("stop") is not None and piece["stop"] not in {"eos", "cancelled", "failed", "truncated"}:
            raise SystemExit(f"bundle: invalid {where} stop reason")
        for name in ("deadline_ms", "estimated_arrival_ms", "reserve_ms", "shortage_ms", "retained_ms", "delivered_audio_ms"):
            optional_number(piece.get(name), f"{where} {name}")
        ranges = piece.get("ranges")
        if not isinstance(ranges, list):
            raise SystemExit(f"bundle: invalid {where} snapshot ranges")
        for sample_range in ranges:
            if not isinstance(sample_range, dict):
                raise SystemExit(f"bundle: invalid {where} sample range")
            allow_keys(sample_range, {"kind", "start", "end"}, f"{where} sample range")
            if sample_range.get("kind") not in RANGE_KINDS:
                raise SystemExit(f"bundle: invalid {where} sample range kind")
            start = require_int(sample_range.get("start"), f"{where} sample start")
            end = require_int(sample_range.get("end"), f"{where} sample end")
            if end < start:
                raise SystemExit(f"bundle: invalid {where} sample range")


def _story_seed_record(render_settings: dict[str, Any]) -> dict[str, Any]:
    if "seed_salt" in render_settings:
        salt = render_settings["seed_salt"]
        if not isinstance(salt, str):
            raise SystemExit("bundle: render.seed_salt must be a string")
        return {
            "kind": "story_seed_salt",
            "value": "" if salt == "" else digest(salt.encode("utf-8")),
            "source": "render_document" if salt == "" else "render_document_sha256",
        }
    if "seed" in render_settings:
        return {
            "kind": "story_seed_salt",
            "value": None,
            "source": "unknown_exact_seed_is_not_story_salt",
        }
    return {
        "kind": "story_seed_salt",
        "value": "",
        "source": "core_default_empty_salt",
    }


def _validate_options(options: Any) -> None:
    if not isinstance(options, dict):
        raise SystemExit("bundle: live options must be an object")
    allowed = {
        "load_non_file_settings", "render_document", "playback_prebuffer_ms",
        "adaptive_buffer_ms", "adaptive_opening_ceiling", "adaptive_boundary_prefetch",
        "software_buffer_diagnostics", "shared_install_pins", "selected_model",
        "device_profile", "codec_runtime_observed",
    }
    allow_keys(options, allowed, "live options")
    load = options.get("load_non_file_settings")
    if not isinstance(load, dict):
        raise SystemExit("bundle: load settings metadata must be an object")
    allow_keys(load, {"threads", "offline", "engine", "device", "codec_runtime", "speaker_configured", "speaker"}, "load settings")
    if "threads" in load:
        require_int(load["threads"], "load threads", minimum=1, maximum=1024)
    if "offline" in load and not isinstance(load["offline"], bool):
        raise SystemExit("bundle: invalid load offline setting")
    if load.get("engine") not in {None, "qwen3-tts", "kitten-tts-2", "auto"}:
        raise SystemExit("bundle: invalid load engine")
    if load.get("device") not in {None, "cpu", "auto"}:
        raise SystemExit("bundle: invalid load device")
    if load.get("codec_runtime") not in {None, *DECODERS}:
        raise SystemExit("bundle: invalid configured codec runtime")
    if "speaker_configured" in load and not isinstance(load["speaker_configured"], bool):
        raise SystemExit("bundle: invalid speaker configured flag")
    if load.get("speaker") not in {None, *VOICES}:
        raise SystemExit("bundle: invalid configured speaker")
    if load.get("speaker") is not None and load.get("speaker_configured") is not True:
        raise SystemExit("bundle: speaker configuration flag disagrees")

    render_document = options.get("render_document")
    if not isinstance(render_document, dict):
        raise SystemExit("bundle: render document metadata must be an object")
    allow_keys(render_document, {"render", "output", "other_options_omitted"}, "render document")
    render = render_document.get("render")
    if not isinstance(render, dict):
        raise SystemExit("bundle: render controls must be an object")
    numeric = {"seed", "chunk_ceiling", "first_chunk_ceiling", "top_k", "top_p", "temperature", "repetition_penalty", "max_new_tokens"}
    flags = {"split_at_sentence_end"}
    choices = {"scheduler": {"auto", "sequential", "overlapped", "batched"}, "stream_unit": {"chunk", "frame", "frame_all"}}
    allow_keys(render, numeric | flags | set(choices), "render controls")
    for key, item in render.items():
        if key in numeric:
            number = require_number(item, f"render {key}", minimum=0.0, maximum=1e9)
            if key in {"seed", "chunk_ceiling", "first_chunk_ceiling", "top_k", "max_new_tokens"} and not number.is_integer():
                raise SystemExit(f"bundle: render {key} must be integral")
        elif key in flags:
            if not isinstance(item, bool):
                raise SystemExit(f"bundle: render {key} must be boolean")
        elif item not in choices[key]:
            raise SystemExit(f"bundle: invalid render {key}")
    output = render_document.get("output")
    if not isinstance(output, dict):
        raise SystemExit("bundle: output settings must be an object")
    allow_keys(output, {"stream"}, "output settings")
    if output.get("stream") not in {None, "raw", "levelled"}:
        raise SystemExit("bundle: invalid stream setting")
    if not isinstance(render_document.get("other_options_omitted"), bool):
        raise SystemExit("bundle: invalid omitted-options flag")

    require_int(options.get("playback_prebuffer_ms"), "playback prebuffer", maximum=20000)
    for key in ("adaptive_buffer_ms", "adaptive_opening_ceiling"):
        if key in options:
            require_int(options[key], key, maximum=20000)
    for key in ("adaptive_boundary_prefetch", "software_buffer_diagnostics"):
        if key in options and not isinstance(options[key], bool):
            raise SystemExit(f"bundle: invalid {key}")
    pins = options.get("shared_install_pins")
    if not isinstance(pins, dict):
        raise SystemExit("bundle: shared install pins must be an object")
    allow_keys(pins, {"model", "codec", "codec_litert"}, "shared install pins")
    if any(value is not None and (not isinstance(value, str) or not SHA256_RE.fullmatch(value)) for value in pins.values()):
        raise SystemExit("bundle: invalid shared install pin")
    model = options.get("selected_model")
    if model is not None:
        require_id(model, MODEL_ID_RE, "selected model")
    if options.get("device_profile") not in {None, "android-gpu", "android-cpu", "cpu"}:
        raise SystemExit("bundle: invalid device profile")
    if options.get("codec_runtime_observed") not in {None, *DECODERS}:
        raise SystemExit("bundle: invalid observed decoder")


def _validate_host_report(host: dict[str, Any]) -> None:
    commit = host.get("commit")
    if commit is not None and (not isinstance(commit, str) or not REVISION_RE.fullmatch(commit)):
        raise SystemExit("bundle: invalid host commit")
    if "dirty" in host and not isinstance(host["dirty"], bool):
        raise SystemExit("bundle: invalid host dirty flag")
    if "package" in host and host["package"] != "dev.ggtts.ggtts_app.uiflows":
        raise SystemExit("bundle: unexpected device flow package")
    if "build" in host and host["build"] != "debug (flutter test)":
        raise SystemExit("bundle: unexpected device flow build type")
    if "passed" in host and not isinstance(host["passed"], bool):
        raise SystemExit("bundle: invalid host run verdict")
    phone = host.get("phone")
    if not isinstance(phone, dict):
        raise SystemExit("bundle: host phone metadata must be an object")
    allow_keys(phone, {"serial", "model", "android", "soc"}, "host phone metadata")
    model = phone.get("model")
    if not isinstance(model, str) or not re.fullmatch(r"(?:SM-[A-Z0-9]{2,16}|[A-Z0-9][A-Z0-9._-]{1,31})", model):
        raise SystemExit("bundle: invalid host device model")
    for key in ("android", "soc"):
        value = phone.get(key)
        if value is not None and (not isinstance(value, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9 ._+-]{0,63}", value)):
            raise SystemExit(f"bundle: invalid host {key} metadata")
    native = host.get("native")
    if native is not None:
        if not isinstance(native, dict):
            raise SystemExit("bundle: host native artifact list must be an object")
        for name, value in native.items():
            if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9_.+-]+\.so", name) or not isinstance(value, str) or not SHA256_RE.fullmatch(value):
                raise SystemExit("bundle: invalid host native artifact digest")
    speed = host.get("speed_check")
    if speed is not None:
        if not isinstance(speed, dict) or speed.get("status") not in GATE_STATES:
            raise SystemExit("bundle: invalid host speed gate status")
    timeouts = host.get("timeouts")
    if timeouts is not None:
        if not isinstance(timeouts, dict):
            raise SystemExit("bundle: host timeouts must be an object")
        allow_keys(timeouts, {"whole_run_base_limit_seconds", "whole_run_limit_seconds", "cool_down_per_flow_limit_seconds"}, "host timeouts")
        for key, value in timeouts.items():
            optional_number(value, f"host {key}", maximum=86400.0)


def _validate_live_report(live: dict[str, Any], profile: dict[str, Any], fixtures: dict[str, Any]) -> None:
    if live.get("format") != "ggtts-live-benchmark/1" or live.get("profile_id") != profile.get("id"):
        raise SystemExit("bundle: live report identity does not match the pinned profile")
    if live.get("texts_sha256") != profile.get("texts_sha256") or not isinstance(live.get("texts_sha256"), str) or not SHA256_RE.fullmatch(live["texts_sha256"]):
        raise SystemExit("bundle: live report fixture digest is invalid")
    revision = live.get("app_revision")
    if revision not in {None, "not supplied"} and (not isinstance(revision, str) or not REVISION_RE.fullmatch(revision)):
        raise SystemExit("bundle: invalid app revision")
    if "options" in live and live["options"] is not None:
        _validate_options(live["options"])
    if "thermal" in live:
        _validate_thermal(live["thermal"])
    if live.get("timing_trace_status") not in {None, "complete", "incomplete"}:
        raise SystemExit("bundle: invalid report trace status")
    reads = live.get("reads")
    if not isinstance(reads, list):
        raise SystemExit("bundle: live report reads must be an array")
    ordered_ids = profile.get("order")
    if not isinstance(ordered_ids, list):
        raise SystemExit("bundle: profile order must be an array")
    for item in reads:
        if not isinstance(item, dict):
            raise SystemExit("bundle: malformed live read")
        allow_keys(item, {
            "id", "attempt", "size", "completed", "audio_ms", "first_audio_ms", "silence_ms",
            "longest_gap_ms", "rtf", "timing_trace_status", "timing_unavailable_reason",
            "timing_trace_jsonl", "timing_trace_file", "timing_snapshot",
        }, "live read")
        fixture_id = require_id(item.get("id"), re.compile(r"^hk-[0-9]{3}-[a-c]$"), "live fixture id")
        if fixture_id not in fixtures:
            raise SystemExit("bundle: live read names an unknown fixture")
        attempt = require_int(item.get("attempt"), "live read attempt", minimum=1, maximum=len(ordered_ids))
        if ordered_ids[attempt - 1] != fixture_id:
            raise SystemExit("bundle: live attempt does not match the pinned profile order")
        if item.get("size") != fixtures[fixture_id]["nominal_size"] or isinstance(item.get("size"), bool):
            raise SystemExit("bundle: live read size differs from the pinned fixture")
        if not isinstance(item.get("completed"), bool):
            raise SystemExit("bundle: live read completion must be boolean")
        for key in ("audio_ms", "first_audio_ms", "silence_ms", "longest_gap_ms"):
            optional_int(item.get(key), f"live read {key}")
        optional_number(item.get("rtf"), "live read RTF", maximum=1e6)
        if item.get("timing_trace_status") not in {"captured", "invalid", "unavailable"}:
            raise SystemExit("bundle: invalid per-read trace status")
        trace = item.get("timing_trace_jsonl")
        trace_file = item.get("timing_trace_file")
        if trace is not None and not isinstance(trace, str):
            raise SystemExit("bundle: timing trace must be JSONL text or null")
        if trace_file is not None and (not isinstance(trace_file, str) or not re.fullmatch(r"timing-traces/read-[0-9]{3}\.jsonl", trace_file)):
            raise SystemExit("bundle: invalid relative timing trace file")
        validate_snapshot(item.get("timing_snapshot"), f"read {fixture_id}")


def _validate_thermal(value: Any) -> None:
    if value is None:
        return
    if not isinstance(value, dict):
        raise SystemExit("bundle: thermal metadata must be an object or null")
    allow_keys(value, {"start", "end", "warning"}, "thermal metadata")
    if "warning" in value and not isinstance(value["warning"], bool):
        raise SystemExit("bundle: invalid thermal warning metadata")
    for key, reading in value.items():
        if key == "warning":
            continue
        if reading is None:
            continue
        if not isinstance(reading, dict):
            raise SystemExit("bundle: thermal reading must be an object or null")
        allow_keys(reading, {"battery_c", "status"}, "thermal reading")
        battery, status = reading.get("battery_c"), reading.get("status")
        optional_number(battery, "battery temperature", minimum=-40.0, maximum=150.0)
        optional_int(status, "thermal status", maximum=6)


def _validate_run_values(run: dict[str, Any]) -> None:
    allow_keys(run, {
        "device", "attempt", "device_model", "app_revision", "host_commit", "native_revision",
        "native_revision_source", "native_revision_relation", "native_build_sha256", "native_artifact_sha256", "decoder", "model_identity", "voice_identity",
        "seed", "settings_sha256", "profile_sha256", "clock_units", "thermal",
        "timeouts", "run_completion", "gate_status", "gate_passed", "metadata_missing",
        "metadata_complete", "report_unavailable",
    }, "run metadata")
    require_id(run.get("device"), DEVICE_ID_RE, "device")
    require_id(run.get("attempt"), DEVICE_ID_RE, "attempt")
    model = run.get("device_model")
    if not isinstance(model, str) or not re.fullmatch(r"(?:SM-[A-Z0-9]{2,16}|[A-Z0-9][A-Z0-9._-]{1,31})", model):
        raise SystemExit("bundle: unsafe or invalid device model metadata")
    for key in ("app_revision", "host_commit", "native_revision"):
        revision = run.get(key)
        if revision is not None and (not isinstance(revision, str) or not REVISION_RE.fullmatch(revision)):
            raise SystemExit(f"bundle: invalid {key} metadata")
    if run.get("native_revision_source") not in {"explicit", "host_commit_assumption", "unknown"}:
        raise SystemExit("bundle: invalid native revision source")
    if (run.get("native_revision") is None) != (run.get("native_revision_source") == "unknown"):
        raise SystemExit("bundle: native revision source disagrees with revision")
    expected_relation = (
        "unknown" if run.get("native_revision") is None or run.get("host_commit") is None else
        "assumed_host_commit" if run.get("native_revision_source") == "host_commit_assumption" else
        "matches_host_commit" if run["native_revision"] == run["host_commit"] else
        "differs_from_host_commit"
    )
    if run.get("native_revision_relation") != expected_relation:
        raise SystemExit("bundle: native revision relationship is inconsistent")
    for key in ("decoder", "model_identity"):
        value = run.get(key)
        if key == "decoder" and value is not None and value not in DECODERS:
            raise SystemExit("bundle: unknown decoder identity")
        if key == "model_identity" and value is not None:
            require_id(value, MODEL_ID_RE, key)
    voice = run.get("voice_identity")
    if voice is not None and voice not in VOICES:
        raise SystemExit("bundle: unknown voice identity")
    native = run.get("native_artifact_sha256")
    if not isinstance(native, dict):
        raise SystemExit("bundle: native artifact metadata must be a digest map")
    for filename, value in native.items():
        if not isinstance(filename, str) or not re.fullmatch(r"[A-Za-z0-9_.+-]+\.so", filename) or not isinstance(value, str) or not SHA256_RE.fullmatch(value):
            raise SystemExit("bundle: invalid native artifact digest")
    native_build = run.get("native_build_sha256")
    if native_build is not None and (not isinstance(native_build, str) or not SHA256_RE.fullmatch(native_build)):
        raise SystemExit("bundle: invalid native build identity")
    if native.get("libggtts_ffi.so") != native_build:
        raise SystemExit("bundle: native build SHA-256 must match libggtts_ffi.so")
    for key in ("settings_sha256", "profile_sha256"):
        value = run.get(key)
        if value is not None and (not isinstance(value, str) or not SHA256_RE.fullmatch(value)):
            raise SystemExit(f"bundle: invalid {key}")
    _validate_thermal(run.get("thermal"))
    timeouts = run.get("timeouts")
    timeout_keys = {"whole_run_base_limit_seconds", "whole_run_limit_seconds", "cool_down_per_flow_limit_seconds"}
    if not isinstance(timeouts, dict):
        raise SystemExit("bundle: timeouts metadata must be an object")
    allow_keys(timeouts, timeout_keys, "timeouts")
    for key, value in timeouts.items():
        optional_number(value, f"timeout {key}", maximum=86400.0)
    if run.get("gate_status") not in {None, *GATE_STATES}:
        raise SystemExit("bundle: invalid run gate status")
    if not isinstance(run.get("gate_passed"), bool) and run.get("gate_passed") is not None:
        raise SystemExit("bundle: invalid run gate verdict")
    if run.get("run_completion") not in {"completed", "incomplete"}:
        raise SystemExit("bundle: invalid run completion")
    if not isinstance(run.get("metadata_complete"), bool):
        raise SystemExit("bundle: invalid metadata completeness")
    missing = run.get("metadata_missing")
    known_missing = {"device_model", "app_revision", "host_commit", "native_revision", "native_build_sha256", "native_artifact_sha256", "decoder", "model_identity", "seed", "settings_sha256", "profile_sha256", "thermal", "timeouts"}
    if not isinstance(missing, list) or any(item not in known_missing for item in missing) or len(set(missing)) != len(missing):
        raise SystemExit("bundle: invalid metadata missing list")


def validate_trace(data: bytes, where: str) -> dict[str, Any]:
    try:
        lines = [json.loads(line) for line in data.decode("utf-8").splitlines() if line.strip()]
    except (UnicodeError, ValueError) as exc:
        raise SystemExit(f"bundle: invalid JSONL in {where}: {exc}") from exc
    if not lines:
        raise SystemExit(f"bundle: empty trace {where}")
    trace_id = None
    for line_no, event in enumerate(lines, 1):
        if not isinstance(event, dict) or event.get("format") != "ggtts-read-timing/1":
            raise SystemExit(f"bundle: unknown timing event at {where}:{line_no}")
        kind = event.get("ev")
        allowed = EVENT_FIELDS.get(kind)
        if allowed is None:
            raise SystemExit(f"bundle: unknown timing event at {where}:{line_no}")
        allow_keys(event, allowed, f"{where}:{line_no} event")
        read_id = require_id(event.get("read_id"), READ_ID_RE, f"{where}:{line_no} read_id")
        if trace_id is None:
            trace_id = read_id
        elif read_id != trace_id:
            raise SystemExit(f"bundle: mixed read IDs in {where}")
        required = {
            "read_start": {"format", "ev", "read_id", "origin", "offset_ms"},
            "piece_plan": {"format", "ev", "read_id", "piece_id", "order", "chars", "planned_arrival"},
            "piece_stage": {"format", "ev", "read_id", "piece_id", "order", "stage", "status"},
            "piece_delivery": {"format", "ev", "read_id", "piece_id", "order", "offset_ms", "frames", "stop", "sample_rate", "delivered_samples", "ranges"},
            "output_observation": EVENT_FIELDS["output_observation"],
            "read_end": {"format", "ev", "read_id", "status", "delivered_samples"},
        }[kind]
        if not required <= set(event):
            raise SystemExit(f"bundle: missing required {kind} field at {where}:{line_no}")
        if kind == "read_start":
            if line_no != 1 or event["origin"] != "read_start" or require_int(event["offset_ms"], "read_start offset") != 0:
                raise SystemExit(f"bundle: invalid read_start at {where}:{line_no}")
        elif kind in {"piece_plan", "piece_stage", "piece_delivery"}:
            require_id(event.get("piece_id"), PIECE_ID_RE, f"{where}:{line_no} piece_id")
            require_int(event.get("order"), f"{where}:{line_no} order")
            if kind == "piece_plan":
                require_int(event.get("chars"), f"{where}:{line_no} chars", minimum=1)
                planned = event["planned_arrival"]
                if not isinstance(planned, dict):
                    raise SystemExit(f"bundle: invalid planned_arrival at {where}:{line_no}")
                arrival_kind = planned.get("kind")
                if arrival_kind == "unsupported":
                    allow_keys(planned, {"kind"}, f"{where}:{line_no} planned_arrival")
                elif arrival_kind == "estimated":
                    allow_keys(planned, {"kind", "offset_ms"}, f"{where}:{line_no} planned_arrival")
                    require_int(planned.get("offset_ms"), f"{where}:{line_no} planned arrival offset")
                else:
                    raise SystemExit(f"bundle: invalid planned_arrival kind at {where}:{line_no}")
                span = event.get("source_span")
                if span is not None:
                    if not isinstance(span, dict):
                        raise SystemExit(f"bundle: invalid source_span at {where}:{line_no}")
                    allow_keys(span, {"start_char", "end_char"}, f"{where}:{line_no} source_span")
                    start = require_int(span.get("start_char"), f"{where}:{line_no} span start")
                    end = require_int(span.get("end_char"), f"{where}:{line_no} span end", minimum=1)
                    if end <= start:
                        raise SystemExit(f"bundle: invalid source_span bounds at {where}:{line_no}")
            elif kind == "piece_stage":
                if event.get("stage") not in TRACE_STAGES or event.get("status") not in TRACE_STAGE_STATUSES:
                    raise SystemExit(f"bundle: invalid stage/status at {where}:{line_no}")
                for field in ("offset_ms", "duration_ms"):
                    optional_int(event.get(field), f"{where}:{line_no} {field}")
                if event["status"] in {"unsupported", "not_applicable"}:
                    if "offset_ms" in event or "duration_ms" in event:
                        raise SystemExit(f"bundle: unsupported stage has values at {where}:{line_no}")
                elif "offset_ms" not in event and "duration_ms" not in event:
                    raise SystemExit(f"bundle: measured stage has no value at {where}:{line_no}")
            else:
                for field in ("offset_ms", "frames", "sample_rate", "delivered_samples"):
                    require_int(event.get(field), f"{where}:{line_no} {field}", minimum=1 if field == "sample_rate" else 0)
                for field in ("decoded_samples", "trim_lead_samples", "trim_tail_samples"):
                    optional_int(event.get(field), f"{where}:{line_no} {field}")
                optional_int(event.get("decoded_sample_rate"), f"{where}:{line_no} decoded_sample_rate", minimum=1)
                if event.get("stop") not in {"eos", "cancelled", "failed", "truncated"}:
                    raise SystemExit(f"bundle: invalid stop reason at {where}:{line_no}")
                ranges = event["ranges"]
                if not isinstance(ranges, list):
                    raise SystemExit(f"bundle: invalid ranges at {where}:{line_no}")
                cursor = 0
                for sample_range in ranges:
                    if not isinstance(sample_range, dict):
                        raise SystemExit(f"bundle: invalid range at {where}:{line_no}")
                    allow_keys(sample_range, {"kind", "start", "end"}, f"{where}:{line_no} range")
                    if sample_range.get("kind") not in RANGE_KINDS:
                        raise SystemExit(f"bundle: invalid range kind at {where}:{line_no}")
                    start = require_int(sample_range.get("start"), f"{where}:{line_no} range start")
                    end = require_int(sample_range.get("end"), f"{where}:{line_no} range end")
                    if start != cursor or end <= start:
                        raise SystemExit(f"bundle: invalid range bounds at {where}:{line_no}")
                    cursor = end
                if cursor != event["delivered_samples"]:
                    raise SystemExit(f"bundle: ranges do not cover delivery at {where}:{line_no}")
        elif kind == "output_observation":
            validate_output({key: event[key] for key in OUTPUT_FIELDS}, f"{where}:{line_no}")
        else:
            if event.get("status") not in {"completed", "cancelled", "failed"}:
                raise SystemExit(f"bundle: invalid terminal status at {where}:{line_no}")
            optional_int(event.get("delivered_samples"), f"{where}:{line_no} delivered_samples")
            optional_int(event.get("generation_ms"), f"{where}:{line_no} generation_ms")
            if line_no != len(lines):
                raise SystemExit(f"bundle: events follow read_end in {where}")
    if lines[0].get("ev") != "read_start" or not trace_id:
        raise SystemExit(f"bundle: trace has no read_start identity: {where}")
    if lines[-1].get("ev") != "read_end":
        raise SystemExit(f"bundle: trace has no read_end: {where}")
    return {"read_id": trace_id, "completion": lines[-1]["status"]}


def catalog(profile: dict[str, Any]) -> dict[str, Any]:
    source = (APP.parent.parent / profile.get("texts_source", "")).resolve()
    if not source.is_file() or digest(source.read_bytes()) != profile.get("texts_sha256"):
        raise SystemExit("bundle: pinned public fixture source is missing or its hash differs")
    try:
        source_rows = json.loads(source.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise SystemExit(f"bundle: invalid pinned public fixture source: {exc}") from exc
    source_by_id = {row.get("id"): row for row in source_rows if isinstance(row, dict)}
    ids = set()
    fixtures = {}
    for text in profile.get("texts", []):
        if not isinstance(text, dict) or not isinstance(text.get("id"), str):
            raise SystemExit("bundle: malformed public benchmark fixture")
        ident = safe_id(text["id"], "fixture id")
        if ident in ids:
            raise SystemExit(f"bundle: duplicate fixture id {ident}")
        ids.add(ident)
        size = text.get("size")
        if not isinstance(size, int) or size <= 0 or not isinstance(text.get("text"), str):
            raise SystemExit(f"bundle: invalid public fixture {ident}")
        pinned = source_by_id.get(ident)
        if not isinstance(pinned, dict) or pinned.get("text") != text["text"] or pinned.get("target") != size:
            raise SystemExit(f"bundle: fixture {ident} differs from pinned public source")
        passage = text["text"]
        fixtures[ident] = {
            "language": "zh-HK",
            "kind": "public_cantonese_read",
            "source": f"crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json#{ident}",
            "nominal_size": size,
            "actual_length": len(passage),
            "text": passage,
            "text_sha256": digest(passage.encode("utf-8")),
            "span_index": "unicode_scalar_end_exclusive_identity",
            "planned_spans": "from_native_trace_per_read",
        }
    if not fixtures or profile.get("texts_sha256") is None:
        raise SystemExit("bundle: profile has no pinned fixture catalog")
    return {
        "format": "ggtts-public-fixture-catalog/1",
        "profile_id": profile.get("id"),
        "source_sha256": profile["texts_sha256"],
        "fixtures": fixtures,
    }


def build_run(run_dir: Path, device: str, attempt: str, fixtures: dict[str, Any],
              profile: dict[str, Any], profile_path: Path, bundle: Path, payloads: dict[str, str],
              native_revision_override: str | None = None) -> tuple[dict[str, Any], list[dict[str, Any]]]:
    device = require_id(device, DEVICE_ID_RE, "device")
    attempt = require_id(attempt, DEVICE_ID_RE, "attempt")
    if native_revision_override is not None and not REVISION_RE.fullmatch(native_revision_override):
        raise SystemExit("bundle: --native-revision must be a full 40-character commit SHA")
    host = read_json(run_dir / "report.json")
    _validate_host_report(host)
    live_path = run_dir / "live-benchmark.json"
    if live_path.exists():
        live = read_json(live_path)
        if live.get("format") != "ggtts-live-benchmark/1" or live.get("profile_id") != profile.get("id"):
            raise SystemExit(f"bundle: {run_dir} is not this live benchmark")
        if live.get("texts_sha256") != profile.get("texts_sha256"):
            raise SystemExit(f"bundle: {run_dir} fixture hash differs from profile")
        _validate_live_report(live, profile, fixtures)
    else:
        # A device or app failure can prevent the opt-in report from being written.
        # Keep the attempt indexed using the pinned catalog, with all measurements
        # explicitly unavailable instead of manufacturing a partial trace.
        live = {
            "format": "ggtts-live-benchmark/1",
            "profile_id": profile.get("id"),
            "texts_sha256": profile.get("texts_sha256"),
            "app_revision": None,
            "options": None,
            "thermal": None,
            "reads": [],
            "report_unavailable": True,
        }
    device_model = (host.get("phone") or {}).get("model") or (live.get("device") or {}).get("model")
    if not isinstance(device_model, str) or not device_model:
        raise SystemExit(f"bundle: {run_dir} has no device model")
    options = live.get("options") if isinstance(live.get("options"), dict) else None
    if options is not None:
        _validate_options(options)
    render = options.get("render_document") if options and isinstance(options.get("render_document"), dict) else {}
    render_settings = render.get("render") if isinstance(render.get("render"), dict) else {}
    timeout = host.get("timeouts") if isinstance(host.get("timeouts"), dict) else {
        "whole_run_base_limit_seconds": None,
        "whole_run_limit_seconds": None,
        "cool_down_per_flow_limit_seconds": None,
    }
    host_commit = host.get("commit")
    native_revision = native_revision_override or host_commit
    revision_source = "explicit" if native_revision_override is not None else "host_commit_assumption" if host_commit is not None else "unknown"
    native_artifacts = host.get("native") if isinstance(host.get("native"), dict) else {}
    native_build_sha256 = native_artifacts.get("libggtts_ffi.so")
    native_relation = (
        "unknown" if native_revision is None or host_commit is None else
        "assumed_host_commit" if revision_source == "host_commit_assumption" else
        "matches_host_commit" if native_revision == host_commit else
        "differs_from_host_commit"
    )
    run = {
        "device": device,
        "attempt": attempt,
        "device_model": device_model,
        "app_revision": live.get("app_revision") if live.get("app_revision") not in {None, "not supplied"} else None,
        "host_commit": host_commit,
        "native_revision": native_revision,
        "native_revision_source": revision_source,
        "native_revision_relation": native_relation,
        "native_build_sha256": native_build_sha256,
        "native_artifact_sha256": native_artifacts,
        "decoder": options.get("codec_runtime_observed") if options else None,
        "model_identity": options.get("selected_model") if options else None,
        "voice_identity": (options.get("load_non_file_settings") or {}).get("speaker") if options and isinstance(options.get("load_non_file_settings"), dict) else None,
        "seed": None if live.get("report_unavailable") is True or options is None else _story_seed_record(render_settings),
        "settings_sha256": None if live.get("report_unavailable") is True or options is None else digest(canonical(options)),
        "profile_sha256": digest(profile_path.read_bytes()),
        "clock_units": {"event_offset": "ms since read_start", "sample_ranges": "samples at declared sample_rate"},
        "thermal": live.get("thermal"),
        "timeouts": timeout,
        "run_completion": "incomplete",
        "gate_status": host.get("speed_check", {}).get("status") if isinstance(host.get("speed_check"), dict) else None,
        "gate_passed": host.get("passed"),
        "metadata_missing": [],
        "metadata_complete": False,
    }
    _validate_run_values(run)
    live_reads = {}
    for item in live.get("reads", []):
        if not isinstance(item, dict):
            raise SystemExit(f"bundle: malformed read in {run_dir}")
        fixture_id = item.get("id")
        if not isinstance(fixture_id, str):
            raise SystemExit("bundle: malformed live fixture id")
        require_id(fixture_id, re.compile(r"^hk-[0-9]{3}-[a-c]$"), "fixture id")
        if fixture_id not in fixtures or fixture_id in live_reads:
            raise SystemExit(f"bundle: unknown or duplicate fixture {fixture_id} in {run_dir}")
        live_reads[fixture_id] = item
    indexed = []
    trace_root = bundle / "traces" / device / attempt
    for fixture_id in fixtures:
        item = live_reads.get(fixture_id)
        row: dict[str, Any] = {
            "device": device,
            "attempt": attempt,
            "fixture_id": fixture_id,
            "completion": "missing" if item is None else ("completed" if item.get("completed") is True else "incomplete"),
            "legacy_rtf": item.get("rtf") if item else None,
            "run_gate_status": run["gate_status"],
            "trace_status": item.get("timing_trace_status", "not_recorded") if item else "not_recorded",
            "model_identity": run["model_identity"],
            "voice_identity": run["voice_identity"],
            "decoder": run["decoder"],
            "app_revision": run["app_revision"],
            "native_revision": run["native_revision"],
            "host_commit": run["host_commit"],
            "native_build_sha256": run["native_build_sha256"],
            "native_artifact_sha256": run["native_artifact_sha256"],
        }
        if item:
            row["timing_snapshot"] = item.get("timing_snapshot")
            validate_snapshot(row["timing_snapshot"], f"{device}/{attempt}/{fixture_id}")
            if row["completion"] == "completed" and row["timing_snapshot"] is None:
                raise SystemExit(f"bundle: completed read {fixture_id} has no verified timing snapshot")
            rel = item.get("timing_trace_file")
            raw = item.get("timing_trace_jsonl")
            if isinstance(raw, str) and raw:
                trace_data = (raw.rstrip("\n") + "\n").encode("utf-8")
            elif isinstance(rel, str):
                candidate = (run_dir / rel).resolve()
                if not candidate.is_relative_to(run_dir.resolve()):
                    raise SystemExit(f"bundle: trace path escapes run output: {rel}")
                trace_data = candidate.read_bytes()
            else:
                trace_data = b""
            if trace_data:
                trace = validate_trace(trace_data, fixture_id)
                if row["completion"] == "completed" and trace["completion"] != "completed":
                    raise SystemExit(f"bundle: completed read {fixture_id} has no completed trace")
                if row.get("timing_snapshot") is not None and row["timing_snapshot"].get("read_id") != trace["read_id"]:
                    raise SystemExit(f"bundle: timing snapshot read_id differs from trace for {fixture_id}")
                trace_rel = Path("traces") / device / attempt / f"{fixture_id}.jsonl"
                target = bundle / trace_rel
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(trace_data)
                rel_posix = trace_rel.as_posix()
                payloads[rel_posix] = digest(trace_data)
                row["read_id"] = trace["read_id"]
                row["trace_file"] = rel_posix
                events = [json.loads(line) for line in trace_data.decode("utf-8").splitlines() if line.strip()]
                row["planned_spans"] = [
                    {"piece_id": event["piece_id"], **event["source_span"]}
                    for event in events if event.get("ev") == "piece_plan" and isinstance(event.get("source_span"), dict)
                ]
                row["span_coverage"] = "present" if row["planned_spans"] else "unavailable"
            elif row["completion"] == "completed":
                raise SystemExit(f"bundle: completed read {fixture_id} has no timing trace")
        if item is None or not row.get("trace_file"):
            row["replay_status"] = "unavailable"
        else:
            row["replay_status"] = "pending"
        allow_keys(row, {
            "device", "attempt", "fixture_id", "completion", "legacy_rtf", "run_gate_status",
            "trace_status", "model_identity", "voice_identity", "decoder", "app_revision",
            "native_revision", "native_artifact_sha256", "timing_snapshot", "read_id",
            "host_commit", "native_build_sha256",
            "trace_file", "planned_spans", "span_coverage", "replay_status",
        }, "read index entry")
        indexed.append(row)
    run["run_completion"] = "completed" if len(indexed) == len(fixtures) and all(r["completion"] == "completed" and r.get("trace_file") for r in indexed) else "incomplete"
    required_metadata = ("device_model", "app_revision", "host_commit", "native_revision", "native_build_sha256", "native_artifact_sha256", "decoder", "model_identity", "seed", "settings_sha256", "profile_sha256", "thermal", "timeouts")
    run["metadata_missing"] = [
        key for key in required_metadata
        if run.get(key) is None or run.get(key) == "unknown"
        or (key == "seed" and (not isinstance(run.get(key), dict) or run["seed"].get("value") is None))
        or (key == "native_artifact_sha256" and not run.get(key))
    ]
    if live.get("report_unavailable") is True:
        run["report_unavailable"] = True
    run["metadata_complete"] = not run["metadata_missing"]
    if run["run_completion"] == "completed" and not run["metadata_complete"]:
        run["run_completion"] = "incomplete"
    return run, indexed


def build(args: argparse.Namespace) -> int:
    profile = read_json(Path(args.profile))
    if canonical(profile) != canonical(read_json(PROFILE)):
        raise SystemExit("bundle: only the checked-in live-read-1 public fixture profile is supported")
    expected = catalog(profile)
    bundle = Path(args.out).resolve()
    if bundle.exists() and any(bundle.iterdir()):
        raise SystemExit(f"bundle: output must be empty: {bundle}")
    bundle.mkdir(parents=True, exist_ok=True)
    cat_data = (json.dumps(expected, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    (bundle / "catalog.json").write_bytes(cat_data)
    payloads = {"catalog.json": digest(cat_data)}
    runs, reads = [], []
    for device, attempt, path in args.run:
        run, indexed = build_run(
            Path(path), device, attempt, expected["fixtures"], profile, Path(args.profile), bundle,
            payloads, getattr(args, "native_revision", None),
        )
        runs.append(run)
        reads.extend(indexed)
    if not runs:
        raise SystemExit("bundle: provide at least one --run")
    manifest = {
        "format": "ggtts-read-timing-bundle/1",
        "profile_id": profile.get("id"),
        "texts_source_sha256": profile.get("texts_sha256"),
        "catalog_file": "catalog.json",
        "payloads": payloads,
        "runs": runs,
        "reads": reads,
    }
    (bundle / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"Packaged {len(reads)} indexed reads, {len(payloads) - 1} timing traces: {bundle}")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", required=True, help="new or empty output bundle directory")
    parser.add_argument("--profile", default=str(PROFILE), help="pinned public live benchmark profile")
    parser.add_argument("--native-revision", help="full native source commit SHA; if omitted, host.commit is an explicit build-at-same-revision assumption")
    parser.add_argument("--run", nargs=3, action="append", metavar=("DEVICE", "ATTEMPT", "DEVICE_FLOWS_OUT"),
                        help="device slug, attempt label and one device_flows.py output directory")
    args = parser.parse_args()
    return build(args)


if __name__ == "__main__":
    raise SystemExit(main())
