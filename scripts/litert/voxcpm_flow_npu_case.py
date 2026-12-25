#!/usr/bin/env python3
"""Prepare and verify trace cases for the Android LiteRT VoxCPM2 flow-head bench."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import struct


RECORD = struct.Struct("<3329f")
OUTPUT = struct.Struct("<256f")


def f32(value):
    return struct.unpack("<f", struct.pack("<f", value))[0]


def time_embedding(t):
    rate = f32(-math.log(10000.0) / 511)
    angles = [f32(f32(1000.0 * t) * f32(math.exp(f32(i * rate)))) for i in range(512)]
    return struct.pack("<1024f", *(math.sin(x) for x in angles), *(math.cos(x) for x in angles))


def load_trace(path):
    data = path.read_bytes()
    if not data or len(data) % RECORD.size:
        raise ValueError("expected whole native VoxCPM2 trace records")
    return list(RECORD.iter_unpack(data)), hashlib.sha256(data).hexdigest()


def write_case(directory, record, plant):
    directory.mkdir(parents=True, exist_ok=False)
    x = record[:256]
    if plant:
        x = tuple(value for start in (192, 128, 64, 0) for value in x[start:start + 64])
        if x == record[:256]:
            raise ValueError("frame-reversal plant is a no-op")
    fields = (OUTPUT.pack(*x), OUTPUT.pack(*record[256:512]),
              struct.pack("<2048f", *record[512:2560]), time_embedding(record[2560]))
    for i, data in enumerate(fields):
        (directory / f"r1g-i{i}.bin").write_bytes(data)


def compare(data, expected, max_abs, max_relative_l2):
    actual = OUTPUT.unpack(data)
    if not all(math.isfinite(v) for v in (*actual, *expected)):
        raise ValueError("non-finite flow velocity")
    delta = [a - b for a, b in zip(actual, expected)]
    error = max(map(abs, delta))
    relative = math.hypot(*delta) / max(math.hypot(*expected), 1e-8)
    return {"max_abs": error, "relative_l2": relative,
            "pass": error <= max_abs and relative <= max_relative_l2}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("prepare", "verify"))
    parser.add_argument("trace", type=Path)
    parser.add_argument("case", type=Path)
    parser.add_argument("--call", type=int, required=True)
    parser.add_argument("--tag", required=False)
    parser.add_argument("--plant", action="store_true")
    parser.add_argument("--max-abs", type=float, default=0.01)
    parser.add_argument("--max-relative-l2", type=float, default=0.01)
    args = parser.parse_args()
    try:
        records, digest = load_trace(args.trace)
        if not 0 <= args.call < len(records):
            raise ValueError(f"call must be in 0..{len(records) - 1}")
        record = records[args.call]
        if not all(map(math.isfinite, record)):
            raise ValueError("non-finite native trace")
        if args.action == "prepare":
            write_case(args.case, record, args.plant)
            return 0
        if not args.tag or Path(args.tag).name != args.tag:
            raise ValueError("verify requires a filename component as --tag")
        if not all(v > 0 and math.isfinite(v) for v in (args.max_abs, args.max_relative_l2)):
            raise ValueError("thresholds must be positive and finite")
        metrics = {}
        for i, name in enumerate(("steered", "unsteered")):
            offset = 2561 + 256 * i
            output = args.case / f"{args.tag}-r1g-o{i}.f32"
            metrics[name] = compare(output.read_bytes(), record[offset:offset + 256],
                                    args.max_abs, args.max_relative_l2)
        passed = [result["pass"] for result in metrics.values()]
        accepted = not any(passed) if args.plant else all(passed)
        print(json.dumps({"trace_sha256": digest, "call": args.call, "tag": args.tag,
                          "plant": args.plant, "accepted": accepted, "velocities": metrics}, allow_nan=False))
        return 0 if accepted else 1
    except (ValueError, OSError, struct.error) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    raise SystemExit(main())
