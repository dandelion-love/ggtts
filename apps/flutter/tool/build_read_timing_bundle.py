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
import re
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any

APP = Path(__file__).resolve().parents[1]
PROFILE = APP / "assets/benchmark/live-read-1.json"
FORBIDDEN = {"text", "transcript", "audio", "path", "serial", "device_id"}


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


def validate_trace(data: bytes, where: str) -> dict[str, Any]:
    try:
        lines = [json.loads(line) for line in data.decode("utf-8").splitlines() if line.strip()]
    except (UnicodeError, ValueError) as exc:
        raise SystemExit(f"bundle: invalid JSONL in {where}: {exc}") from exc
    if not lines:
        raise SystemExit(f"bundle: empty trace {where}")
    for line_no, event in enumerate(lines, 1):
        if not isinstance(event, dict) or event.get("format") != "ggtts-read-timing/1":
            raise SystemExit(f"bundle: unknown timing event at {where}:{line_no}")
        if "generation_ms" in event and event.get("ev") != "read_end":
            raise SystemExit(f"bundle: generation_ms is only valid on read_end in {where}:{line_no}")
        def check(value: Any) -> None:
            if isinstance(value, dict):
                for key, child in value.items():
                    if str(key).lower() in FORBIDDEN:
                        raise SystemExit(f"bundle: forbidden field {key} in {where}:{line_no}")
                    check(child)
            elif isinstance(value, list):
                for child in value:
                    check(child)
        check(event)
    if lines[0].get("ev") != "read_start" or not isinstance(lines[0].get("read_id"), str):
        raise SystemExit(f"bundle: trace has no read_start identity: {where}")
    if "generation_ms" in lines[-1]:
        duration = lines[-1]["generation_ms"]
        if not isinstance(duration, int) or isinstance(duration, bool) or duration < 0:
            raise SystemExit(f"bundle: invalid aggregate generation_ms in {where}")
    return {"read_id": lines[0]["read_id"], "completion": lines[-1].get("status") if lines[-1].get("ev") == "read_end" else "incomplete"}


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
              profile: dict[str, Any], profile_path: Path, bundle: Path, payloads: dict[str, str]) -> tuple[dict[str, Any], list[dict[str, Any]]]:
    device, attempt = safe_id(device, "device"), safe_id(attempt, "attempt")
    host = read_json(run_dir / "report.json")
    live_path = run_dir / "live-benchmark.json"
    if live_path.exists():
        live = read_json(live_path)
        if live.get("format") != "ggtts-live-benchmark/1" or live.get("profile_id") != profile.get("id"):
            raise SystemExit(f"bundle: {run_dir} is not this live benchmark")
        if live.get("texts_sha256") != profile.get("texts_sha256"):
            raise SystemExit(f"bundle: {run_dir} fixture hash differs from profile")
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
    options = live.get("options") if isinstance(live.get("options"), dict) else {}
    render = options.get("render_document") if isinstance(options.get("render_document"), dict) else {}
    render_settings = render.get("render") if isinstance(render.get("render"), dict) else {}
    timeout = host.get("timeouts") if isinstance(host.get("timeouts"), dict) else {
        "whole_run_limit_minutes": None,
        "per_flow_limit_seconds": None,
        "cool_down_limit_seconds": None,
    }
    run = {
        "device": device,
        "attempt": attempt,
        "device_model": device_model,
        "app_revision": live.get("app_revision") if live.get("app_revision") not in {None, "not supplied"} else host.get("commit"),
        "native_revision": host.get("commit"),
        "native_artifact_sha256": host.get("native"),
        "decoder": options.get("codec_runtime_observed"),
        "model_identity": options.get("selected_model"),
        "voice_identity": (options.get("load_non_file_settings") or {}).get("speaker") if isinstance(options.get("load_non_file_settings"), dict) else None,
        "seed": (
            None if live.get("report_unavailable") is True else {
                "kind": "story_seed_salt",
                "value": render_settings.get("seed_salt") if "seed_salt" in render_settings else ("" if "seed" not in render_settings else None),
                "source": "render_document" if "seed_salt" in render_settings else (
                    "unknown_exact_seed_is_not_story_salt" if "seed" in render_settings else "core_default_empty_salt"
                ),
            }
        ),
        "settings_sha256": None if live.get("report_unavailable") is True else digest(canonical(options)),
        "profile_sha256": digest(profile_path.read_bytes()),
        "clock_units": {"event_offset": "ms since read_start", "sample_ranges": "samples at declared sample_rate"},
        "thermal": live.get("thermal"),
        "timeouts": timeout,
        "run_completion": "incomplete",
        "gate_status": host.get("speed_check", {}).get("status") if isinstance(host.get("speed_check"), dict) else None,
        "gate_passed": host.get("passed"),
    }
    live_reads = {}
    for item in live.get("reads", []):
        if not isinstance(item, dict):
            raise SystemExit(f"bundle: malformed read in {run_dir}")
        fixture_id = safe_id(str(item.get("id", "")), "fixture id")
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
            "native_artifact_sha256": run["native_artifact_sha256"],
        }
        if item:
            row["timing_snapshot"] = item.get("timing_snapshot")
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
        indexed.append(row)
    run["run_completion"] = "completed" if len(indexed) == len(fixtures) and all(r["completion"] == "completed" and r.get("trace_file") for r in indexed) else "incomplete"
    required_metadata = ("device_model", "app_revision", "native_revision", "native_artifact_sha256", "decoder", "model_identity", "seed", "settings_sha256", "profile_sha256", "thermal", "timeouts")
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
        run, indexed = build_run(Path(path), device, attempt, expected["fixtures"], profile, Path(args.profile), bundle, payloads)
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
    parser.add_argument("--run", nargs=3, action="append", metavar=("DEVICE", "ATTEMPT", "DEVICE_FLOWS_OUT"),
                        help="device slug, attempt label and one device_flows.py output directory")
    args = parser.parse_args()
    return build(args)


if __name__ == "__main__":
    raise SystemExit(main())
