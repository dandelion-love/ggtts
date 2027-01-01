"""Compare check_decision JSON lines with pinned CPU SystemOne results, offline."""
import argparse
import json
import math
from pathlib import Path

HERE = Path(__file__).resolve().parent
ASSETS = HERE.parent / "assets"
CASES = ("B01", "B03")
TOLERANCE = 0.005


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unit(value):
    return type(value) in (int, float) and 0 <= value <= 1


def check(row, expected, questions):
    """Check ordered option probabilities and the downstream decision mapping."""
    require(row["input_tokens"] == expected["tokens"], "different token count")
    require(set(row["probabilities"]) == set(questions), "wrong question set")
    max_delta = 0.0
    winners = {}
    for name, question in questions.items():
        keys = list(question["criteria"])
        probs = row["probabilities"][name]
        values = expected[name]
        require(set(probs) == set(keys) and len(values) == len(keys), name + " options")
        require(all(unit(v) for v in probs.values()), name + " probability out of range")
        require(abs(sum(probs.values()) - 1) < 1e-6, name + " not normalized")
        winner = keys[values.index(max(values))]
        require(max(keys, key=probs.get) == winner, name + " choice changed")
        winners[name] = winner
        delta = max(abs(probs[k] - v) for k, v in zip(keys, values))
        max_delta = max(max_delta, delta)
    decision = row["decision"]
    for key in ("emotion", "pace", "volume"):
        require(decision[key] == winners[key], key + " mapping")
    speaker = winners["speaker"]
    if speaker != "narrator":
        speaker = questions["speaker"]["criteria"][speaker] if speaker != "unknown" else None
    require(decision.get("speaker") == speaker, "speaker mapping")
    intensity = {"low": 0, "medium": 0.5, "high": 1}[winners["intensity"]]
    require(decision["intensity"] == intensity, "intensity mapping")
    confidence = decision["confidence"]
    require(unit(confidence), "emotion confidence")
    require(math.isfinite(row["forward_ms"]) and row["forward_ms"] >= 0, "invalid timing")
    return max_delta, abs(confidence - expected["confidence"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--request", choices=CASES, help="print reference request instead")
    parser.add_argument("--choices-only", action="store_true",
                        help="diagnose matching winners independently of score parity")
    parser.add_argument("--cpu", choices=["haswell", "zen4"], default="haswell")
    parser.add_argument("model", choices=["600M", "2B"], nargs="?")
    parser.add_argument("output", type=Path, nargs="?")
    args = parser.parse_args()
    ref = read(HERE / "decision_reference.json")
    questions = ref["questions"]
    if args.request:
        cases = read(ASSETS / "cantonese-v1.json")["cases"]
        case = next(c for c in cases if c["id"] == args.request)
        state = "Context: " + case["context"] + "\nTarget: " + case["target"]
        print(json.dumps(dict(state=state, questions=questions), ensure_ascii=False))
        return
    if not args.model or not args.output:
        parser.error("provide model and check_decision output, or --request")
    model = ref["models"][args.model]
    listed = {item["file"]: item["sha256"] for item in read(ASSETS / "models.json")}
    require(listed.get(model["file"]) == model["sha256"], "catalog pin changed")
    rows = args.output.read_text(encoding="utf-8").splitlines()
    require(len(rows) == len(CASES), "expected B01 followed by B03")
    failed = False
    for case, raw in zip(CASES, rows):
        delta, confidence = check(json.loads(raw), model[args.cpu][case], questions)
        failed |= max(delta, confidence) > TOLERANCE
        print(f"{args.model} {args.cpu} {case} choices match, max |Δp| {delta:.8g}, "
              f"|Δconfidence| {confidence:.8g}")
    if failed:
        message = f"Numerical comparison exceeds {TOLERANCE} tolerance"
        if not args.choices_only:
            raise SystemExit(message)
        print(message + " (choices-only diagnostic)")


if __name__ == "__main__":
    main()
