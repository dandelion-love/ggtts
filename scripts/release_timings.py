#!/usr/bin/env python3
"""Record and report how long each stage of a release took.

A release passes through six stages, each recorded with a start and an end time in UTC:

* ``device_gate`` and ``cuda_gate``: written into ``rc-gate.json`` by ``scripts/rc_gate.py`` (the device gate's times come
  from the ``report.json`` of ``apps/flutter/tool/device_flows.py`` when the gate reads one with ``--device-report``);
* ``changelog``, ``promotion``, ``release_build`` and ``asset_upload``: written into ``release-timings.json`` by the
  release workflow (``collect``), which attaches it to the release.

The changelog and promotion times are read from git, so nobody types them in:

* changelog: from the author time of the oldest commit that added the tag's ``## <tag>`` heading to CHANGELOG.md, to
  the commit time of the first merge that brought it onto the promoted rc commit (the pull request's merge);
* promotion: from the author time of the commit the promotion merge brought in (the promotion branch's commit), to the
  commit time of the tag's own commit (the promotion pull request's merge).

Subcommands:

* ``collect``: write ``release-timings.json`` (an existing file keeps every field it has; its stages are updated);
* ``check FILE...``: exit 1 when any stage is missing a time, a time has no timezone, or a stage ends before it starts;
* ``render FILE...``: print each stage's start, end and time, and the release's total, from any mix of ``rc-gate.json``
  and ``release-timings.json``; ``--markdown`` prints a table for a release README. Exit 1 when ``check`` would.
"""
import argparse
import datetime
import json
from pathlib import Path
import re
import subprocess
import sys

SCHEMA = "ggtts-release-timings/1"

# In the order a release passes through them.
STAGES = ("device_gate", "cuda_gate", "changelog", "promotion", "release_build", "asset_upload")
LABELS = {"device_gate": "Device gate", "cuda_gate": "CUDA gate", "changelog": "Changelog",
          "promotion": "Promotion", "release_build": "Release build", "asset_upload": "Asset upload"}

UTC = datetime.timezone.utc


# ---- Times ---------------------------------------------------------------------------------------------------------

def parse_time(value):
    """A timezone-aware datetime in UTC from an ISO 8601 string (``Z`` or an offset) or epoch seconds.

    Raises ValueError for anything else, including an ISO time with no timezone: its UTC time is unknown.
    """
    if isinstance(value, datetime.datetime):
        if value.tzinfo is None:
            raise ValueError(f"{value.isoformat()!r} has no timezone")
        return value.astimezone(UTC)
    if isinstance(value, bool) or value is None:
        raise ValueError(f"not a time: {value!r}")
    if isinstance(value, (int, float)) or (isinstance(value, str) and re.fullmatch(r"\d+(\.\d+)?", value.strip())):
        return datetime.datetime.fromtimestamp(float(value), UTC)
    if not isinstance(value, str):
        raise ValueError(f"not a time: {value!r}")
    text = value.strip()
    if text.endswith(("Z", "z")):
        text = text[:-1] + "+00:00"
    try:
        parsed = datetime.datetime.fromisoformat(text)
    except ValueError:
        raise ValueError(f"not an ISO 8601 time: {value!r}") from None
    if parsed.tzinfo is None:
        raise ValueError(f"{value!r} has no timezone")
    return parsed.astimezone(UTC)


def stamp(value):
    """The UTC ISO 8601 form every stage is written in, to the second: 2026-12-12T15:38:25Z."""
    return parse_time(value).strftime("%Y-%m-%dT%H:%M:%SZ")


def stage(started, finished, source, **extra):
    """One stage's record. A time that cannot be read is recorded as null, with the reason."""
    entry = {"started": None, "finished": None, "source": source}
    reasons = []
    for key, value in (("started", started), ("finished", finished)):
        if value in (None, ""):
            reasons.append(f"no {key} time")
            continue
        try:
            entry[key] = stamp(value)
        except ValueError as exc:
            reasons.append(f"{key}: {exc}")
    entry.update({k: v for k, v in extra.items() if v is not None})
    if reasons:
        entry["reason"] = "; ".join(([entry["reason"]] if entry.get("reason") else []) + reasons)
    return entry


def missing(source, reason):
    """A stage whose times were not recorded, saying why."""
    return {"started": None, "finished": None, "source": source, "reason": reason}


