#!/usr/bin/env python3
"""Compare two variant sets: render the same texts and seeds under two option documents, alternating the arms over
repeated runs, report every component's time as distributions, and check the pair against its identity class.

The two documents (ggtts-options-1, sections load and render only) must differ only in variant options: the options
whose schema property carries x-ggtts-identity (today render.scheduler). Any other difference (engine, backend,
device, thread count, models, texts, seeds, sampler settings) and any variant value the schema does not list is
refused before anything is rendered.

The identity class of a pair is the weakest class either arm's values claim (exact, then distribution, then
unmeasured); the same set twice is exact. Each class has its own check:

  exact         every timing run's codes file and FLAC are byte-equal between the arms, pair by pair.
  distribution  --seeds seeds (default 20, at least 20), each rendered once per arm. Frames per character are
                compared with a two-sided Mann-Whitney U test, and the stop-or-cap rate (draws that hit the frame
                cap) with a two-sided Fisher exact test. Either p below --alpha (default 0.01) rejects "same
                distribution".
  unmeasured    the signal-to-noise ratio of arm B's PCM against arm A's, at the document's seed, in dB; at least
                --snr-db (default 30) passes the numeric check, and the result is always flagged for a listening
                check.

Times: one report per run (ggtts-timing/2, or /1 read without components), every sample kept per component, with
the paired difference B minus A and a two-sided sign test. A component reads as changed when the sign test's p is
below 0.05 and the median paired difference is at least --min-effect (default 0.1) of arm A's median. A value a
report left out is null, never 0. Memory is null: no report carries a per-component peak yet (#601).

Writes only under a fresh --work directory outside the checkout; the summary is work/summary.json
(format ggtts-ab/1).
"""
import argparse
from array import array
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import logging_overhead_probe as probe  # noqa: E402

FORMAT = "ggtts-ab/1"
SCHEMA = probe.ROOT / "schemas" / "ggtts-options-1.schema.json"
CLASSES = ("exact", "distribution", "unmeasured")
SECTIONS = ("load", "render")
# Set by this command for every run, so an arm may not set them.
OWNED = {"render.measure_timings"}
MIN_SEEDS = 20
SIGN_ALPHA = 0.05
DEFAULT_SEED = 20260905
# Test controls only: an environment variable a `plant` build reads, set on one arm (`--control-env`).
CONTROL_PREFIX = "GGTTS_PLANT_"
# What each run's timing report is read for, by a dotted path into the report.
METRICS = ("render_ms", "load_ms", "stages.generate_ns", "stages.decode_ns", "stages.judge_ns") + tuple(
    "components." + c for c in probe.COMPONENTS)


class Refused(Exception):
    """A pair this command will not render, before anything is drawn: `key` is the option it is about."""

    def __init__(self, key, message):
        super().__init__(key + ": " + message)
        self.key = key


def schema_properties(path=SCHEMA):
    """Every load and render option, by its dotted key, with its schema property."""
    schema = json.loads(Path(path).read_text(encoding="utf8"))
    return {s + "." + k: p for s in SECTIONS for k, p in schema["properties"][s]["properties"].items()}


def variant_classes(props):
    """The variant options and the class each published value claims: {key: {value: class}}."""
    return {k: dict(p["x-ggtts-identity"]) for k, p in props.items() if "x-ggtts-identity" in p}


def read_document(text, props):
    """An option document's load and render keys, flattened to {"section.key": value}; refuses anything else."""
    try:
        doc = json.loads(text)
    except ValueError as error:
        raise Refused("$", "not JSON: " + str(error)) from error
    if not isinstance(doc, dict):
        raise Refused("$", "an option document is a JSON object")
    if doc.get("version", 1) != 1:
        raise Refused("version", "only ggtts-options-1 documents are read")
    flat = {}
    for section, body in doc.items():
        if section == "version":
            continue
        if section not in SECTIONS:
            raise Refused(section, "an arm takes load and render only; this command sets observe and output")
        if not isinstance(body, dict):
            raise Refused(section, "a section is a JSON object")
        for key, value in body.items():
            full = section + "." + key
            if full not in props:
                raise Refused(full, "not an option")
            if full in OWNED or not props[full].get("x-ggtts-flags"):
                raise Refused(full, "this command sets it, or no ggtts-render flag spells it")
            flat[full] = value
    if ("render.text" in flat) == ("render.story" in flat):
        raise Refused("render.text", "an arm renders exactly one of render.text and render.story")
    return flat


