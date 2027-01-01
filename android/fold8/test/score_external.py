"""Replay fixed test rows without storing dialogue, alias lists or source text."""

from collections import Counter, defaultdict
from pathlib import Path
import json
import re
import sys
from external import cped, novel, HASHES, MODEL

DEFAULT = {"Scene": "home", "Emotion": "neutral", "DA": "statement-non-opinion"}
CUES = {
    "Emotion": [
        ("grateful", "谢谢|感谢|感激"),
        ("fear", "害怕|吓死|恐怖|可怕"),
        ("worried", "担心|怎么办|着急"),
        ("anger", "生气|气死|混蛋|闭嘴|滚蛋|可恶"),
        ("disgust", "恶心|讨厌"),
        ("sadness", "伤心|难过|流泪"),
        ("happy", "开心|高兴|太好了|哈哈"),
        ("astonished", "天哪|怎么可能|居然|竟然"),
        ("depress", "失望|没用|算了"),
    ],
    "Scene": [
        ("hospital", "医生|护士|住院|病房|医院"),
        ("restaurant", "点菜|买单|菜单|服务员|结账|上菜"),
        ("office", "老板|经理|开会|办公室|文件|公司"),
        ("school", "同学|老师|上课|学校|教室"),
        ("mall", "商场|试穿|打折"),
        ("car", "开车|司机|停车|下车|上车"),
        ("outdoor", "公园|街上|路口|马路"),
        ("sports-venue", "球场|健身房"),
        ("entertainment-venue", "酒吧|唱歌|KTV|电影院"),
        ("home", "客厅|卧室|厨房|回家"),
    ],
    "DA": [
        ("apology", "对不起|抱歉|不好意思"),
        ("thanking", "谢谢|感谢"),
        ("greeting", "你好|早上好"),
        ("conventional-closing", "再见|拜拜"),
        ("question", "[?？]|[吗呢么]$|什么|为什么|怎么|谁|哪[儿里]|多少|是不是|有没有"),
        ("command", "^请|^别|^不要|^快|给我|赶紧"),
        ("statement-opinion", "我觉得|我认为|我想|应该|肯定|可能"),
        ("agreement", "^没错$|^同意$"),
        ("acknowledge", "^嗯+$|^哦+$"),
    ],
}


def baseline(task, history, target, options):
    if task == "speaker":
        # The first candidate is the last surname or alias mention in the prior ten lines.
        return (
            0 if options[0] != "other speaker" else -1,
            bool(re.search(r"(说|问|喊|道|叫|答)[：:，,。]?$", history[-1])),
        )
    text = " ".join(history[-4:] + [target]) if task == "Scene" else target
    for label, pattern in CUES[task]:
        if re.search(pattern, text):
            return options.index(label), True
    return options.index(DEFAULT[task]), False


def scores(group, key):
    y = [v["ref"] for v in group]
    p = [v[key] for v in group]
    result = dict(
        n=len(y),
        hits=sum(a == b for a, b in zip(y, p)),
        accuracy=sum(a == b for a, b in zip(y, p)) / len(y),
    )
    if group[0]["task"] != "speaker":
        f = []
        for c in sorted(set(y)):
            tp = sum(a == b == c for a, b in zip(y, p))
            f.append(2 * tp / (y.count(c) + p.count(c)))
        result["macro_f1"] = sum(f) / len(f)
    if key not in ("rules", "default"):
        result["rescues"] = sum(v["rules"] != v["ref"] == v[key] for v in group)
        result["regressions"] = sum(v["rules"] == v["ref"] != v[key] for v in group)
    return result


def evaluate(root, dataset, arms):
    cases = list((cped if dataset == "cped" else novel)(root))
    table = {}
    for line in (root / (dataset + ".jsonl")).read_text().splitlines():
        o = json.loads(line)
        key = (o["task"], o["index"], o["arm"])
        if key in table:
            raise ValueError("duplicate")
        table[key] = o
    groups = defaultdict(list)
    results = []
    for task, i, before, target, _, opts, gold, category in cases:
        ref = opts.index(gold) if gold in opts else -2
        rule, matched = baseline(task, before, target, opts)
        row = dict(task=task, index=i, category=category, ref=ref, rules=rule)
        if task != "speaker":
            row["default"] = opts.index(DEFAULT[task])
        for arm in arms:
            o = table.pop((task, i, arm))
            if o["ref"] != ref or o["category"] != category:
                raise ValueError("reference mismatch")
            if not (0 <= o["pred"] < len(opts) and 0 < o["tokens"] <= 1024):
                raise ValueError("invalid prediction or token count")
            row[f"context_{arm}"] = o["pred"]
            row[f"tokens_{arm}"] = o["tokens"]
        row["hybrid"] = rule if matched else row["context_2"]
        row["used_model"] = not matched
        groups[task].append(row)
        if category:
            groups[category].append(row)
            if ref != -2:
                groups["retrieved"].append(row)
        results.append(row)
    if table:
        raise ValueError("unexpected rows")
    report = {}
    for key, g in groups.items():
        methods = ["rules", *[f"context_{a}" for a in arms], "hybrid"]
        if "default" in g[0]:
            methods.insert(0, "default")
        report[key] = {m: scores(g, m) for m in methods}
        report[key]["hybrid"]["calls"] = sum(v["used_model"] for v in g)
        if "default" in g[0]:
            labels = next(c[5] for c in cases if c[0] == key)
            report[key]["labels"] = labels
            report[key]["support"] = dict(Counter(labels[v["ref"]] for v in g))
        else:
            report[key]["covered"] = sum(v["ref"] >= 0 for v in g)
    return report, results


if __name__ == "__main__":
    root = Path(sys.argv[1])
    arms = [0, 2, 4]
    bundle = dict(
        schema="ggtts-host-text/1",
        model="d1-omni-600M-Q8_0.gguf",
        model_sha256=MODEL,
        runtime="6515fc4bd96fbd8631027319b1a6be75eb0bf7d9",
        data_hashes=HASHES,
        seed=1524,
        context_lines=arms,
        summary={},
        rows=[],
    )
    for dataset in ("cped", "novel"):
        report, results = evaluate(root, dataset, arms)
        bundle["summary"].update(report)
        bundle["rows"].extend(results)
    Path(sys.argv[2]).write_text(json.dumps(bundle, ensure_ascii=False, indent=2))