def problems(stages, required=STAGES):
    """What is wrong with `stages`: every stage in `required` needs a start and an end, each with a timezone, and no
    stage may end before it starts. An empty list means every time is present and in order."""
    found = []
    for name in required:
        entry = stages.get(name)
        if not isinstance(entry, dict):
            found.append(f"{name}: not recorded")
            continue
        times = {}
        for key in ("started", "finished"):
            if entry.get(key) in (None, ""):
                why = f" ({entry['reason']})" if entry.get("reason") else ""
                found.append(f"{name}: no {key} time{why}")
                continue
            try:
                times[key] = parse_time(entry[key])
            except ValueError as exc:
                found.append(f"{name}: {key}: {exc}")
        if len(times) == 2 and times["finished"] < times["started"]:
            found.append(f"{name}: ends at {stamp(times['finished'])}, before it starts at {stamp(times['started'])}")
    for name in sorted(set(stages) - set(STAGES)):
        found.append(f"{name}: not a release stage (one of {', '.join(STAGES)})")
    return found


def merge(reports):
    """The `stages` of every report, in one dict. A stage recorded differently in two reports is a problem."""
    stages, conflicts = {}, []
    for label, report in reports:
        for name, entry in (report.get("stages") or {}).items():
            if name in stages and stages[name][1] != entry:
                conflicts.append(f"{name}: recorded differently in {stages[name][0]} and {label}")
                continue
            stages[name] = (label, entry)
    return {name: entry for name, (_, entry) in stages.items()}, conflicts


def duration(seconds):
    seconds = int(round(seconds))
    return f"{seconds // 3600}:{seconds % 3600 // 60:02d}:{seconds % 60:02d}"


def render(stages, markdown=False):
    """Each stage's start, end and time, then the total: first start to last end, and the stages' sum."""
    rows, spans = [], []
    for name in STAGES:
        entry = stages.get(name) or {}
        try:
            start, end = parse_time(entry.get("started")), parse_time(entry.get("finished"))
        except ValueError:
            start = end = None
        took = duration((end - start).total_seconds()) if start and end and end >= start else "not recorded"
        if start and end and end >= start:
            spans.append((start, end))
        rows.append((LABELS[name], entry.get("started") or "-", entry.get("finished") or "-", took,
                     entry.get("source") or "-"))
    if spans:
        wall = duration((max(e for _, e in spans) - min(s for s, _ in spans)).total_seconds())
        total = sum((e - s).total_seconds() for s, e in spans)
        summary = (f"Total: {wall} from the first recorded start to the last recorded end; the {len(spans)} recorded "
                   f"stages took {duration(total)} between them.")
    else:
        summary = "Total: no stage has both times recorded."
    head = ("Stage", "Started (UTC)", "Finished (UTC)", "Time (h:mm:ss)", "Source")
    if markdown:
        lines = ["| " + " | ".join(head) + " |", "|" + "---|" * len(head)]
        lines += ["| " + " | ".join(row) + " |" for row in rows]
    else:
        widths = [max(len(r[i]) for r in [head, *rows]) for i in range(len(head))]
        lines = ["  ".join(c.ljust(w) for c, w in zip(row, widths)).rstrip() for row in [head, *rows]]
    return "\n".join(lines + ["", summary])


# ---- What git records ----------------------------------------------------------------------------------------------

def git(root, *args):
    return subprocess.check_output(["git", "-C", str(root), *args], text=True).strip()


def commit_info(root, rev):
    """(sha, parents, author time, commit time, subject) of one commit."""
    sha, parents, authored, committed, subject = git(root, "log", "-1", "--format=%H%x1f%P%x1f%aI%x1f%cI%x1f%s",
                                                     rev).split("\x1f", 4)
    return sha, parents.split(), authored, committed, subject


def pull_request(subject):
    match = re.match(r"Merge pull request #(\d+)\b", subject)
    return int(match.group(1)) if match else None


def promoted_rc(root, subject):
    """The rc commit a promotion commit's subject names ("Promote rc 25c66745 to main: v1.0.9"), if git has it."""
    match = re.search(r"\bPromote rc ([0-9a-f]{7,40})\b", subject)
    if not match:
        return None
    try:
        return git(root, "rev-parse", "--verify", "--quiet", match.group(1) + "^{commit}")
    except subprocess.CalledProcessError:
        return None


def tag_time(root, tag):
    """When `tag` was made: an annotated tag's tagger time, else its commit's commit time; None when git cannot say."""
    try:
        return git(root, "for-each-ref", "--format=%(taggerdate:iso-strict)", f"refs/tags/{tag}") or \
            commit_info(root, f"{tag}^{{commit}}")[3]
    except (OSError, subprocess.CalledProcessError, ValueError):
        return None


