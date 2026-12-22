#!/usr/bin/env python3
"""Refit the batched cost terms of the live planner's cost model to measured live reads (#1022).

Reads `crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes-fold5-live.json` (piece arrivals of the 24 size-fixture texts
on a Galaxy Z Fold5) and fits `pass_step_s`, `row_step_s` and `kv_step_s` of `ggtts_core::planning::StreamRate` to the
arrivals, by least squares on the log of predicted over measured arrival. The arrival model is a port of
`planning::arrivals`; `crates/ggtts-core/tests/cost_model_fit.rs` checks the shipped constants against the same
fixture.

It prints the error of the shipped (and the earlier) constants, then a three-fold check: each third of the texts
(the `-a`, `-b` and `-c` texts) is held out in turn, the terms are fitted on the other two thirds, and the error on
the held-out third is reported. Standard library only.

    python3 scripts/fit_stream_rate.py
"""

import json
import math
import pathlib
import statistics

ROOT = pathlib.Path(__file__).resolve().parent.parent
FIXTURE = ROOT / "crates/ggtts-qwen3-tts/fixtures/sizes/hk-sizes-fold5-live.json"

# The terms the fit does not touch, as `BATCH_STREAM_RATE` ships them.
EDGE_FRAMES, FRAMES_PER_CHAR, CHUNK_S, SOLO_STEP_S = 16.0, 3.5, 0.0, 0.085
SHIPPED = dict(pass_step_s=0.102, row_step_s=0.006, kv_step_s=0.00048)
EARLIER = dict(pass_step_s=0.090, row_step_s=0.012, kv_step_s=0.0)
ROWS = 4
SHIPPED_SPREAD = 0.2  # `planning::DRAW_SPREAD`
MARKS = set("，。！？、；：,.!?;:")


def spoken(text):
    """`planning::spoken_chars` for this fixture: neither whitespace nor a clause mark."""
    return sum(1 for c in text if not c.isspace() and c not in MARKS)


def arrivals(chars, rate, alone=0):
    """`planning::arrivals`: when each chunk reaches the output, its first `alone` drawn alone, the rest in passes."""
    n = len(chars)
    frames = [EDGE_FRAMES + FRAMES_PER_CHAR * c for c in chars]
    kv = rate["kv_step_s"]

    def steps(count, step, made):
        return count * (step + kv * (made + count / 2))

    done, t = [0.0] * n, 0.0
    for i in range(min(alone, n)):
        t += CHUNK_S + frames[i] * SOLO_STEP_S  # no context term: it was fitted on the padded graph only
        done[i] = t
    nxt, live = min(alone, n), []
    while True:
        while len(live) < ROWS and nxt < n:
            live.append([nxt, frames[nxt], 0.0])
            t += CHUNK_S
            nxt += 1
        if not live:
            break
        graph = 1 if n - alone <= 1 else ROWS
        step = SOLO_STEP_S if graph <= 1 else rate["pass_step_s"] + rate["row_step_s"] * min(len(live), graph)
        least = min(row[1] for row in live)
        made = sum(row[2] for row in live) / len(live)
        t += steps(least, step, made) if graph > 1 else least * step
        for row in live:
            row[1] -= least
            row[2] += least
        for row in [r for r in live if r[1] <= 1e-9]:
            done[row[0]] = t
        live = [r for r in live if r[1] > 1e-9]
    ready, last = [], 0.0
    for d in done:
        last = max(last, d)
        ready.append(last)
    return ready


def residuals(rate, reads):
    out = []
    for r in reads:
        pred = arrivals(r["spoken"], rate, r["alone"])
        out += [math.log(p / m) for p, m in zip(pred, r["arrivals_s"])]
    return out


def report(rate, reads):
    errs = [math.exp(e) - 1 for e in residuals(rate, reads)]
    absolute = sorted(abs(e) for e in errs)
    p90 = absolute[min(len(absolute) - 1, int(0.9 * len(absolute)))]
    late = sum(e < -0.10 for e in errs) / len(errs)
    return (
        f"{len(errs)} arrivals: mean {100 * statistics.mean(errs):+.1f}%, median |error| "
        f"{100 * statistics.median(absolute):.1f}%, 90th percentile {100 * p90:.1f}%, "
        f"more than 10% later than predicted {100 * late:.0f}%"
    )


def fit(reads, start=SHIPPED, keys=("pass_step_s", "row_step_s", "kv_step_s")):
    """Nelder-Mead on the sum of squared log residuals, in log space so every term stays positive."""

    def cost(x):
        rate = dict(start, **{k: math.exp(v) for k, v in zip(keys, x)})
        return sum(e * e for e in residuals(rate, reads))

    x0 = [math.log(start[k]) for k in keys]
    simplex = [x0] + [[v + (0.3 if i == j else 0.0) for j, v in enumerate(x0)] for i in range(len(x0))]
    scores = [cost(x) for x in simplex]
    for _ in range(400):
        order = sorted(range(len(simplex)), key=scores.__getitem__)
        simplex, scores = [simplex[i] for i in order], [scores[i] for i in order]
        centre = [sum(v[j] for v in simplex[:-1]) / (len(simplex) - 1) for j in range(len(x0))]
        worst = simplex[-1]
        reflect = [c + (c - w) for c, w in zip(centre, worst)]
        fr = cost(reflect)
        if fr < scores[0]:
            expand = [c + 2 * (c - w) for c, w in zip(centre, worst)]
            fe = cost(expand)
            simplex[-1], scores[-1] = (expand, fe) if fe < fr else (reflect, fr)
        elif fr < scores[-2]:
            simplex[-1], scores[-1] = reflect, fr
        else:
            contract = [c + 0.5 * (w - c) for c, w in zip(centre, worst)]
            fc = cost(contract)
            if fc < scores[-1]:
                simplex[-1], scores[-1] = contract, fc
            else:
                best = simplex[0]
                simplex = [best] + [[b + 0.5 * (v - b) for b, v in zip(best, s)] for s in simplex[1:]]
                scores = [scores[0]] + [cost(s) for s in simplex[1:]]
        if max(scores) - min(scores) < 1e-10:
            break
    best = simplex[min(range(len(simplex)), key=scores.__getitem__)]
    return dict(start, **{k: math.exp(v) for k, v in zip(keys, best)})


