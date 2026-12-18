#!/usr/bin/env python3
"""Run the offline reader contracts and require every named case to finish."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

APP = Path(__file__).resolve().parents[1] / "apps/flutter"
CASES = {
    "licences": ["Reliability: Hong Kong Settings displays the offline MIT notice"],
    "folder": ["first use of a populated Android folder leases models offline"],
    "voice": ["Speak uses a prepared clone with the ready shared files"],
    "epub": [f"Reliability: {action} sends only the selected EPUB chapter"
             for action in ("Speak", "Render")],
}


def check(events):
    names, passed, messages = {}, set(), {}
    for event in events:
        if event["type"] == "testStart":
            case = event["test"]
            names[case["id"]] = case["name"]
        elif event["type"] == "testDone":
            if event["result"] == "success" and not event.get("skipped") and not event.get("hidden"):
                passed.add(names[event["testID"]])
        elif event["type"] == "print":
            messages.setdefault(event.get("testID"), []).append(event["message"])
        elif event["type"] == "error":
            print(*messages.get(event.get("testID"), []), sep="\n", file=sys.stderr)
            print(event["error"], file=sys.stderr)
    return {name: name in passed for cases in CASES.values() for name in cases}


def main():
    start = time.monotonic()
    files = [f"test/reliability_{suite}_test.dart" for suite in CASES]
    run = subprocess.run([shutil.which("flutter") or "flutter", "test", "--no-pub", "--machine", *files],
                         cwd=APP, stdout=subprocess.PIPE, encoding="utf-8", errors="replace", timeout=600)
    events = []
    for line in run.stdout.splitlines():
        if line.startswith("{"):
            events.append(json.loads(line))
        elif line.strip() and not line.startswith('['):
            print(line, file=sys.stderr)
    results = check(events)
    success = run.returncode == 0 and all(results.values()) and any(
        e["type"] == "done" and e.get("success") for e in events)
    lines = ["### Reader checks", ""]
    for name, ok in results.items():
        lines.append(f"- {'PASS' if ok else 'FAILED OR MISSING'} · {name}")
    lines.append(f"\nFlutter host run in {time.monotonic() - start:.1f}s. Android provider, audio and signing require separate evidence.")
    report = "\n".join(lines)
    print(report)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as out:
            print(report, file=out)
    return 0 if success else 1


if __name__ == "__main__":
    sys.exit(main())