def git_stages(root, tag):
    """The changelog and promotion stages of `tag`, read from git (module docstring). Never raises: a stage git cannot
    give is recorded as missing, with the reason."""
    source = "git"
    try:
        sha, parents, authored, committed, subject = commit_info(root, f"{tag}^{{commit}}")
    except (OSError, subprocess.CalledProcessError, ValueError) as exc:
        reason = f"cannot read {tag} from git: {exc}"
        return {"changelog": missing(source, reason), "promotion": missing(source, reason)}
    out = {}
    # The promotion: the tag's commit merged the promotion branch, whose commit is its second parent.
    if len(parents) >= 2:
        branch = commit_info(root, parents[1])
        out["promotion"] = stage(branch[2], committed, source, pr=pull_request(subject), commit=sha)
        rc = promoted_rc(root, branch[4]) or parents[1]
    else:
        out["promotion"] = stage(authored, committed, source, commit=sha,
                                 reason="the tag's commit is not a merge, so this is its own author to commit time")
        rc = promoted_rc(root, subject) or sha
    # The changelog: the oldest commit on the promoted rc that added the tag's heading, to the merge that took it in.
    heading = "^## " + re.escape(tag).replace("\\-", "-") + "( |$)"
    try:
        found = git(root, "log", "--format=%H", "-E", "-G", heading, rc, "--", "CHANGELOG.md").split()
    except (OSError, subprocess.CalledProcessError) as exc:
        out["changelog"] = missing(source, f"cannot search CHANGELOG.md: {exc}")
        return out
    if not found:
        out["changelog"] = missing(source, f"no commit reachable from {rc[:12]} adds a '## {tag}' heading to "
                                           "CHANGELOG.md")
        return out
    added = commit_info(root, found[-1])
    merges = git(root, "rev-list", "--ancestry-path", "--merges", "--reverse", f"{added[0]}..{rc}").split()
    if merges:
        merged = commit_info(root, merges[0])
        out["changelog"] = stage(added[2], merged[3], source, pr=pull_request(merged[4]), commit=added[0])
    else:
        out["changelog"] = stage(added[2], added[3], source, commit=added[0],
                                 reason="no merge took the changelog commit in; this is its own author to commit time")
    return out


# ---- Commands ------------------------------------------------------------------------------------------------------

def load(path):
    data = json.loads(Path(path).read_text(encoding="utf-8"))
    if not isinstance(data, dict):
        raise ValueError(f"{path}: not a JSON object")
    return data


def collect(args):
    out = Path(args.out)
    report = load(out) if out.exists() else {}
    report.setdefault("schema", SCHEMA)
    report["tag"] = args.tag
    if args.commit:
        report["commit"] = args.commit
    if args.run:
        report["run"] = args.run
    stages = report.setdefault("stages", {})
    stages.update(git_stages(args.root, args.tag))
    for name in ("release_build", "asset_upload"):
        started, finished = getattr(args, name + "_started"), getattr(args, name + "_finished")
        if started is None and finished is None:
            continue
        reason = None
        if name == "release_build" and not started:
            # No push time given: the tag's own creation time (an annotated tag's, else its commit's) is the nearest.
            started = tag_time(args.root, args.tag)
            reason = "no push time was given; the start is the tag's creation time"
        stages[name] = stage(started, finished, args.source, reason=reason)
    report.setdefault("notes", [
        "Times are UTC. The device and CUDA gates are recorded in the promotion's rc-gate.json, not here: render "
        "both files together (scripts/release_timings.py render rc-gate.json release-timings.json).",
        "release_build runs from the tag's push to the start of the publish job, so it includes the smoke jobs; "
        "asset_upload is scripts/publish_release.sh. This file's own attestation and upload come after it."])
    out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    found = problems(stages, required=("changelog", "promotion", "release_build", "asset_upload"))
    for line in found:
        print(f"release_timings: {line}", file=sys.stderr)
    print(render(stages))
    return 0


def read_stages(paths):
    reports, errors = [], []
    for path in paths:
        try:
            reports.append((str(path), load(path)))
        except (OSError, ValueError) as exc:
            errors.append(f"{path}: unreadable: {exc}")
    stages, conflicts = merge(reports)
    return stages, errors + conflicts


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("collect", help="write release-timings.json for a tag")
    c.add_argument("--tag", required=True)
    c.add_argument("--out", default="release-timings.json")
    c.add_argument("--root", default=".", help="the git checkout (full history, with rc) to read times from")
    c.add_argument("--commit")
    c.add_argument("--run", help="the release workflow run's URL")
    c.add_argument("--source", default="release workflow", help="what measured the build and upload times")
    for name in ("release-build", "asset-upload"):
        for edge in ("started", "finished"):
            c.add_argument(f"--{name}-{edge}", help="ISO 8601 with a timezone, or epoch seconds")
    for name in ("check", "render"):
        p = sub.add_parser(name)
        p.add_argument("files", nargs="+", type=Path, help="rc-gate.json and/or release-timings.json")
        if name == "render":
            p.add_argument("--markdown", action="store_true")
    args = parser.parse_args(argv)
    if args.cmd == "collect":
        return collect(args)
    stages, found = read_stages(args.files)
    found += problems(stages)
    if args.cmd == "render":
        print(render(stages, markdown=args.markdown))
    for line in found:
        print(f"release_timings: {line}", file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
