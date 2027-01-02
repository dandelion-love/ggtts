"""Native d1-600M Q8 evidence for a single unannotated turn."""

import hashlib
import json
import math
import subprocess
from pathlib import Path

MODEL = "27e187634f07fe636f8bb9795f266bc89f40919d4e615bb3bdf5e3def57d1618"
PLACES = ("tavern", "outdoors", "hall", "chamber")
UNKNOWN = "unknown"


def verify_model(path):
    with Path(path).open("rb") as f:
        digest = hashlib.sha256()
        for block in iter(lambda: f.read(1048576), b""):
            digest.update(block)
        if digest.hexdigest() != MODEL:
            raise ValueError("expected the pinned mixed Q8 scorer")


def prompts(turn, names):
    if not 2 <= len(names) <= 4 or len(set(names)) != len(names):
        raise ValueError("expected two to four distinct cast members")
    shared = dict(context=turn["context"], target=turn["target"])
    return [
        dict(**shared, instruction="Who speaks the target line?", options=[*names, "unknown or another speaker"]),
        dict(
            **shared,
            instruction="Where is the speaker now?",
            options=[
                "busy restaurant or tavern",
                "outdoors in nature",
                "formal assembly hall",
                "enclosed underground or private chamber",
                "none of these places or insufficient evidence",
            ],
        ),
    ]


class Native:
    def __init__(self, exe, model):
        verify_model(model)
        self.proc = subprocess.Popen(
            [exe, model, "1"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf8"
        )

    def __enter__(self):
        return self

    def __exit__(self, kind, *_):
        self.proc.stdin.close()
        self.proc.stdout.close()
        if self.proc.wait() and not kind:
            raise RuntimeError("native evaluator failed")

    def predict(self, turn, names):
        result = {}
        for axis, prompt, choices in zip(("speaker", "scene"), prompts(turn, names), (names, PLACES)):
            print(json.dumps(prompt), file=self.proc.stdin, flush=True)
            row = json.loads(self.proc.stdout.readline())
            labels = (*choices, UNKNOWN)
            probs = [row["probabilities"]["answer"][str(i)] for i in range(len(labels))]
            if not all(math.isfinite(v) and 0 <= v <= 1 for v in probs) or abs(sum(probs) - 1) > 1e-4:
                raise ValueError("invalid probabilities")
            k = int(row["decision"]["answer"])
            if not 0 <= k < len(labels) or probs[k] != max(probs):
                raise ValueError("invalid decision")
            result[axis] = [labels[k], probs[k]]
        return result
