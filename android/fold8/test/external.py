"""Host-only paired evaluation. Only text, instructions and candidate names enter inference."""

import argparse
import csv
import hashlib
import json
import random
import subprocess
from collections import defaultdict
from pathlib import Path

HASHES = {
    "name_list.txt": "3a5ac5327d6a7ad7fa9e7453916bc61a693753886aacbecf732d3b7cf5db0042",
    "test_unsplit.txt": "9bac007c0253d895cfe450056700c537d93990b81712f0d8e2e32f245936d2da",
    "test_split.csv": "a4bcde678438ba1f95224d8e772e40f1f1df7c72f348796b3fafd421c2443a53",
}
MODEL = "cd94463f4cac9c700ec6750df8df005bb6846de410e159d1f5e985e1171693d3"
TASKS = {
    "Emotion": (500, "Which emotion does the speaker express in the target?"),
    "Scene": (300, "Where does this conversation take place?"),
    "DA": (300, "What dialogue act does the target perform?"),
}


def data(root, name):
    b = (root / name).read_bytes()
    if hashlib.sha256(b).hexdigest() != HASHES[name]:
        raise ValueError(name)
    return b.decode("utf-8-sig").replace("\r\n", "\n")


def cped(root):
    rows = list(csv.DictReader(data(root, "test_split.csv").splitlines()))
    dialogs = defaultdict(list)
    for r in rows:
        dialogs[r["Dialogue_ID"]].append(r)
    pool = [d for d in dialogs.values() if len(d) >= 5]
    rng = random.Random(1524)
    rng.shuffle(pool)
    samples = [(d, rng.randrange(4, len(d))) for d in pool[:500]]
    if len(samples) != 500:
        raise ValueError("incomplete CPED sample")
    labels = {k: sorted({r[k] for r in rows}) for k in TASKS}
    for i, (d, t) in enumerate(samples):
        for task, (limit, question) in TASKS.items():
            if i >= limit:
                continue
            r = d[t]
            yield (
                task,
                i,
                [x["Utterance"] for x in d[:t]],
                r["Utterance"],
                question,
                labels[task],
                r[task],
                None,
            )


def novel(root):
    names = [line.split()[1:] for line in data(root, "name_list.txt").splitlines()]
    blocks = data(root, "test_unsplit.txt").strip().split("\n\n")
    if len(blocks) != 298:
        raise ValueError("incomplete speaker split")
    for i, block in enumerate(blocks):
        a = block.splitlines()
        if len(a) != 25:
            raise ValueError("malformed speaker instance")
        prev = a[1:11]
        text = "\n".join(prev)
        candidates = sorted(
            (
                (max(text.rfind(alias) for alias in aliases), j)
                for j, aliases in enumerate(names)
            ),
            reverse=True,
        )
        ids = [j for pos, j in candidates if pos >= 0][:5]
        opts = [names[j][0] for j in ids] + ["other speaker"]
        if len(opts) == 1:
            opts.append("unknown")
        gold = names[int(a[-2].split()[-1])][0]
        yield (
            "speaker",
            i,
            prev,
            a[11],
            "Who says the target quotation?",
            opts,
            gold,
            a[-1].split()[-1],
        )


def run(args):
    with args.model.open("rb") as f:
        if hashlib.file_digest(f, "sha256").hexdigest() != MODEL:
            raise ValueError("wrong weights")
    cases = list((cped if args.dataset == "cped" else novel)(args.root))
    done = set()
    if args.out.exists():
        for line in args.out.read_text().splitlines():
            obj = json.loads(line)
            done.add((obj["task"], obj["index"], obj["arm"]))
    proc = subprocess.Popen(
        [args.exe, args.model, str(args.threads)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
    )
    with args.out.open("a") as out:
        for arm in args.arms:
            for pos, (task, i, before, target, q, labels, gold, category) in enumerate(
                cases
            ):
                if pos % args.shards != args.shard:
                    continue
                if (task, i, arm) in done:
                    continue
                prompt = dict(
                    context="\n".join(before[-arm:]) if arm else "",
                    target=target,
                    instruction=q,
                    options=labels,
                )
                proc.stdin.write(json.dumps(prompt, ensure_ascii=False) + "\n")
                proc.stdin.flush()
                result = json.loads(proc.stdout.readline())
                pred = int(result["decision"]["answer"]) if result else -1
                ref = labels.index(gold) if gold in labels else -2
                print(
                    json.dumps(
                        dict(
                            task=task,
                            index=i,
                            arm=arm,
                            pred=pred,
                            ref=ref,
                            category=category,
                            tokens=result["input_tokens"] if result else 0,
                        )
                    ),
                    file=out,
                    flush=True,
                )
    proc.stdin.close()
    if proc.wait():
        raise RuntimeError("native process failed")


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("dataset", choices=("cped", "novel"))
    for name in ("root", "model", "exe", "out"):
        ap.add_argument(name, type=Path)
    ap.add_argument("arms", nargs="+", type=int)
    ap.add_argument("--threads", type=int, default=1)
    ap.add_argument("--shard", type=int, default=0)
    ap.add_argument("--shards", type=int, default=1)
    args = ap.parse_args()
    if (
        args.threads < 1
        or not 0 <= args.shard < args.shards
        or len(set(args.arms)) != len(args.arms)
        or any(a not in (0, 2, 4) for a in args.arms)
    ):
        ap.error("Invalid threads, shard or context selection")
    run(args)