def pair(a, b, props, planted=None):
    """The fixed options both arms share, each arm's variant values, and the pair's identity class.

    Refuses an arm naming a variant value its option does not publish (or `planted` declares), and a pair whose arms
    differ in anything but variant options, naming every key that differs."""
    variants = variant_classes(props)
    for key, classes in (planted or {}).items():
        variants.setdefault(key, {}).update(classes)
    chosen = []
    for arm in (a, b):
        values = {}
        for key, classes in variants.items():
            value = arm.get(key, props[key].get("default"))
            if value not in classes:
                raise Refused(key, f"unknown variant {value!r}; this build's values are {sorted(classes)}")
            values[key] = value
        chosen.append(values)
    fixed = [{k: v for k, v in arm.items() if k not in variants} for arm in (a, b)]
    differ = sorted(k for k in set(fixed[0]) | set(fixed[1]) if fixed[0].get(k) != fixed[1].get(k))
    if differ:
        raise Refused(differ[0], "the arms differ outside the variant options in " + ", ".join(differ)
                      + "; only " + ", ".join(sorted(variants)) + " may differ")
    rank = max((CLASSES.index(variants[k][v]) for values in chosen for k, v in values.items()
                if values[k] != chosen[0][k] or values[k] != chosen[1][k]), default=0)
    return fixed[0], chosen[0], chosen[1], CLASSES[rank]


def flags(options, props):
    """`ggtts-render` arguments spelling `options` ({"section.key": value}), by each option's first flag."""
    out = []
    for key in sorted(options):
        flag, value = props[key]["x-ggtts-flags"][0], options[key]
        if value is True:
            out.append(flag)
        elif value is False or value is None:
            continue
        elif isinstance(value, list):
            out += [flag, ",".join(str(v) for v in value)]
        else:
            out += [flag, str(value)]
    return out


# ── statistics, standard library only ──────────────────────────────────────────────────────────────────────────────

def mann_whitney(x, y):
    """Two-sided Mann-Whitney U test with the normal approximation, tie-corrected and continuity-corrected: (U, p)."""
    n1, n2 = len(x), len(y)
    pooled = sorted([(v, 0) for v in x] + [(v, 1) for v in y])
    ranks, ties, i = [0.0] * len(pooled), 0, 0
    while i < len(pooled):
        j = i
        while j + 1 < len(pooled) and pooled[j + 1][0] == pooled[i][0]:
            j += 1
        for k in range(i, j + 1):
            ranks[k] = (i + j) / 2 + 1
        ties += (j - i + 1) ** 3 - (j - i + 1)
        i = j + 1
    u = sum(r for r, (_, g) in zip(ranks, pooled) if g == 0) - n1 * (n1 + 1) / 2
    n = n1 + n2
    var = n1 * n2 / 12 * ((n + 1) - ties / (n * (n - 1)))
    if var <= 0:
        return u, 1.0
    z = max(abs(u - n1 * n2 / 2) - 0.5, 0) / math.sqrt(var)
    return u, min(1.0, math.erfc(z / math.sqrt(2)))


def fisher_exact(a, b, c, d):
    """Two-sided Fisher exact test on [[a, b], [c, d]]: the probability of a table at most as likely as this one."""
    r1, r2, c1 = a + b, c + d, a + c

    def p(k):
        return math.comb(r1, k) * math.comb(r2, c1 - k) / math.comb(r1 + r2, c1)

    p0 = p(a)
    return min(1.0, sum(p(k) for k in range(max(0, c1 - r2), min(r1, c1) + 1) if p(k) <= p0 * (1 + 1e-9)))


