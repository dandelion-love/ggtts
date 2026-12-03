#!/usr/bin/env python3
"""Fail closed if substring skip filters would omit unintended ignored tests."""
import sys

SPLIT = (
    "the_carried_stream_is_within_the_golden_tolerance",
    "the_stream_is_the_batch_decode_on_the_tiny_model",
    "speculative_codebooks_are_drawn_from_the_default_distribution_on_the_tiny_model",
)

def check(lines):
    names = [line[:-6] for line in lines if line.endswith(": test")]
    if not names or len(names) != len(set(names)):
        raise ValueError("empty or duplicate ignored-test inventory")
    omitted = {name for name in names if any(skip in name for skip in SPLIT)}
    if omitted != set(SPLIT):
        raise ValueError(f"tiny split inventory mismatch: {sorted(omitted)}")

if __name__ == "__main__":
    try:
        check(sys.stdin.read().splitlines())
    except ValueError as error:
        print(error, file=sys.stderr)
        sys.exit(1)
