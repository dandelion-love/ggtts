#!/usr/bin/env python3
"""Verify an offline replay's generated artifact hashes and input bundle receipt."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", required=True, help="verified replay input bundle")
    parser.add_argument("--out", required=True, help="offline replay output directory")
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
    print(f"Verified {len(payloads)} replay outputs against the input bundle.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
