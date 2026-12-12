#!/usr/bin/env python3
"""Verify an offline replay's generated artifact hashes and input bundle receipt."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", required=True, help="verified replay input bundle")
    parser.add_argument("--out", required=True, help="offline replay output directory")
    parser.add_argument("--dart", default="dart", help="Dart executable (default: dart on PATH)")
    args = parser.parse_args()
    bundle, out = Path(args.bundle).resolve(), Path(args.out).resolve()
    manifest_path = out / "replay-manifest.json"
    try:
        receipt = json.loads(manifest_path.read_text(encoding="utf-8"))
        input_manifest = (bundle / "manifest.json").read_bytes()
    except (OSError, ValueError) as exc:
        parser.error(f"cannot read replay receipt or input manifest: {exc}")
    if receipt.get("format") != "ggtts-read-timing-replay-output/1":
        parser.error("unsupported replay receipt format")
    digest = hashlib.sha256(input_manifest).hexdigest()
    if receipt.get("input_manifest_sha256") != digest:
        parser.error("input manifest digest does not match the replay receipt")
    payloads = receipt.get("payloads")
    if not isinstance(payloads, dict) or not payloads:
        parser.error("replay receipt has no output payload inventory")
    expected = set(payloads) | {"replay-manifest.json"}
    for relative, want in payloads.items():
        path = (out / relative).resolve()
        try:
            path.relative_to(out)
        except ValueError:
            parser.error(f"unsafe output path: {relative}")
        if Path(out / relative).is_symlink() or not path.is_file():
            parser.error(f"missing or linked output payload: {relative}")
        actual = hashlib.sha256(path.read_bytes()).hexdigest()
        if want != actual:
            parser.error(f"output payload digest mismatch: {relative}")
    actual_inventory = {
        path.relative_to(out).as_posix()
        for path in out.rglob("*")
        if path.is_file() or path.is_symlink()
    }
    if actual_inventory != expected:
        parser.error("replay output inventory differs from the verified receipt")
    selection = receipt.get("selection", {})
    if not isinstance(selection, dict) or set(selection) - {"device", "attempt", "fixture"}:
        parser.error("invalid replay selection in receipt")
    script = Path(__file__).with_name("replay_read_timing.dart").resolve()
    dart = shutil.which(args.dart) or args.dart
    dart_path = Path(dart)
    if os.name == "nt" and dart_path.suffix.lower() in {".bat", ".cmd"}:
        flutter_dart = dart_path.parent / "cache" / "dart-sdk" / "bin" / "dart.exe"
        if flutter_dart.is_file():
            dart = str(flutter_dart)
        else:
            parser.error("pass --dart with a Dart SDK executable, not a batch wrapper")
    command = [dart, str(script), "--bundle", str(bundle), "--out"]
    with tempfile.TemporaryDirectory(prefix="ggtts-replay-verify-") as temporary:
        replay_out = Path(temporary) / "replay"
        command.append(str(replay_out))
        for key, option in (("device", "--device"), ("attempt", "--attempt"), ("fixture", "--fixture")):
            value = selection.get(key)
            if value is not None:
                if not isinstance(value, str) or not value:
                    parser.error(f"invalid {key} selector in receipt")
                command.extend((option, value))
        env = os.environ.copy()
        env["PUB_CACHE"] = str(Path(temporary) / "empty-pub-cache")
        result = subprocess.run(command, capture_output=True, text=True, env=env)
        if result.returncode != 0:
            parser.error(f"could not regenerate offline replay: {result.stderr.strip()}")
        fresh_inventory = {
            path.relative_to(replay_out).as_posix()
            for path in replay_out.rglob("*")
            if path.is_file() or path.is_symlink()
        }
        if fresh_inventory != actual_inventory:
            parser.error("replay output inventory differs from regenerated output")
        compare_order = sorted(actual_inventory - {"replay-manifest.json"})
        if "replay-manifest.json" in actual_inventory:
            compare_order.append("replay-manifest.json")
        for relative in compare_order:
            if (out / relative).read_bytes() != (replay_out / relative).read_bytes():
                parser.error(f"replay output differs from regenerated output: {relative}")
    print(f"Verified {len(payloads)} replay outputs by regeneration against the input bundle.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
