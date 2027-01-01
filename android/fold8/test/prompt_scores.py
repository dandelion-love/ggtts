"""Score check_prompts output separately for tuning and evaluation."""
import json
import statistics
import sys
from pathlib import Path

CASES = json.loads((Path(__file__).parents[1] / 'assets/cantonese-v1.json').read_text())['cases']
LABELS = ('neutral', 'sad', 'angry', 'fear')


def score(rows, split):
    cases = {x['id']: x['emotions'] for x in CASES if x['split'] == split}
    assert cases.keys() == rows.keys()
    fixed = [(labels[0], rows[k]['decision']['emotion'])
             for k, labels in cases.items() if len(labels) == 1]
    counts = {}
    for label in LABELS:
        tp = fixed.count((label, label))
        gold = sum(a == label for a, b in fixed)
        predicted = sum(b == label for a, b in fixed)
        counts[label] = (tp, gold, predicted)
    return dict(f1=statistics.mean(2 * t / (g+p) for t,g,p in counts.values() if g+p),
                correct=sum(a == b for a,b in fixed), total=len(fixed),
                ambiguous=sum(rows[k]['decision']['emotion'] in v for k,v in cases.items() if len(v)>1),
                false_interventions=sum(a=='neutral' and b not in ('neutral','abstain') for a,b in fixed),
                median_tokens=statistics.median(r['input_tokens'] for r in rows.values()),
                median_forward_ms=statistics.median(r['forward_ms'] for r in rows.values()),
                tp_gold_predicted=counts)


if __name__ == '__main__':
    arms = {}
    for line in sys.stdin:
        case, arm, raw = line.split('\t')
        assert case not in arms.setdefault(arm, {})
        arms[arm][case] = json.loads(raw)
    print(json.dumps({a: score(rows, sys.argv[1]) for a, rows in arms.items()}, indent=2))
