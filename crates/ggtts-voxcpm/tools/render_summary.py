#!/usr/bin/env python3
"""Summarise a directory tools/render_fixtures.sh wrote: one row a chunk, and the figures the draft profile cites.

    python3 tools/render_summary.py OUT_DIR

It reads each render's trace (the chunks, their frames, how each stopped, the judge's seconds of speech a character)
and its instrument report, and prints a Markdown table. Nothing here judges how a render sounds.
"""
import json
import pathlib
import sys


def main() -> int:
    out = pathlib.Path(sys.argv[1])
    rows = []
    for trace in sorted(out.glob("*.trace.jsonl")):
        run = trace.name[: -len(".trace.jsonl")]
        header, texts = None, {}
        for line in trace.read_text(encoding="utf-8").splitlines():
            e = json.loads(line)
            if e["ev"] == "trace":
                header = e
            elif e["ev"] == "chunk_begin":
                texts[(e["chunk"], e["draw"])] = e["text"]
            elif e["ev"] == "chunk_end":
                text = texts[(e["chunk"], e["draw"])]
                rows.append(
                    {
                        "run": run,
                        "chunk": e["chunk"],
                        "draw": e["draw"],
                        "chars": len(text),
                        "latin": text.isascii(),
                        "frames": e["frames"],
                        "audio_s": e["frames"] * header["units"]["frame_s"],
                        "stop": e["stop"],
                        "spc": e.get("spc"),
                        "verdict": e.get("verdict") or "kept",
                        "ms": e["ms"],
                    }
                )
        report = out / f"{run}.report" / "report.json"
        if report.exists():
            statuses = {
                i.get("name"): i.get("status") for i in json.loads(report.read_text(encoding="utf-8")).get("instruments", [])
            }
            bad = {k: v for k, v in statuses.items() if v != "ok"}
            print(f"{run}: instruments {len(statuses) - len(bad)} ok" + (f", not ok: {bad}" if bad else ""))
    print()
    print("| Render | Chunk | Characters | Frames | Audio (s) | Stop | Speech a character (s) | Verdict | Engine time / audio |")
    print("|---|---|---|---|---|---|---|---|---|")
    for r in rows:
        spc = "n/a" if r["spc"] is None else f"{r['spc']:.3f}"
        print(
            f"| {r['run']} | {r['chunk']} | {r['chars']} | {r['frames']} | {r['audio_s']:.2f} | {r['stop']} | {spc} | "
            f"{r['verdict']} | {r['ms'] / 1000 / r['audio_s']:.2f} |"
        )
    for name, keep in (("Chinese", lambda r: not r["latin"]), ("Latin script", lambda r: r["latin"])):
        spcs = sorted(r["spc"] for r in rows if keep(r) and r["spc"] is not None and r["draw"] == 0)
        if spcs:
            print(f"\n{name} first draws: {len(spcs)}, speech a character {spcs[0]:.3f} to {spcs[-1]:.3f} s")
    stops = sorted({r["stop"] for r in rows})
    kept = sum(r["verdict"] == "kept" for r in rows)
    print(f"stops: {stops}; kept {kept} of {len(rows)} draws")
    return 0


if __name__ == "__main__":
    sys.exit(main())
