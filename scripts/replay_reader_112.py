#!/usr/bin/env python3
"""Replay current reader assertions on the original v1.0.12 sources, without editing them."""
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import zipfile

from reader_acceptance import APP, CASES

BASE = "6cc4560099b133bd043e63d311f21aca24276746"
# v1.0.12 has no discovery API. Reproduce its call between prefer(folder)
# and installForProfile: reload the saved inventory. The installer itself is real.
ADAPTER = """
Future<SharedModelInventory> recoverSharedModel({
  required SharedModelInventory inventory,
  required SharedModelInventoryStore store,
  required Uri tree,
  required PublishedModel model,
  required SharedInstallPlan plan,
  required bool fetchOptional,
  required bool Function() stopped,
}) => store.load();
"""
REASONS = {"licences": "Settings must expose Licences", "epub": "204026",
           "voice": "invalidated shared files", "folder": "Actual: <true>"}


def main():
    root = APP.parents[1]
    with tempfile.TemporaryDirectory() as work:
        archive = Path(work) / "app.zip"
        subprocess.run(["git", "archive", "--format=zip", "-o", archive, BASE, "apps/flutter"],
                       cwd=root, check=True)
        with zipfile.ZipFile(archive) as data:
            data.extractall(work)
        app = Path(work) / "apps/flutter"
        files = [Path(f"test/reliability_{k}_test.dart") for k in CASES]
        for path in files:
            shutil.copyfile(APP / path, app / path)
        with (app / "test/reliability_folder_test.dart").open("a", encoding="utf-8") as out:
            out.write(ADAPTER)
        flutter = shutil.which("flutter") or "flutter"
        subprocess.run([flutter, "pub", "get", "--offline"], check=True, cwd=app)
        subprocess.run([flutter, "gen-l10n"], check=True, cwd=app)
        run = subprocess.run([flutter, "test", "--no-pub", "--machine", *files], cwd=app,
                             stdout=subprocess.PIPE, encoding="utf-8", timeout=600)
        names, failures, messages = {}, {}, {}
        for line in run.stdout.splitlines():
            if not line.startswith("{"):
                continue
            event = json.loads(line)
            if event["type"] == "testStart":
                names[event["test"]["id"]] = event["test"]["name"]
            if event["type"] == "print" and "testID" in event:
                messages.setdefault(event["testID"], []).append(event["message"])
            if event["type"] == "error":
                failures[names[event["testID"]]] = "\n".join(messages.get(event["testID"], []) + [event["error"]])
        expected = {name: REASONS[k] for k, cases in CASES.items() for name in cases}
        if run.returncode != 1 or failures.keys() != expected.keys():
            raise SystemExit(f"Unexpected baseline result: {failures}")
        for name, reason in expected.items():
            if reason not in failures[name]:
                raise SystemExit(f"Unexpected failure: {failures[name]}")
            print("REPRODUCED", name, "-", reason)


if __name__ == "__main__":
    main()