def spreads(chars, rate, alone=0):
    """Each piece's own generation time, as `planning::draw_spread_s` scales it (0 for the first)."""
    n = len(chars)
    batched = ROWS > 1 and n - alone > 1
    out = []
    for i, c in enumerate(chars):
        f = EDGE_FRAMES + FRAMES_PER_CHAR * c
        if i == 0:
            out.append(0.0)
        elif i < alone or not batched:
            out.append(f * SOLO_STEP_S)
        else:
            step = rate["pass_step_s"] + rate["row_step_s"] * ROWS
            out.append(f * (step + rate["kv_step_s"] * f / 2))
    return out


def covered(rate, reads, spread):
    """Share of later pieces that arrived no later than the live loop expects them once the first has arrived.

    As `LiveHolds::on_piece` predicts at the first piece: the later predictions rescaled by the first piece's
    measured over predicted arrival (clamped to 0.5 to 4), plus `spread` of each piece's own generation time, in order.
    """
    within = total = 0
    for r in reads:
        pred = arrivals(r["spoken"], rate, r["alone"])
        own = spreads(r["spoken"], rate, r["alone"])
        m0 = r["arrivals_s"][0]
        factor = min(max(m0 / pred[0], 0.5), 4.0)
        last = m0
        for j in range(1, len(pred)):
            last = max(last, m0 + (pred[j] - pred[0]) * factor + spread * own[j])
            within += r["arrivals_s"][j] <= last + 1e-9
            total += 1
    return within / total


GRID = [round(0.05 * k, 2) for k in range(13)]
TARGET = 0.85


def choose(rate, reads):
    """The least spread on the grid whose coverage of `reads` reaches TARGET (the largest if none does)."""
    for s in GRID:
        if covered(rate, reads, s) >= TARGET:
            return s
    return GRID[-1]


def terms(rate):
    return (
        f"pass {1000 * rate['pass_step_s']:.1f} ms + {1000 * rate['row_step_s']:.1f} ms a live row "
        f"+ {1000 * rate['kv_step_s']:.2f} ms a frame of context"
    )


def text_folds(rows, key="id"):
    """Keep all observations of a size-fixture text together, across engines and runs."""
    for letter in "abc":
        train = [r for r in rows if not r[key].endswith("-" + letter)]
        held = [r for r in rows if r[key].endswith("-" + letter)]
        if train and held:
            yield letter, train, held


def main():
    fixture = json.loads(FIXTURE.read_text(encoding="utf-8"))
    reads = fixture["reads"]
    for r in reads:
        r["spoken"] = [spoken(c) for c in r["chunks"]]
    print(f"{len(reads)} reads of {len({r['id'] for r in reads})} texts")
    print(f"earlier constants ({terms(EARLIER)}): {report(EARLIER, reads)}")
    print(f"shipped constants ({terms(SHIPPED)}): {report(SHIPPED, reads)}")
    for letter, train, held in text_folds(reads):
        rate = fit(train)
        print(f"held out the -{letter} texts: fitted {terms(rate)}")
        print(f"  earlier on the held-out texts: {report(EARLIER, held)}")
        print(f"  fitted  on the held-out texts: {report(rate, held)}")
    rate = fit(reads)
    print(f"all texts: fitted {terms(rate)}: {report(rate, reads)}")
    for run in sorted({r["run"] for r in reads}):
        train = [r for r in reads if r["run"] != run]
        held = [r for r in reads if r["run"] == run]
        fitted = fit(train)
        print(f"held out the {run} run: fitted {terms(fitted)}")
        print(f"  fitted on the held-out run: {report(fitted, held)}")

    print(f"\ndraw spread: the least on the grid covering {TARGET:.0%} of later pieces on the training reads,")
    print("as the live loop predicts them after the first piece (rescaled by its arrival)")
    print(f"  in-sample, shipped constants: " + ", ".join(f"{s}: {covered(SHIPPED, reads, s):.0%}" for s in GRID))
    folds = [(f"-{x} texts", lambda r, x=x: r["id"].endswith("-" + x)) for x in "abc"]
    folds += [(f"{run} run", lambda r, run=run: r["run"] == run) for run in sorted({r["run"] for r in reads})]
    for name, out in folds:
        train = [r for r in reads if not out(r)]
        held = [r for r in reads if out(r)]
        fitted = fit(train)
        s = choose(fitted, train)
        print(
            f"  held out the {name}: chosen {s:.2f} (training {covered(fitted, train, s):.0%}), held out "
            f"{covered(fitted, held, s):.0%}; at the shipped {SHIPPED_SPREAD}: held out "
            f"{covered(fitted, held, SHIPPED_SPREAD):.0%}"
        )


if __name__ == "__main__":
    main()
