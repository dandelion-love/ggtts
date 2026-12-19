#!/usr/bin/env python3
"""Compare a LiteRT flow head with the engine's, call by call, on a trace of a real render.

    voxcpm_flow_parity.py GRAPH.tflite TRACE.f32 [--rows 4] [--threads 4] [--max-diff 1e-2] [--json OUT.json]
                          [--plant]

GRAPH.tflite is from `voxcpm_flow_export.py`; TRACE.f32 is from the engine's `voxcpm_flow_trace` example, which
keeps every call a render makes of its flow head, and what it answered. Each call is run through the graph's `r1g`
signature (steered and unsteered) and its `r1` signature (steered alone), on the CPU. With --rows R, calls of one
time are also run R together through `r<R>g`, and each row is held to the engine's answer for that call alone
(`rows` in the table): rows must not see each other.

A distance is the largest difference of a velocity value, and the ratio of the engine's answer to the difference
in dB. The floor is the engine against itself: the steered velocity asked for in a pass of two sequences and again
on its own. Exit 1 when any call's steered or unsteered velocity is further than --max-diff from the engine's.

--plant proves the check can fail: the graph is given the noisy patch with its frames in reverse order, and every
call must then be refused.
"""
import argparse
import json
import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from voxcpm_flow_export import read_trace, time_embedding  # noqa: E402


def distance(got, want):
    diff = float(np.abs(got - want).max())
    noise = float(np.square(got - want).sum())
    db = float("inf") if noise == 0 else 10 * np.log10(float(np.square(want).sum()) / noise)
    return diff, db


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("graph")
    parser.add_argument("trace")
    parser.add_argument("--rows", type=int, default=0, help="also check this many calls of one time in one pass")
    parser.add_argument("--threads", type=int, default=4)
    parser.add_argument("--max-diff", type=float, default=1e-2)
    parser.add_argument("--json")
    parser.add_argument("--plant", action="store_true", help="reverse the noisy patch's frames; every call must fail")
    args = parser.parse_args()
    from ai_edge_litert.interpreter import Interpreter

    interpreter = Interpreter(model_path=args.graph, num_threads=args.threads)
    pair, single = interpreter.get_signature_runner("r1g"), interpreter.get_signature_runner("r1")
    names = sorted(pair.get_input_details())
    shapes = [tuple(pair.get_input_details()[n]["shape"]) for n in names]
    hidden = shapes[3][-1]
    rows = []
    trace = read_trace(args.trace)
    together = {}
    if args.rows:
        batch = interpreter.get_signature_runner(f"r{args.rows}g")
        by_time = {}
        for index, record in enumerate(trace):
            by_time.setdefault(float(record["t"][0]), []).append(index)
        for t, calls in by_time.items():
            for at in range(0, len(calls) - args.rows + 1, args.rows):
                group = [trace[i] for i in calls[at:at + args.rows]]
                x = np.stack([r["x"].reshape(shapes[0][1:]) for r in group])
                if args.plant:
                    x = x[:, ::-1].copy()
                feed = dict(zip(names, (x, np.stack([r["previous"].reshape(shapes[1][1:]) for r in group]),
                                        np.stack([r["steer"].reshape(shapes[2][1:]) for r in group]),
                                        time_embedding(t, hidden)[None])))
                got = batch(**feed)
                steered, unsteered = (got[k] for k in sorted(got))
                for row, i in enumerate(calls[at:at + args.rows]):
                    a = distance(steered[row].ravel(), trace[i]["steered"])
                    b = distance(unsteered[row].ravel(), trace[i]["unsteered"])
                    together[i] = (max(a[0], b[0]), min(a[1], b[1]))
    for index, record in enumerate(trace):
        x = record["x"].reshape(shapes[0])
        if args.plant:
            x = x[:, ::-1].copy()
        values = (x, record["previous"].reshape(shapes[1]), record["steer"].reshape(shapes[2]),
                  time_embedding(record["t"][0], hidden)[None])
        feed = dict(zip(names, values))
        both = pair(**feed)
        steered, unsteered = (both[k].ravel() for k in sorted(both))
        alone = next(iter(single(**feed).values())).ravel()
        row = {"call": index, "t": float(record["t"][0])}
        for name, got, want in (("steered", steered, record["steered"]), ("unsteered", unsteered, record["unsteered"]),
                                ("alone", alone, record["alone"]), ("floor", record["alone"], record["steered"])):
            row[name + "_max"], row[name + "_db"] = distance(got, want)
        if index in together:
            row["rows_max"], row["rows_db"] = together[index]
        row["peak"] = float(np.abs(record["steered"]).max())
        rows.append(row)
    over = [r["call"] for r in rows
            if max(r["steered_max"], r["unsteered_max"], r.get("rows_max", 0.0)) > args.max_diff]
    summary = {"graph": os.path.basename(args.graph), "calls": len(rows), "max_diff_allowed": args.max_diff,
               "planted": args.plant, "over": len(over), "peak": max(r["peak"] for r in rows)}
    shown = ["steered", "unsteered", "alone", "floor"] + (["rows"] if together else [])
    for name in shown:
        have = [r for r in rows if name + "_max" in r]
        summary[name] = {"calls": len(have), "worst_max": max(r[name + "_max"] for r in have),
                         "worst_db": min(r[name + "_db"] for r in have),
                         "median_db": float(np.median([r[name + "_db"] for r in have]))}
    print(f"{len(rows)} calls, engine peak {summary['peak']:.2f}; {len(over)} over {args.max_diff:g}")
    for name in shown:
        s = summary[name]
        print(f"  {name} ({s['calls']} calls): worst {s['worst_max']:.2e} ({s['worst_db']:.1f} dB, median {s['median_db']:.1f} dB)")
    if args.json:
        with open(args.json, "w", encoding="utf-8") as out:
            json.dump({"summary": summary, "rows": rows}, out, indent=1)
    if args.plant:
        return 0 if len(over) == len(rows) else 1
    return 1 if over else 0


if __name__ == "__main__":
    sys.exit(main())
