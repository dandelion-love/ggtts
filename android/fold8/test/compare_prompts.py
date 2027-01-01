"""Reproduce the d1-600M prompt sweep on the host. Run from android/fold8."""
import argparse
import hashlib
import json
import subprocess
from pathlib import Path
from prompt_scores import CASES, score

ARMS = {0: 'Original', 1: 'Chinese', 2: 'Chinese examples', 3: 'Chinese options',
        4: 'Focused', 5: 'Four examples', 6: 'Bilingual options', 7: 'Cue translation'}


def evaluate(binary, model, split):
    versions = list(ARMS) if split == 'tune' else [0, 4, 5, 7]
    inputs = ''.join(f"{r['id']}\t{r['context']}\t{r['target']}\n"
                     for r in CASES if r['split'] == split)
    result = subprocess.run([binary, model, *map(str, versions)], input=inputs,
                            encoding='utf-8', stdout=subprocess.PIPE, check=True)
    rows = {arm: {} for arm in versions}
    for line in result.stdout.splitlines():
        case, arm, raw = line.split('\t')
        group = rows[int(arm)]
        if case in group:
            raise ValueError('Duplicate prediction')
        group[case] = json.loads(raw)
    return {ARMS[v]: {'summary': score(group, split), 'cases': group}
            for v, group in rows.items()}


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('binary', type=Path)
    parser.add_argument('model', type=Path)
    parser.add_argument('split', choices=['tune', 'held'])
    args = parser.parse_args()
    expected = json.loads(Path('assets/models.json').read_text())[0]['sha256']
    with args.model.open('rb') as stream:
        if hashlib.file_digest(stream, 'sha256').hexdigest() != expected:
            raise ValueError('Expected the pinned 600M GGUF')
    print(json.dumps(evaluate(args.binary, args.model, args.split), indent=2))
