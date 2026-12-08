#!/usr/bin/env python3
"""Replay recorded PCM arrivals against ideal uninterrupted consumption.

Reads opt-in ``ggtts-piece`` JSON lines from an app log. The result assumes the
recorded arrivals are unaffected by the hypothetical playback schedule and
that every delivered frame is playable immediately. A missing suffix cannot
be detected: results describe only the observed prefix. This is not an
audible-gap measurement, an achievable controller, or a prediction under another policy.
"""
import argparse
from fractions import Fraction
import json
from pathlib import Path
import sys


def replay(lines):
    audio_us = Fraction(0)
    required_us = Fraction(0)
    last_us = -1
    limiting = None
    first_audio = None
    sample_rate = None
    count = 0
    for line in lines:
        _, marker, payload = line.partition("ggtts-piece ")
        if not marker:
            continue
        piece = json.loads(payload)
        index = count
        count += 1
        elapsed, frames, rate = piece["elapsed_us"], piece["frames"], piece["rate"]
        if (type(piece["index"]) is not int or piece["index"] != index
                or not all(type(v) is int for v in (elapsed, frames, rate))
                or elapsed < 0 or elapsed < last_us or frames < 0 or rate < 0):
            raise ValueError("records must be ordered PCM with valid timestamps and rates")
        last_us = elapsed
        if frames == 0:
            continue
        if rate == 0 or (sample_rate is not None and rate != sample_rate):
            raise ValueError("nonempty PCM must have one nonzero sample rate")
        sample_rate = rate
        if first_audio is None:
            first_audio = elapsed
        need = Fraction(elapsed) - audio_us
        if limiting is None or need > required_us:
            required_us = need
            limiting = index
        audio_us += Fraction(frames * 1_000_000, rate)
    if first_audio is None:
        raise ValueError("no nonempty PCM in observed prefix")
    return {
        "pieces": count,
        "audio_seconds": float(audio_us / 1_000_000),
        "first_piece_seconds": first_audio / 1_000_000,
        "ideal_continuous_start_seconds": float(max(required_us, 0) / 1_000_000),
        "limiting_piece": limiting,
        "interpretation": "observed prefix only; completion and audible playback are not established",
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    try:
        with args.log.open(encoding="utf-8", errors="replace") as stream:
            result = replay(stream)
    except (OSError, ValueError, KeyError, TypeError, json.JSONDecodeError) as exc:
        print(f"cannot replay trace: {exc}", file=sys.stderr)
        return 1
    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
