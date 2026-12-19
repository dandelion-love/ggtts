#!/usr/bin/env python3
"""Check the signing prerequisite for a reader upgrade using SDK apksigner."""
import argparse
import hashlib
from pathlib import Path
import re
import subprocess


def signer(tool, apk, digest):
    with apk.open("rb") as f:
        h = hashlib.sha256()
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    if h.hexdigest() != digest.lower():
        raise SystemExit(f"Invalid fixture digest for {apk.name}")
    result = subprocess.run([tool, "verify", "--print-certs", str(apk)],
                            check=True, capture_output=True, text=True)
    values = re.findall(r"^Signer #\d+ certificate SHA-256 digest: ([a-f0-9]{64})$",
                        result.stdout, re.MULTILINE)
    if len(values) != 1:
        raise SystemExit("Expected exactly one verified signer")
    return values[0]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous", type=Path)
    parser.add_argument("previous_sha256")
    parser.add_argument("candidate", type=Path)
    parser.add_argument("candidate_sha256")
    parser.add_argument("--apksigner", default="apksigner")
    args = parser.parse_args()
    old = signer(args.apksigner, args.previous, args.previous_sha256)
    new = signer(args.apksigner, args.candidate, args.candidate_sha256)
    if old != new:
        raise SystemExit(f"Incompatible reader signers: {old} -> {new}")
    pin = Path(__file__).with_name("android_signing.sh").read_text(encoding="utf-8")
    if f"expected={new}" not in pin.splitlines():
        raise SystemExit("Matching signers are not the pinned release key")
    print(f"Both readers have the pinned release signer {new}")


if __name__ == "__main__":
    main()
