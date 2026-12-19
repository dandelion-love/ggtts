#!/usr/bin/env python3
"""Compare a LiteRT flow head with the engine's, call by call, on a trace of a real render.

    voxcpm_flow_parity.py GRAPH.tflite TRACE.f32 [--rows 4] [--solve] [--steps 10] [--guidance 2]
                          [--threads 4] [--max-diff 1e-2] [--json OUT.json] [--plant]

GRAPH.tflite is from `voxcpm_flow_export.py`; TRACE.f32 is from the engine's `voxcpm_flow_trace` example, which
keeps every call a render makes of its flow head, and what it answered. Each call is run through the graph's `r1g`
signature (steered and unsteered) and its `r1` signature (steered alone), on the CPU. With --rows R, calls of one
time are also run R together through `r<R>g`, and each row is held to the engine's answer for that call alone
(`rows` in the table): rows must not see each other.

A distance is the largest difference of a velocity value, and the ratio of the engine's answer to the difference
in dB. The floor is the engine against itself: the steered velocity asked for in a pass of two sequences and again
on its own. Exit 1 when any call's steered or unsteered velocity is further than --max-diff from the engine's.

--solve also makes each patch with the graph: from the patch's first noisy value it takes every step of the solve
on the graph's own velocities (`patch` in the table), where the lines above ask the graph one question at a time
on the engine's values. The finished patch is held to the engine's. The solve is re-stated here from the engine's
`solver` (--steps and --guidance must be the trace's); the re-statement is first checked against the trace
itself, by taking the engine's velocities through it and landing on the engine's next value (`restated`).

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


def solve_steps(steps):
    """Each asking step's time and size, as the engine's `solver::steps`: the idle first steps are left out."""
    n = steps + 1
    step = np.float32(-1.0) / np.float32(n - 1)
    span = []
    for i in range(n):
        t = np.float32(1.0) + np.float32(i) * step if i < n // 2 else -np.float32(n - 1 - i) * step
        span.append(np.float32(t + (np.cos(np.float32(np.pi / 2) * t, dtype=np.float32) - np.float32(1.0) + t)))
    idle = max(int(n * 0.04), 1)
    out, t, dt = [], span[0], span[0] - span[1]
    for k in range(1, steps + 1):
        if k > idle:
            out.append((float(t), np.float32(dt)))
        t = t - dt
        if k < steps:
            dt = t - span[k + 1]
    return out


def guided(steered, unsteered, guidance):
    """The guided velocity, as the engine's `solver::guided`."""
    scale = np.float32(np.dot(steered, unsteered) / (np.dot(unsteered, unsteered) + np.float32(1e-8)))
    base = unsteered * scale
    return base + np.float32(guidance) * (steered - base)


def solved(trace, plan, guidance, velocities):
    """Each patch finished two ways: on the engine's traced velocities, and on `velocities(record, x)`.

    Gives rows of (the engine's patch, the other patch, how far the engine's velocities through this re-statement
    land from the engine's own next value).
    """
    out = []
    for at in range(0, len(trace) - len(plan) + 1, len(plan)):
        calls = trace[at:at + len(plan)]
        if any(abs(float(c["t"][0]) - t) > 1e-6 for c, (t, _) in zip(calls, plan)):
            raise SystemExit(f"call {at}: the trace's times are not a {len(plan)}-ask solve's; check --steps")
        x, restated = calls[0]["x"].copy(), 0.0
        for k, (call, (_, dt)) in enumerate(zip(calls, plan)):
            landed = call["x"] - dt * guided(call["steered"], call["unsteered"], guidance)
            if k + 1 < len(calls):
                restated = max(restated, float(np.abs(landed - calls[k + 1]["x"]).max()))
            steered, unsteered = velocities(call, x)
            x = x - dt * guided(steered, unsteered, guidance)
        out.append((landed, x, restated))
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("graph")
    parser.add_argument("trace")
    parser.add_argument("--rows", type=int, default=0, help="also check this many calls of one time in one pass")
    parser.add_argument("--solve", action="store_true", help="also make each patch on the graph's own velocities")
    parser.add_argument("--steps", type=int, default=10, help="the trace's solver steps, for --solve")
    parser.add_argument("--guidance", type=float, default=2.0, help="the trace's guidance, for --solve")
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
    if args.solve:
        def ask(call, x):
            x = x.reshape(shapes[0])
            if args.plant:
                x = x[:, ::-1].copy()
            got = pair(**dict(zip(names, (x, call["previous"].reshape(shapes[1]), call["steer"].reshape(shapes[2]),
                                          time_embedding(call["t"][0], hidden)[None]))))
            return tuple(got[k].ravel() for k in sorted(got))

        patches = solved(trace, solve_steps(args.steps), args.guidance, ask)
        far = [distance(got, want) for want, got, _ in patches]
        summary["patch"] = {"patches": len(patches), "worst_max": max(d for d, _ in far),
                            "worst_db": min(db for _, db in far), "median_db": float(np.median([db for _, db in far])),
                            "restated_max": max(r for _, _, r in patches),
                            "peak": max(float(np.abs(want).max()) for want, _, _ in patches)}
        p = summary["patch"]
        print(f"  patch ({p['patches']} patches, peak {p['peak']:.2f}): worst {p['worst_max']:.2e} "
              f"({p['worst_db']:.1f} dB, median {p['median_db']:.1f} dB); restated within {p['restated_max']:.1e}")
        if not args.plant and p["restated_max"] > 1e-4:
            print("  the re-stated solve does not land on the engine's values: the patch line means nothing")
            return 1
    if args.json:
        with open(args.json, "w", encoding="utf-8") as out:
            json.dump({"summary": summary, "rows": rows}, out, indent=1)
    if args.plant:
        return 0 if len(over) == len(rows) else 1
    return 1 if over else 0


if __name__ == "__main__":
    sys.exit(main())
