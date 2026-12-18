"""Plan and compare ordinary-reader cost experiments. This tool never accesses a phone."""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import random
import re
import statistics
from pathlib import Path

APP = Path(__file__).resolve().parents[1]
PROFILE = APP / "assets/benchmark/live-read-1.json"
MODES = ("off", "hidden", "visible")
RENDERER = "litert-gpu-fp16"
BASELINE = "9f6e1ebdce85ec76ced40fcc8e9863b76a8cd945"
MEASURES = ("render_rtf", "native_rtf", "first_handoff_ms", "retained_start_ms",
            "gap_count", "worst_gap_ms", "gap_ms")
HEX = re.compile(r"^[0-9a-f]{64}$")
PLAN_FORMAT = "ggtts-read-cost-plan/1"
REPORT_FORMAT = "ggtts-read-cost-result/1"


def read_json(path):
    return json.loads(Path(path).read_text(encoding="utf-8-sig"))


def digest(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def save(path, value):
    Path(path).write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def profile():
    data = read_json(PROFILE)
    texts = {row["id"]: row for row in data["texts"]}
    if len(texts) != 24 or set(data["order"]) != set(texts):
        raise ValueError("expected the fixed 24-label fixture")
    return data, texts


def plan(seed, pilot, candidate):
    if not re.fullmatch(r"[0-9a-f]{40}", candidate) or candidate == BASELINE:
        raise ValueError("candidate needs a pinned distinct source commit")
    data, texts = profile()
    labels = list(data["order"])
    if pilot:
        labels = sorted(labels, key=lambda label: (texts[label]["size"], label))[:1]
    random.Random(seed).shuffle(labels)
    jobs = []
    devices = ("fold5",) if pilot else ("fold5", "tab-s9")
    for device in devices:
        for state in (("resident",) if pilot else ("cold", "resident")):
            for mode in MODES:
                for phase, arms in (("control", "AA"), ("comparison", "ABBA")):
                    for index, arm in enumerate(arms):
                        jobs.append(dict(
                            id=f"{device}-{state}-{mode}-{phase}-{index}",
                            device=device, state=state, mode=mode, phase=phase,
                            index=index, build=arm,
                            labels=labels[::-1] if index >= 2 else list(labels),
                        ))
    if not pilot:
        priority = {("fold5", "resident", "off"): 0, ("tab-s9", "resident", "off"): 1}
        jobs.sort(key=lambda job: priority.get((job["device"], job["state"], job["mode"]), 2))
    return dict(format=PLAN_FORMAT, pilot=pilot, seed=seed,
                fixture_sha256=data["texts_sha256"], builds={"A": BASELINE, "B": candidate}, jobs=jobs)


def runtime_input(document, job_id, label=None):
    job = next((job for job in document["jobs"] if job["id"] == job_id), None)
    if job is None:
        raise ValueError("unknown job")
    data, texts = profile()
    if document.get("fixture_sha256") != data["texts_sha256"]:
        raise ValueError("plan names a different fixture")
    if (job["state"] == "cold") != (label is not None):
        raise ValueError("cold jobs require one --label per process; resident jobs run the whole order")
    labels = [label] if label else job["labels"]
    if any(key not in job["labels"] for key in labels):
        raise ValueError("label not in this job")
    return dict(cost_mode=job["mode"], cost_job=job_id,
                cost_warmup=texts[data["warmup"]]["text"] if job["state"] == "resident" else None,
                ladder=[dict(size=texts[key]["size"], label=key, text=texts[key]["text"]) for key in labels])


def replace_once(source, before, after):
    if source.count(before) != 1:
        raise ValueError(f"expected one compatible source anchor: {before[:80]}")
    return source.replace(before, after)


DART_PROBE = """
// Local experiment overlay; an ordinary reader outside the harness never sets this mode.
String? ggttsCostMode;
Map<String, Object?> Function()? ggttsCostReceipt;

bool _ggttsCostTrace(bool normal, bool benchmark, Map<String, Object?> Function() evidence) {
  if (ggttsCostMode == null) return normal;
  if (benchmark) throw StateError('cost study requires an ordinary read');
  ggttsCostReceipt = evidence;
  return ggttsCostMode != 'off';
}
"""


def patch_sources(checkout, check=False):
    """Prepare identical test-only edits in a disposable checkout."""
    root = Path(checkout) / "apps/flutter"
    main_file = root / "lib/main.dart"
    chart_file = root / "lib/read_chart.dart"
    flows_file = root / "integration_test/app_flows_test.dart"
    main = main_file.read_text(encoding="utf-8")
    if not chart_file.is_file():
        raise ValueError("The legacy chart probe needs a pre-removal checkout such as v1.0.11")
    chart = chart_file.read_text(encoding="utf-8")
    flows = flows_file.read_text(encoding="utf-8")

    main = replace_once(main, "void main() => runApp(const ReadApp());",
                        DART_PROBE + "\nvoid main() => runApp(const ReadApp());")
    main = replace_once(main, "if (observeEvidence) 'observeEvidence': true,",
                        "if (ggttsCostMode == null && observeEvidence) 'observeEvidence': true,")
    main = replace_once(main, "if (followAudio || followHandoff || followGeneration)\n            'followEvidence': true,",
                        "if (ggttsCostMode == null && (followAudio || followHandoff || followGeneration))\n"
                        "            'followEvidence': true,")
    main = replace_once(main, "        final request = <String, Object?>{\n          'port': port.sendPort,\n          if (benchmarkText != null) 'benchmark': true,",
                        "        if (ggttsCostMode != null) _playbackDiagnostics = ggttsCostMode != 'off';\n"
                        "        final request = <String, Object?>{\n          'port': port.sendPort,\n          if (benchmarkText != null) 'benchmark': true,")
    main = replace_once(main, "'captureReadTiming': _playbackDiagnostics || benchmarkText != null,", """
          'captureReadTiming': _ggttsCostTrace(
            _playbackDiagnostics || benchmarkText != null,
            benchmarkText != null,
            () {
              final chart = ReadChartModel.of(_deliveryTimings);
              final positiveGaps = chart.pieces.map((p) => p.waitMs).where((ms) => ms > 0);
              return {
                'mode': ggttsCostMode,
                'ordinary': benchmarkText == null,
                'trace_requested': ggttsCostMode != 'off',
                'renderer': _activeCodecRuntime,
                'voice': _speaker,
                'resident': _modelReused,
                'has_timing_error': _readTimingUnavailableReason != null,
                'trace': List<String>.of(_readTimingEvents),
                'render_wait_ms': _deliveryTimings.fold<int>(0, (sum, d) => sum + d.waitMs),
                'audio_ms': chart.audioMs,
                'first_handoff_ms': _firstAudioAfter?.inMilliseconds,
                'gap_count': positiveGaps.length,
                'gap_ms': chart.waitMs,
                'worst_gap_ms': positiveGaps.fold<int>(0, (a, b) => a > b ? a : b),
              };
            },
          ),""".strip())
    main = replace_once(main, "if (_playbackDiagnostics) ...[",
                        "if (_playbackDiagnostics && ggttsCostMode != 'hidden') ...[")
    main = replace_once(main, "ReadChart(snapshot: _readChartSnapshot),",
                        "if (ggttsCostMode == null || ggttsCostMode == 'visible')\n"
                        "                            ReadChart(snapshot: _readChartSnapshot),")
    chart = replace_once(chart, "class ReadChartPainter extends CustomPainter",
                         "int ggttsCostPaints = 0;\n\nclass ReadChartPainter extends CustomPainter")
    chart = replace_once(chart, "  void paint(Canvas canvas, Size size) {",
                         "  void paint(Canvas canvas, Size size) {\n    ggttsCostPaints++;")
    flows = replace_once(flows, "import 'package:ggtts_app/main.dart';",
                         "import 'package:ggtts_app/main.dart';\n"
                         "import 'package:ggtts_app/read_chart.dart' show ggttsCostPaints;")
    flows = replace_once(flows, "      .cast<String, Object?>();\n}",
                         "      .cast<String, Object?>();\n"
                         "  ggttsCostMode = _texts['cost_mode'] as String?;\n}")
    flows = replace_once(flows, "    await tap(find.text(button));\n    var uiEmptyTransitions",
                         "    ggttsCostReceipt = null;\n    final costPaintsBefore = ggttsCostPaints;\n"
                         "    await tap(find.text(button));\n    var uiEmptyTransitions")
    flows = replace_once(flows, "    record.reads.add(read);",
                         """    if (ggttsCostMode != null) {
      final evidence = ggttsCostReceipt?.call();
      read['cost'] = {
        if (evidence != null) ...evidence,
        'job': _texts['cost_job'],
        'chart_paints': ggttsCostPaints - costPaintsBefore,
      };
    }
    record.reads.add(read);""")
    flows_found = list(re.finditer(r"(?m)^  flow\(\s*'size-ladder',\s*\(d\) async \{", flows))
    if len(flows_found) != 1:
        raise ValueError("expected one compatible size-ladder flow")
    lo = flows_found[0].start()
    hi = flows.index("  // A finished read spoken again", lo)
    ladder = flows[lo:hi]
    ready = re.search(r"(?m)^( +)await d.ready\(\);$", ladder)
    complete = re.search(r"(?m)^( +)d.mustComplete\(read\);$", ladder)
    if ready is None or complete is None:
        raise ValueError("unsupported size-ladder acquisition flow")
    check_read = """if (ggttsCostMode != null) {
  final cost = read['cost'] as Map?;
  final trace = cost?['trace'] as List?;
  if (cost?['ordinary'] != true ||
      cost?['renderer'] != 'litert-gpu-fp16' ||
      cost?['voice'] != 'hk_voice_343' ||
      (ggttsCostMode == 'off' ? trace?.isNotEmpty == true : trace?.isNotEmpty != true) ||
      (((cost?['chart_paints'] as int?) ?? 0) > 0) != (ggttsCostMode == 'visible') ||
      cost?['has_timing_error'] == true) {
    throw StateError('ordinary-reader cost route mismatch; stop this block');
  }
}"""
    warmup = """if (ggttsCostMode != null) {
  await d.tap(find.byKey(const Key('voice')));
  await d.pump(500);
  await d.tap(find.text('hk_voice_343').last);
}
final costWarmup = _texts['cost_warmup'];
if (costWarmup is String) {
  await d.enterText(costWarmup);
  d.mustComplete(await d.speak('cost warmup'));
  await d.discard();
}"""
    for anchor, extra in ((complete, check_read), (ready, warmup)):
        offset = anchor.end()
        ladder = ladder[:offset] + "\n" + "\n".join(anchor[1] + line for line in extra.splitlines()) + ladder[offset:]
    flows = flows[:lo] + ladder + flows[hi:]
    if not check:
        for path, content in ((main_file, main), (chart_file, chart), (flows_file, flows)):
            path.write_text(content, encoding="utf-8", newline="\n")


def collect(plan_doc, job_id, app_report, sidecar):
    job = next((job for job in plan_doc["jobs"] if job["id"] == job_id), None)
    if job is None:
        raise ValueError("unknown job")
    flow = next((flow for flow in app_report.get("flows", []) if flow.get("name") == "size-ladder"), None)
    if flow is None:
        raise ValueError("missing ordinary size-ladder flow")
    numbers = ("render_wait_ms", "audio_ms", "first_handoff_ms", "gap_count", "gap_ms",
               "worst_gap_ms", "chart_paints")
    flags = ("ordinary", "trace_requested", "resident", "has_timing_error")
    rows = []
    for read in flow.get("reads", []):
        if read.get("label") == "cost warmup":
            continue
        if read.get("label") not in job["labels"]:
            raise ValueError("unregistered read label")
        captured = read.get("cost") or {}
        row = {key: captured[key] for key in numbers
               if type(captured.get(key)) is int and 0 <= captured[key] <= 2**31 - 1}
        row.update({key: captured[key] for key in flags if type(captured.get(key)) is bool})
        if "trace" in captured:
            row["trace"] = captured["trace"]
        for key, accepted in (
            ("mode", (job["mode"],)), ("job", (job_id,)),
            ("renderer", (RENDERER,)), ("voice", ("hk_voice_343",)),
        ):
            if captured.get(key) in accepted:
                row[key] = captured[key]
        row.update(label=read["label"], ended="completed" if read.get("ended") == "completed" else "failed")
        for key in ("started_epoch_ms", "ended_epoch_ms"):
            if finite(read.get(key)):
                row[key] = read[key]
        if not isinstance(row.get("trace", []), list):
            raise ValueError("timing trace must be an array")
        try:
            validate_trace_privacy(row.get("trace", []))
        except (SystemExit, ValueError, TypeError):
            # Keep the failure and measurements but no unvalidated raw payload.
            row.pop("trace", None)
            row["has_timing_error"] = True
        retained = sidecar.get("retained_starts", {}).get(row["label"], {})
        if (retained.get("source") == "observed_retained_boundary"
                and finite(retained.get("offset_ms"))
                and HEX.fullmatch(str(retained.get("evidence_sha256", "")))):
            row["retained_start_ms"] = retained["offset_ms"]
            row["retained_source"] = retained["source"]
            row["retained_evidence_sha256"] = retained["evidence_sha256"]
        rows.append(row)
    temperatures = ("battery_start_c", "processor_start_c", "battery_end_c", "processor_end_c")
    metadata = {key: sidecar[key] for key in temperatures
                if finite(sidecar.get(key)) and sidecar[key] <= 150}
    if type(sidecar.get("cooling_timeout")) is bool:
        metadata["cooling_timeout"] = sidecar["cooling_timeout"]
    for key in ("source_commit", "app_sha256", "native_sha256", "model_sha256", "settings_sha256"):
        pattern = r"[0-9a-f]{40}" if key == "source_commit" else r"[0-9a-f]{64}"
        if isinstance(sidecar.get(key), str) and re.fullmatch(pattern, sidecar[key]):
            metadata[key] = sidecar[key]
    for key, accepted in (
        ("abi", ("arm64-v8a",)), ("build_mode", ("debug",)),
        ("display", ("folded", "unfolded", "tab-native")),
        ("power", ("battery", "usb", "ac", "wireless")),
    ):
        if sidecar.get(key) in accepted:
            metadata[key] = sidecar[key]
    if isinstance(sidecar.get("os"), str) and re.fullmatch(r"Android [0-9]{1,2}(\.[0-9]{1,2})?", sidecar["os"]):
        metadata["os"] = sidecar["os"]
    fields = {"graph", "clock", "live_rows", "capacity_rows", "start_ms", "end_ms",
              "deadline_ms", "label", "row_epoch"}
    occupancy_digest = sidecar.get("occupancy_evidence_sha256")
    if isinstance(occupancy_digest, str) and HEX.fullmatch(occupancy_digest):
        metadata["occupancy_evidence_sha256"] = occupancy_digest
    if "occupancy" in sidecar:
        metadata["occupancy"] = [
            {k: v for k, v in row.items() if k in fields and finite(v)}
            | {k: row[k] for k, allowed in (
                ("graph", ("talker", "predictor")), ("clock", ("verified_render_origin",)),
                ("label", job["labels"]),
            ) if row.get(k) in allowed}
            for row in sidecar["occupancy"] if isinstance(row, dict)
        ]
    return {"job": job_id, "metadata": metadata, "reads": rows, "flow_passed": flow.get("passed") is True}


def unique_json_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate trace field")
        result[key] = value
    return result


def validate_trace_privacy(lines):
    if not lines:
        return
    # Author both app versions from the same copier. The base release validator
    # predates Android output rows, which have their own strictly numeric shape.
    from build_read_timing_bundle import validate_trace
    decoded = [json.loads(line, object_pairs_hook=unique_json_object) for line in lines]
    if not all(isinstance(event, dict) for event in decoded):
        raise ValueError("timing event is not an object")
    output_fields = {"format", "ev", "read_id", "output_session", "clock_origin", "order",
                     "piece_id", "callback_start_ms", "elapsed_ms", "sample_rate", "piece_samples",
                     "piece_accepted_start_frame", "epoch", "accepted_frames", "written_frames",
                     "fifo_pending_frames", "cursor_frames", "cursor_source", "track_pending_frames", "paused"}
    native = []
    for line, event in zip(lines, decoded):
        if event.get("ev") != "output_observation":
            native.append(line)
            continue
        if (set(event) != output_fields or event["format"] != "ggtts-read-timing/1"
                or event["read_id"] != decoded[0].get("read_id") or event["output_session"] != "0"
                or event["clock_origin"] != "first_pcm_callback"
                or event["piece_id"] != (str(event["order"]) if event["order"] is not None else None)
                or event["cursor_source"] not in (None, "audio_track_head")
                or (event["paused"] is not None and type(event["paused"]) is not bool)):
            raise ValueError("invalid redacted Android timing observation")
        for key in output_fields - {"format", "ev", "read_id", "output_session", "clock_origin",
                                    "piece_id", "cursor_source", "paused"}:
            value = event[key]
            if value is not None and (type(value) is not int or value < 0):
                raise ValueError("non-numeric Android timing payload")
    validate_trace(("\n".join(native) + "\n").encode(), "cost trace")


def p90(values):
    return sorted(values)[math.ceil(.9 * len(values)) - 1] if values else None


def summary(values):
    return {"n": len(values), "median": statistics.median(values) if values else None,
            "p90": p90(values), "worst": max(values, default=None)}


def finite(value):
    return type(value) in (int, float) and math.isfinite(value) and value >= 0


def metadata_problems(data, state):
    missing = []
    if not re.fullmatch(r"[0-9a-f]{40}", str(data.get("source_commit", ""))):
        missing.append("source_commit")
    for key in ("app_sha256", "native_sha256", "model_sha256", "settings_sha256"):
        if not HEX.fullmatch(str(data.get(key, ""))):
            missing.append(key)
    for key in ("os", "abi", "build_mode", "display", "power"):
        if not isinstance(data.get(key), str) or not data[key]:
            missing.append(key)
    for key in ("battery_start_c", "processor_start_c", "battery_end_c", "processor_end_c"):
        if not finite(data.get(key)):
            missing.append(key)
    if state == "cold" and (data.get("cooling_timeout") is not False or any(
        not finite(data.get(key)) or data[key] > 33 for key in ("battery_start_c", "processor_start_c")
    )):
        missing.append("cold gate")
    return missing


def row_problems(row, job):
    problems = []
    mode = job["mode"]
    if row.get("ended") != "completed":
        problems.append("output failure")
    if row.get("renderer") != RENDERER:
        problems.append("renderer mismatch")
    if row.get("voice") != "hk_voice_343":
        problems.append("voice mismatch")
    if row.get("resident") is not (job["state"] == "resident"):
        problems.append("load-state mismatch")
    if row.get("job") != job["id"] or row.get("mode") != mode or row.get("ordinary") is not True:
        problems.append("ordinary route mismatch")
    traced = mode != "off"
    if row.get("trace_requested") is not traced or bool(row.get("trace")) is not traced or row.get("has_timing_error"):
        problems.append("trace mismatch")
    if traced and row.get("trace"):
        try:
            validate_trace_privacy(row["trace"])
            events = [json.loads(line) for line in row["trace"]]
            terminal = next(event for event in reversed(events) if event["ev"] == "read_end")
            deliveries = [e for e in events if e["ev"] == "piece_delivery" and e["delivered_samples"]]
            if (terminal["status"] != row.get("ended") or not deliveries
                    or terminal["delivered_samples"] != sum(e["delivered_samples"] for e in deliveries)):
                raise ValueError("native terminal does not match PCM delivery")
            duration = sum(e["delivered_samples"] * 1000 / e["sample_rate"] for e in deliveries)
            if not finite(row.get("audio_ms")) or abs(row["audio_ms"] - duration) > len(deliveries):
                raise ValueError("native and app audio durations differ")
        except (SystemExit, ValueError, TypeError, KeyError, StopIteration):
            problems.append("incomplete or invalid trace")
    if not finite(row.get("chart_paints")) or (row["chart_paints"] > 0) != (mode == "visible"):
        problems.append("chart mismatch")
    if (not finite(row.get("started_epoch_ms")) or not finite(row.get("ended_epoch_ms"))
            or row["started_epoch_ms"] > row["ended_epoch_ms"]):
        problems.append("read order timestamp unavailable")
    for key in ("render_wait_ms", "audio_ms", "first_handoff_ms", "gap_count", "worst_gap_ms", "gap_ms"):
        if not finite(row.get(key)) or (key == "audio_ms" and row[key] == 0):
            problems.append(f"unavailable {key}")
    return problems


def native_generation(row):
    for line in reversed(row.get("trace") or []):
        event = json.loads(line)
        if event.get("ev") == "read_end":
            value = event.get("generation_ms")
            return value if finite(value) else None
    return None


def metrics(row):
    audio = row["audio_ms"]
    result = {key: row.get(key) for key in MEASURES}
    result["render_rtf"] = row["render_wait_ms"] / audio
    native = native_generation(row)
    if native is not None:
        result["native_rtf"] = native / audio
    # Modelled sample onset or a bare track cursor is not observed start.
    if (row.get("retained_source") != "observed_retained_boundary"
            or not HEX.fullmatch(str(row.get("retained_evidence_sha256", "")))
            or not finite(row.get("retained_start_ms"))):
        result["retained_start_ms"] = None
    return result


def occupancy_report(receipts):
    """Summarize verified nonoverlapping graph passes and joins to missed deadlines.

    An optional metadata.occupancy array holds candidate-reader observations from
    a separate instrument. Times must be in a calibration-pinned shared clock.
    """
    bins, matched, excluded = {}, {}, 0
    for receipt in receipts:
        spans = {}
        meta = receipt.get("metadata", {})
        evidence = meta.get("occupancy_evidence_sha256")
        for row in meta.get("occupancy", []):
            if not isinstance(row, dict):
                excluded += 1
                continue
            graph, clock = row.get("graph"), row.get("clock")
            live, capacity = row.get("live_rows"), row.get("capacity_rows")
            start, end, deadline = row.get("start_ms"), row.get("end_ms"), row.get("deadline_ms")
            passage = row.get("label")
            epoch = row.get("row_epoch")
            if (graph not in ("talker", "predictor") or clock != "verified_render_origin"
                    or type(live) is not int or type(capacity) is not int
                    or not 1 <= live <= capacity or not finite(start) or not finite(end) or end < start
                    or passage not in {r.get("label") for r in receipt.get("reads", [])}
                    or type(epoch) is not int or epoch < 0):
                excluded += 1
                continue
            spans.setdefault((passage, graph), []).append((start, end, live, capacity, deadline))
        for (passage, graph), passes in spans.items():
            last = -1
            for start, end, live, capacity, deadline in sorted(passes, key=lambda row: row[:2]):
                if start < last:
                    excluded += 1
                    continue
                last = end
                bucket = bins.setdefault((graph, live, capacity - live), {"passes": 0, "elapsed_ms": 0.0})
                bucket["passes"] += 1
                bucket["elapsed_ms"] += end - start
                control = meta.get("cost_control_p90_ms")
                if (HEX.fullmatch(str(evidence)) and live == 1 and capacity > live
                        and finite(control) and finite(deadline)
                        and start <= deadline < end and end - start > control):
                    matched.setdefault((receipt.get("job"), passage), []).append(
                        dict(graph=graph, start_ms=start, end_ms=end, deadline_ms=deadline,
                             control_gap_p90_ms=control, evidence_sha256=evidence))
    # Never add elapsed times across graph kinds: the observations can overlap.
    rows = [dict(graph=k[0], live_rows=k[1], padded_rows=k[2], **v) for k, v in sorted(bins.items())]
    return {"groups": rows, "excluded": excluded, "repeated_missed_labels": len(matched),
            "deadline_overlaps": [dict(job=job, label=label, intervals=intervals)
                                  for (job, label), intervals in sorted(matched.items())],
            "decision": "one-live-row experiment supported" if len({job for job, _ in matched}) >= 2 else "inconclusive"}


def classify(first, reverse, control):
    if control is None or not first or not reverse:
        return "inconclusive"
    a, b = statistics.median(first), statistics.median(reverse)
    if a * b <= 0 or min(abs(a), abs(b)) <= control:
        return "within-control-or-disagrees"
    return "B-higher" if a > 0 else "B-lower"


def compare(document, receipts):
    if document.get("format") != PLAN_FORMAT:
        raise ValueError("unsupported plan")
    if document["pilot"] and document != plan(document["seed"], True, document["builds"]["B"]):
        raise ValueError("pilot plan does not match the registered short matrix")
    jobs = {j["id"]: j for j in document["jobs"]}
    by_job = {}
    for receipt in receipts:
        job_id = receipt.get("job")
        if job_id not in jobs:
            raise ValueError("receipt does not belong to this plan")
        by_job.setdefault(job_id, []).append(receipt)
    groups = {}
    for job in jobs.values():
        group = groups.setdefault((job["device"], job["state"], job["mode"]), {})
        group[(job["phase"], job["index"])] = job
    pinned = {}
    for job_id, files in by_job.items():
        job = jobs[job_id]
        for receipt in files:
            metadata = receipt.get("metadata", {})
            pinned.setdefault((job["device"], job["build"]), set()).add(tuple(
                metadata.get(field) for field in ("source_commit", "app_sha256", "native_sha256")
            ))
    blocks, verified = [], {}
    for (device, state, mode), group in groups.items():
        errors, metadata, series = [], {}, {}
        last_end = -1
        for key, job in group.items():
            files = by_job.get(job["id"], [])
            rows = []
            for receipt in files:
                receipt_rows = receipt.get("reads", [])
                rows.extend(receipt_rows)
                side = receipt.get("metadata", {})
                if state == "cold" and len(receipt_rows) != 1:
                    errors.append(f"{job['id']}: cold receipt must be one process and read")
                errors.extend(f"{job['id']}: {reason}" for reason in metadata_problems(side, state))
                if side.get("source_commit") != document["builds"][job["build"]]:
                    errors.append(f"{job['id']}: source commit mismatch")
                if len(pinned[(device, job["build"])]) != 1:
                    errors.append(f"{job['id']}: APK or native hash changed across device modes")
                stable = {field: side.get(field) for field in (
                    "app_sha256", "native_sha256", "model_sha256", "settings_sha256",
                    "os", "abi", "build_mode", "display", "power",
                )}
                if job["build"] in metadata and metadata[job["build"]] != stable:
                    errors.append(f"{job['id']}: same-build provenance mismatch")
                metadata[job["build"]] = stable
                if receipt.get("flow_passed") is not True:
                    errors.append(f"{job['id']}: flow failed")
            if [row.get("label") for row in rows] != job["labels"]:
                errors.append(f"{job['id']}: incomplete or out-of-order labels")
            cleaned = {}
            for row in rows:
                start, end = row.get("started_epoch_ms"), row.get("ended_epoch_ms")
                if finite(start) and finite(end) and start < last_end:
                    errors.append(f"{job['id']}: acquisition order mismatch")
                if finite(end):
                    last_end = max(last_end, end)
                problems = row_problems(row, job)
                if problems:
                    errors.extend(f"{job['id']}/{row.get('label')}: {reason}" for reason in problems)
                else:
                    cleaned[row["label"]] = row
            series[key] = cleaned
        if metadata.keys() == {"A", "B"}:
            fields = set(metadata["A"]) - {"app_sha256", "native_sha256"}
            if any(metadata["A"][key] != metadata["B"][key] for key in fields):
                errors.append("cross-build conditions mismatch")
        contrasts = {}
        for measure in MEASURES:
            def differences(left, right):
                lrows, rrows = series[left], series[right]
                pairs = {}
                for label in sorted(lrows.keys() & rrows.keys()):
                    a, b = metrics(lrows[label])[measure], metrics(rrows[label])[measure]
                    if a is not None and b is not None:
                        pairs[label] = b - a
                return pairs
            control = differences(("control", 0), ("control", 1))
            first = differences(("comparison", 0), ("comparison", 1))
            reverse = differences(("comparison", 3), ("comparison", 2))
            limit = p90([abs(value) for value in control.values()])
            verdict = classify(list(first.values()), list(reverse.values()), limit)
            complete = all(len(values) == len(group["control", 0]["labels"])
                           for values in (control, first, reverse))
            contrasts[measure] = {
                "control_absolute_p90": limit, "first": summary(list(first.values())),
                "reverse": summary(list(reverse.values())), "first_by_label": first, "reverse_by_label": reverse,
                "verdict": "inconclusive" if errors or document["pilot"] or not complete else verdict,
            }
        aggregate = {}
        for (phase, index), rows in series.items():
            audio = sum(r["audio_ms"] for r in rows.values())
            render = sum(r["render_wait_ms"] for r in rows.values())
            native = [native_generation(r) for r in rows.values()]
            native_total = sum(native) if native and all(n is not None for n in native) else None
            aggregate[f"{phase}-{index}"] = {
                "n": len(rows), "render_wait_ms": render, "audio_ms": audio,
                "aggregate_render_rtf": render / audio if audio else None,
                "native_generation_ms": native_total,
                "aggregate_native_rtf": native_total / audio if audio and native_total is not None else None,
                "gap_count": sum(r["gap_count"] for r in rows.values()),
                "worst_gap_ms": max((r["worst_gap_ms"] for r in rows.values()), default=None),
            }
        if not errors:
            verified[(device, state, mode)] = series
        blocks.append(dict(device=device, state=state, mode=mode,
                           status="inconclusive" if errors or document["pilot"] else "matched",
                           errors=errors, contrasts=contrasts, aggregate=aggregate))
    good_jobs = {job["id"] for block in blocks if block["status"] == "matched"
                 for job in jobs.values()
                 if (job["device"], job["state"], job["mode"]) == (block["device"], block["state"], block["mode"])}
    control_gaps = {(b["device"], b["state"], b["mode"]): b["contrasts"]["worst_gap_ms"]["control_absolute_p90"]
                    for b in blocks if b["status"] == "matched"}
    candidate_rows = []
    for receipt in receipts:
        job = jobs[receipt["job"]]
        if job["build"] == "B" and receipt["job"] in good_jobs:
            limit = control_gaps[(job["device"], job["state"], job["mode"])]
            candidate_rows.append(dict(receipt, metadata=dict(receipt["metadata"], cost_control_p90_ms=limit)))
    occupancy = {
        device: occupancy_report([r for r in candidate_rows if jobs[r["job"]]["device"] == device])
        for device in sorted({job["device"] for job in jobs.values()})
    }
    mode_differences = []
    for (device, state, mode), later in verified.items():
        if mode == "off":
            continue
        earlier_mode = "off" if mode == "hidden" else "hidden"
        earlier = verified.get((device, state, earlier_mode))
        if earlier is None:
            continue
        for build, positions in (("A", (0, 3)), ("B", (1, 2))):
            values = {}
            for metric in MEASURES:
                repeats = []
                for index in positions:
                    a = earlier["comparison", index]
                    b = later["comparison", index]
                    diffs = []
                    for label in sorted(a.keys() & b.keys()):
                        lo, hi = metrics(a[label])[metric], metrics(b[label])[metric]
                        if lo is not None and hi is not None:
                            diffs.append(hi - lo)
                    repeats.append(summary(diffs))
                values[metric] = repeats
            mode_differences.append(dict(device=device, state=state, build=build,
                                         earlier=earlier_mode, later=mode,
                                         scope="timing observer" if mode == "hidden" else "populated timing panel and live chart",
                                         status="descriptive; mode order is not counterbalanced",
                                         metrics=values))
    return dict(format=REPORT_FORMAT, pilot=document["pilot"], fixture_sha256=document["fixture_sha256"],
                pilot_go=document["pilot"] and bool(blocks) and all(not b["errors"] for b in blocks),
                blocks=blocks, mode_differences=mode_differences, occupancy=occupancy, builds=document["builds"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    command = sub.add_parser("patch")
    command.add_argument("checkout")
    command.add_argument("--check", action="store_true")
    command = sub.add_parser("plan")
    command.add_argument("out")
    command.add_argument("--candidate", required=True)
    command.add_argument("--seed", type=int, default=1060)
    command.add_argument("--pilot", action="store_true")
    command.add_argument("--pilot-receipt")
    command = sub.add_parser("input")
    command.add_argument("plan")
    command.add_argument("job")
    command.add_argument("out")
    command.add_argument("--label")
    command = sub.add_parser("collect")
    command.add_argument("plan")
    command.add_argument("job")
    command.add_argument("app_report")
    command.add_argument("metadata")
    command.add_argument("out")
    command = sub.add_parser("compare")
    command.add_argument("plan")
    command.add_argument("out")
    command.add_argument("receipts", nargs="*")
    args = parser.parse_args()
    try:
        if args.command == "patch":
            patch_sources(args.checkout, args.check)
        elif args.command == "plan":
            if not args.pilot:
                pilot = read_json(args.pilot_receipt) if args.pilot_receipt else {}
                if (pilot.get("format") != REPORT_FORMAT or pilot.get("pilot_go") is not True
                        or pilot.get("fixture_sha256") != profile()[0]["texts_sha256"]
                        or pilot.get("builds") != {"A": BASELINE, "B": args.candidate}):
                    raise ValueError("a clean same-fixture pilot receipt is required before a full plan")
            save(args.out, plan(args.seed, args.pilot, args.candidate))
        elif args.command == "input":
            save(args.out, runtime_input(read_json(args.plan), args.job, args.label))
        elif args.command == "collect":
            save(args.out, collect(read_json(args.plan), args.job, read_json(args.app_report), read_json(args.metadata)))
        else:
            save(args.out, compare(read_json(args.plan), [read_json(path) for path in args.receipts]))
    except (KeyError, OSError, TypeError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