def sign_test(diffs):
    """Two-sided exact sign test of paired differences, zeros dropped: the p of a split at least this lopsided."""
    nonzero = [d for d in diffs if d != 0]
    n = len(nonzero)
    if n == 0:
        return 1.0
    k = min(sum(d > 0 for d in nonzero), n - sum(d > 0 for d in nonzero))
    return min(1.0, 2 * sum(math.comb(n, i) for i in range(k + 1)) / 2 ** n)


def snr_db(reference, other):
    """The signal-to-noise ratio of `other` against `reference`, in dB; None when the lengths differ, inf when equal."""
    if len(reference) != len(other):
        return None
    noise = sum((x - y) ** 2 for x, y in zip(reference, other))
    signal = sum(x * x for x in reference)
    if noise == 0:
        return math.inf
    return 10 * math.log10(signal / noise) if signal else -math.inf


def read_s16le(path):
    samples = array("h")
    samples.frombytes(Path(path).read_bytes())
    if sys.byteorder != "little":
        samples.byteswap()
    return samples


# ── reading the runs ───────────────────────────────────────────────────────────────────────────────────────────────

def metric(timing, path):
    """A dotted value of a timing report, or None where the report has none; never 0 for an absent value."""
    value = timing
    for part in path.split("."):
        if not isinstance(value, dict):
            return None
        value = value.get(part)
    return value if isinstance(value, (int, float)) and not isinstance(value, bool) else None


def compare_times(a_runs, b_runs, min_effect):
    """Every metric's samples per arm, the paired differences, and whether it changed."""
    out = {}
    for name in METRICS:
        a = [metric(t, name) for t in a_runs]
        b = [metric(t, name) for t in b_runs]
        diffs = [y - x for x, y in zip(a, b) if x is not None and y is not None]
        a_present, b_present = [v for v in a if v is not None], [v for v in b if v is not None]
        entry = {
            "a": dict(probe.spread(a_present), missing=len(a) - len(a_present)) if a_present else None,
            "b": dict(probe.spread(b_present), missing=len(b) - len(b_present)) if b_present else None,
            "paired_b_minus_a": probe.spread(diffs) if diffs else None,
        }
        if diffs:
            p = sign_test(diffs)
            floor = min_effect * abs(statistics.median(a_present))
            entry["sign_test_p"] = p
            entry["changed"] = p < SIGN_ALPHA and abs(statistics.median(diffs)) >= floor and floor > 0
        else:
            entry["sign_test_p"], entry["changed"] = None, None
        out[name] = entry
    return out


def characters(fixed):
    """The characters an arm reads, whitespace left out: the denominator of frames per character."""
    text = fixed.get("render.text")
    if text is None:
        text = Path(fixed["render.story"]).read_text(encoding="utf8")
    return sum(not c.isspace() for c in text)


def check_exact(a_runs, b_runs):
    """Byte equality of tokens (the codes file) and PCM (the FLAC) between the arms, pair by pair."""
    pairs = [{"codes_equal": a["codes_sha256"] == b["codes_sha256"], "audio_equal": a["audio_sha256"] == b["audio_sha256"]}
             for a, b in zip(a_runs, b_runs)]
    return {"test": "byte equality of the codes file (tokens) and the FLAC (PCM) per pair",
            "pairs": pairs, "pass": all(p["codes_equal"] and p["audio_equal"] for p in pairs)}


def check_distribution(a_runs, b_runs, n_chars, alpha):
    """Frames per character (Mann-Whitney U) and the stop-or-cap rate (Fisher exact), arm against arm."""
    fpc = [[r["frames"] / n_chars for r in runs] for runs in (a_runs, b_runs)]
    _, p_fpc = mann_whitney(fpc[0], fpc[1])
    cap = [sum(r["capped"] for r in runs) for runs in (a_runs, b_runs)]
    draws = [sum(r["draws"] for r in runs) for runs in (a_runs, b_runs)]
    p_cap = fisher_exact(cap[0], draws[0] - cap[0], cap[1], draws[1] - cap[1])
    tokens_equal = sum(a["codes_sha256"] == b["codes_sha256"] for a, b in zip(a_runs, b_runs))
    return {"test": f"two-sided Mann-Whitney U on frames per character and two-sided Fisher exact on the "
                    f"stop-or-cap rate, each at alpha {alpha}",
            "seeds": len(a_runs),
            "frames_per_character": {"a": probe.spread(fpc[0]), "b": probe.spread(fpc[1]), "p": p_fpc},
            "capped_draws": {"a": [cap[0], draws[0]], "b": [cap[1], draws[1]], "p": p_cap},
            "seeds_with_equal_tokens": tokens_equal,
            "pass": p_fpc >= alpha and p_cap >= alpha}


