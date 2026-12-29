#!/usr/bin/env python3
"""Map a ggtts release tag to Flutter's Android build flags and check the signed APK."""
import argparse
from pathlib import Path
import re
import subprocess

PACKAGE = "dev.ggtts.ggtts_app"


def version(tag):
    # Three digits each for minor and patch. Slots 1..98 are RCs, 99 is
    # stable. v20.999.999 has code 2,099,999,999, below Android's limit.
    part = r"(0|[1-9][0-9]{0,2})"
    match = re.fullmatch(rf"v{part}\.{part}\.{part}(?:-rc\.([1-9][0-9]?))?", tag)
    if not match:
        raise ValueError(f"expected vX.Y.Z or vX.Y.Z-rc.N, got {tag!r}")
    major, minor, patch, rc = match.groups()
    if int(major) > 20 or rc == "99":
        raise ValueError(f"release tag out of range: {tag!r}")
    code = ((int(major) * 1000 + int(minor)) * 1000 + int(patch)) * 100 + int(rc or 99)
    return tag[1:], code


def check(tag, badging):
    name, code = version(tag)
    expected = (PACKAGE, name, str(code))
    rows = [line for line in badging.splitlines() if line.startswith("package: ")]
    if len(rows) != 1:
        raise ValueError("expected one APK package record")
    fields = dict(re.findall(r" (\w+)='([^']*)'", rows[0]))
    actual = tuple(fields.get(key) for key in ("name", "versionName", "versionCode"))
    if actual != expected:
        raise ValueError(f"reader APK reports {actual}, expected {expected}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("--apk", type=Path, help="verify a signed reader instead of printing build flags")
    parser.add_argument("--aapt", default="aapt")
    args = parser.parse_args()
    name, code = version(args.tag)
    if args.apk is None:
        print(f"--build-name={name} --build-number={code}")
        return
    output = subprocess.check_output([args.aapt, "dump", "badging", str(args.apk)], encoding="utf-8")
    check(args.tag, output)
    print(f"Verified {PACKAGE} versionName={name} versionCode={code}")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, subprocess.CalledProcessError) as exc:
        raise SystemExit(f"Android reader version check failed: {exc}") from exc