def check_unmeasured(a_pcm, b_pcm, threshold):
    """The SNR of arm B against arm A, and the listening flag every unmeasured result carries."""
    snr = snr_db(a_pcm, b_pcm)
    return {"test": f"SNR of B against A, at least {threshold} dB",
            "snr_db": None if snr is None else (snr if math.isfinite(snr) else str(snr)),
            "lengths": [len(a_pcm), len(b_pcm)],
            "pass": snr is not None and snr >= threshold,
            "needs_listening": True}


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--render", type=Path, required=True, help="the ggtts-render executable")
    ap.add_argument("--a", type=Path, required=True, help="arm A's option document (the baseline)")
    ap.add_argument("--b", type=Path, required=True, help="arm B's option document")
    ap.add_argument("--work", type=Path, required=True, help="a fresh directory outside the checkout")
    ap.add_argument("--repeats", type=int, default=6, help="timing pairs, arms alternating (default 6, at least 6)")
    ap.add_argument("--seeds", type=int, default=MIN_SEEDS,
                    help=f"seeds of a distribution check (default {MIN_SEEDS}, at least {MIN_SEEDS})")
    ap.add_argument("--alpha", type=float, default=0.01, help="the distribution tests' threshold (default 0.01)")
    ap.add_argument("--snr-db", type=float, default=30.0, help="an unmeasured pair's SNR threshold (default 30)")
    ap.add_argument("--min-effect", type=float, default=0.1,
                    help="the smallest median change, as a fraction of A's median, that reads as changed")
    ap.add_argument("--test-variant", action="append", default=[], metavar="KEY=VALUE=CLASS",
                    help="test-only: a planted variant value a plant build has and the schema never lists")
    ap.add_argument("--control-env", action="append", default=[], metavar="ARM:NAME=VALUE",
                    help=f"test-only: a {CONTROL_PREFIX}* variable set for one arm, the positive controls' delay")
    ap.add_argument("--schema", type=Path, default=SCHEMA, help=argparse.SUPPRESS)
    args = ap.parse_args(argv)
    if args.repeats < 6:
        ap.error("at least six timing pairs: fewer cannot reach the sign test's 0.05")
    if args.seeds < MIN_SEEDS:
        ap.error(f"at least {MIN_SEEDS} seeds")
    props = schema_properties(args.schema)
    planted = {}
    for spec in args.test_variant:
        key, value, cls = (spec.split("=") + ["", ""])[:3]
        if key not in props or cls not in CLASSES:
            ap.error("--test-variant is KEY=VALUE=CLASS with a variant key and one of " + ", ".join(CLASSES))
        planted.setdefault(key, {})[value] = cls
    env = {"a": {}, "b": {}}
    for spec in args.control_env:
        arm, _, rest = spec.partition(":")
        name, _, value = rest.partition("=")
        if arm not in env or not name.startswith(CONTROL_PREFIX):
            ap.error(f"--control-env is a:NAME=VALUE or b:NAME=VALUE with NAME starting {CONTROL_PREFIX}")
        env[arm][name] = value
    try:
        arms = [read_document(p.read_text(encoding="utf8"), props) for p in (args.a, args.b)]
        fixed, va, vb, cls = pair(arms[0], arms[1], props, planted)
    except Refused as refusal:
        print("refused before rendering: " + str(refusal), file=sys.stderr)
        return 2
    work = args.work.resolve()
    if work == probe.ROOT or probe.ROOT in work.parents:
        ap.error("work must be outside the checkout")
    work.mkdir(parents=True, exist_ok=False)
    binary = str(args.render.resolve())

    def run(tag, arm, values, override=None, trace=False, stream=False):
        base = work / tag
        cmd = [binary] + flags({**fixed, **values, **(override or {})}, props) + [
            "--log-level", "error", "--out", str(base) + ".flac", "--codes", str(base) + ".codes",
            "--timing-report", str(base) + ".timing.json"]
        if trace:
            cmd += ["--trace", str(base) + ".trace.jsonl", "--trace-level", "1"]
        if stream:
            cmd += ["--stream", str(base) + ".s16le", "--stream-format", "s16le", "--stream-raw"]
        proc = subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, check=False,
                              env={**os.environ, **env[arm]})
        if proc.returncode:
            raise RuntimeError(f"{tag}: render failed, exit {proc.returncode}: "
                               + proc.stderr.decode("utf8", "replace")[-400:])
        timing = probe.check_timing(json.loads(Path(str(base) + ".timing.json").read_text(encoding="utf8")))
        named = timing.get("scheduler")
        if named and "render.scheduler" in values and named.get("name") == values["render.scheduler"]:
            claimed = (planted.get("render.scheduler", {}) | variant_classes(props).get("render.scheduler", {})).get(
                named["name"])
            if claimed and named.get("identity") != claimed:
                raise RuntimeError(f"{tag}: the build says {named['name']} is {named.get('identity')}, "
                                   f"this command assumed {claimed}")
        out = {"timing": timing, "codes_sha256": probe.sha(Path(str(base) + ".codes")),
               "audio_sha256": probe.sha(Path(str(base) + ".flac")), "frames": timing["frames_generated"]}
        if trace:
            events = [json.loads(line) for line in Path(str(base) + ".trace.jsonl").read_text(
                encoding="utf8").splitlines()]
            ends = [e for e in events if e.get("ev") == "chunk_end"]
            out["draws"], out["capped"] = len(ends), sum(e.get("stop") == "cap" for e in ends)
        if stream:
            out["pcm"] = str(base) + ".s16le"
        return out

    run("warmup-a", "a", va)
    run("warmup-b", "b", vb)
    timed = {"a": [], "b": []}
    for i in range(args.repeats):
        for arm in ("ab" if i % 2 == 0 else "ba"):
            timed[arm].append(run(f"time-{i}-{arm}", arm, va if arm == "a" else vb))
    result = {"format": FORMAT, "a": str(args.a), "b": str(args.b), "fixed": fixed,
              "variants": {"a": va, "b": vb}, "class": cls, "controls": env, "repeats": args.repeats,
              "times": compare_times([r["timing"] for r in timed["a"]], [r["timing"] for r in timed["b"]],
                                     args.min_effect),
              "memory": {"a": None, "b": None,
                         "reason": "no report carries a per-component peak yet; #601 measures process memory"}}
    if cls == "exact":
        result["identity"] = check_exact(timed["a"], timed["b"])
    elif cls == "distribution":
        seeded = {"a": [], "b": []}
        for i in range(args.seeds):
            # Each seed the same for both arms: a text render's sampler seed, a story's seed salt.
            if "render.text" in fixed:
                override = {"render.seed": int(fixed.get("render.seed", DEFAULT_SEED)) + i}
            else:
                override = {"render.seed_salt": f"{fixed.get('render.seed_salt', '')}ab{i}"}
            for arm in ("ab" if i % 2 == 0 else "ba"):
                seeded[arm].append(run(f"seed-{i}-{arm}", arm, va if arm == "a" else vb, override, trace=True))
        result["identity"] = check_distribution(seeded["a"], seeded["b"], characters(fixed), args.alpha)
    else:
        pcm = {arm: read_s16le(run(f"snr-{arm}", arm, va if arm == "a" else vb, stream=True)["pcm"])
               for arm in "ab"}
        result["identity"] = check_unmeasured(pcm["a"], pcm["b"], args.snr_db)
    text = json.dumps(result, indent=2, allow_nan=False) + "\n"
    (work / "summary.json").write_text(text, encoding="utf8")
    print(text, end="")
    return 0 if result["identity"]["pass"] else 1


if __name__ == "__main__":
    sys.exit(main())
