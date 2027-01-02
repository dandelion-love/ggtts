"""Opt-in, book-scoped continuity for reviewed Cantonese audiobook direction."""

import hashlib
import json
import math
import os
from pathlib import Path
import re
import sqlite3
from dataclasses import dataclass

from .audiobook import Cue
from .d1 import PLACES, UNKNOWN

AMBIGUOUS = re.compile(r"陌生|同時|一齊|有人|眾人齊|幾把聲")
CONTINUE = re.compile(r"^(?:佢|他|她)(?:又|再|接住|繼續|跟住|補充|續道)")
ADDRESS = re.compile(r"對住?|向|問起|望住|叫住|指住|攔住|望向|同")
MOVE = re.compile(r"入到|走入|去到|踏入|返到|離開|走出|轉場|翌日|多年後|另一邊|登上|抵達|飛到")
OUTSIDE = re.compile(r"車廂|馬車|船艙|市集|坊市|藥舖|法器舖|學堂|書院|街市|店舖")
PLACES_RE = (
    r"酒樓|茶樓|飯館|酒館|客棧|食客",
    r"松林|竹林|山崖|峰頂|河岸|江邊|雪嶺|雲海|山谷",
    r"議事堂|大殿|正殿|議事廳|宗祠",
    r"石室|地牢|密室|石窟|地底|暗室",
)
MENTION = re.compile(r"提起|聽講|記得|憶起|回想|打算|想去|夢見|曾經|準備去")
LIMIT = 4


@dataclass(frozen=True)
class Suggestion:
    speaker: str
    scene: str
    speaker_source: str
    scene_source: str
    changed: bool

    def cue(self, text, *, approve_voice=False, approve_change=False, pause_ms=0, reading=None):
        """No automatic voice swap. A reviewed scene change can request a pause."""
        role = self.speaker if approve_voice and self.speaker != UNKNOWN else "narrator"
        return Cue(text, role, reading, pause_ms if self.changed and approve_change else 0)


def _links(context, names, aliases):
    for name in names:
        for match in re.finditer(
            r"(?:原來|其實)([\u3400-\u9fff]{1,10}?)(?:就係|就是|即係)" + re.escape(name) + r"(?=[，。！？；：\s]|$)",
            context,
        ):
            alias = match[1]
            if alias not in names:
                aliases[alias] = name if aliases.get(alias, name) == name else UNKNOWN


def _actor(context, names, aliases, previous, guess):
    tail = re.split("[。！？；]", context.rstrip("。！？；"))[-1].strip()
    if AMBIGUOUS.search(tail):
        return UNKNOWN, "ambiguous"
    if CONTINUE.search(tail):
        return previous, "continuation" if previous != UNKNOWN else "unresolved"
    lookup = {**aliases, **{n: n for n in names}}
    pattern = "|".join(map(re.escape, sorted(lookup, key=len, reverse=True)))
    # A name after an address marker can be the listener.
    subjects = []
    for m in re.finditer(pattern, tail):
        if not any(a.end() == m.start() for a in ADDRESS.finditer(tail[: m.start()])):
            subjects.append(lookup[m[0]])
    if len(set(subjects)) > 1:
        return UNKNOWN, "ambiguous"
    if subjects:
        return subjects[0], "cast" if subjects[0] != UNKNOWN else "conflict"
    if re.search(pattern, tail):
        return UNKNOWN, "addressee"
    return guess, "model" if guess != UNKNOWN else "unresolved"


def _place(context, previous, age, guess, lexical):
    here = MENTION.split(context, 1)[0]
    moved = bool(MOVE.search(here))
    if lexical:
        matches = [
            (m.start(), key)
            for key, pattern in zip((*PLACES, UNKNOWN), (*PLACES_RE, OUTSIDE))
            for m in re.finditer(pattern, here)
        ]
        if matches:
            return max(matches)[1], "landmark", 0
    if not moved and previous != UNKNOWN and age < LIMIT:
        return previous, "carry", age + 1
    if MENTION.search(context) or (not moved and age >= LIMIT):
        return UNKNOWN, "unresolved", 0
    return guess, "model" if guess != UNKNOWN else "unresolved", 0


def decide(turn, names, evidence, state, *, lexical=True):
    """One forward step. Input narration is separate from the quoted line."""
    guesses = []
    for axis, valid in (("speaker", names), ("scene", PLACES)):
        label, p = evidence[axis]
        if label not in (*valid, UNKNOWN) or not math.isfinite(p) or not 0 <= p <= 1:
            raise ValueError("invalid evidence")
        guesses.append(label if p >= 0.75 else UNKNOWN)
    context = turn["context"].strip()
    aliases = dict(state.get("aliases", {}))
    _links(context, names, aliases)
    same = turn["chapter"] == state.get("chapter")
    previous = state.get("scene", UNKNOWN) if same else UNKNOWN
    last = state.get("speaker", UNKNOWN) if same else UNKNOWN
    actor, source = _actor(context, names, aliases, last, guesses[0])
    scene, origin, age = _place(context, previous, state.get("age", 0) if same else 0, guesses[1], lexical)
    suggestion = Suggestion(actor, scene, source, origin, scene != UNKNOWN and scene != previous)
    return suggestion, dict(chapter=turn["chapter"], aliases=aliases, speaker=actor, scene=scene, age=age)


def with_history(turn, state):
    """Expose only prior relevant facts to d1. Never add history to spoken text."""
    context = turn["context"]
    notes = [
        alias + "=" + name for alias, name in state.get("aliases", {}).items() if name != UNKNOWN and alias in context
    ]
    if turn["chapter"] == state.get("chapter"):
        if CONTINUE.search(context.strip()) and state["speaker"] != UNKNOWN:
            notes.append("Previous speaker: " + state["speaker"])
        if state["scene"] != UNKNOWN and state["age"] < LIMIT and not MOVE.search(context):
            notes.append("Previous location: " + state["scene"])
    if notes:
        prefix = "; ".join(notes) + "\n"
        if len((prefix + context + turn["target"]).encode()) <= 4096:
            return dict(turn, context=prefix + context)
    return turn


class BookMemory:
    """Ordered checkpoints. Use one opaque book key per edition and cast."""

    def __init__(self, path):
        path = Path(path)
        if path.is_symlink():
            raise ValueError("use a private database path")
        fd = os.open(path, os.O_CREAT | os.O_RDWR, 0o600)
        os.close(fd)
        self.db = sqlite3.connect(path)
        self.db.execute(
            "CREATE TABLE IF NOT EXISTS continuity(book TEXT PRIMARY KEY, seq INTEGER, cast_hash TEXT, fingerprint TEXT, state TEXT, result TEXT)"
        )

    def __enter__(self):
        return self

    def __exit__(self, *args):
        self.db.close()

    def forget(self, book):
        with self.db:
            self.db.execute("DELETE FROM continuity WHERE book=?", (book,))

    def correct(self, book, seq, names, *, speaker=None, scene=None, contextual=False):
        """Correct the latest checkpoint before proceeding. A scene correction does not insert a pause."""
        names = tuple(names)
        if speaker is None and scene is None:
            raise ValueError("nothing to correct")
        if speaker is not None and speaker not in (*names, UNKNOWN):
            raise ValueError("unknown role")
        if scene is not None and scene not in (*PLACES, UNKNOWN):
            raise ValueError("unknown location")
        key = hashlib.sha256(json.dumps([names, contextual], sort_keys=True).encode()).hexdigest()
        with self.db:
            self.db.execute("BEGIN IMMEDIATE")
            row = self.db.execute(
                "SELECT state,result FROM continuity WHERE book=? AND seq=? AND cast_hash=?", (book, seq, key)
            ).fetchone()
            if row is None:
                raise ValueError("missing or stale checkpoint")
            state, result = map(json.loads, row)
            for field, value in (("speaker", speaker), ("scene", scene)):
                if value is not None:
                    state[field] = result[field] = value
                    result[field + "_source"] = "review"
            if scene is not None:
                state["age"] = 0
                result["changed"] = False
            self.db.execute(
                "UPDATE continuity SET state=?,result=? WHERE book=?", (json.dumps(state), json.dumps(result), book)
            )
        return Suggestion(**result)

    def advance(self, book, seq, names, turn, predict, *, contextual=False):
        names = tuple(names)
        if not isinstance(book, str) or not book.strip() or type(seq) is not int or seq < 1:
            raise ValueError("invalid book or sequence")
        if (
            len(names) < 2
            or len(set(names)) != len(names)
            or any(not isinstance(n, str) or not n.strip() or n in (UNKNOWN, "narrator") for n in names)
        ):
            raise ValueError("invalid cast")
        chapter = turn["chapter"]
        if type(chapter) is not int or chapter < 1 or not isinstance(turn["context"], str) or not turn["target"].strip():
            raise ValueError("invalid turn")
        clean = {k: turn[k] for k in ("chapter", "context", "target")}

        def digest(value):
            return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()

        key = digest([names, contextual])
        fingerprint = digest(clean)

        def lookup():
            return self.db.execute(
                "SELECT seq,cast_hash,fingerprint,state,result FROM continuity WHERE book=?", (book,)
            ).fetchone()

        row = lookup()
        if row and row[1] != key:
            raise ValueError("cast changed")
        if row and row[0] == seq and row[2] == fingerprint:
            return Suggestion(**json.loads(row[4]))
        state = json.loads(row[3]) if row else {}
        if seq != (row[0] + 1 if row else 1) or chapter < state.get("chapter", 1):
            raise ValueError("out-of-order or changed turn")
        model_input = with_history(clean, state) if contextual else clean
        candidates = names
        if len(names) > 4:
            # Keep the full identity table, but reserve d1's fifth slot for abstention.
            mentioned = [n for n in names if n in clean["context"]]
            mentioned.extend(
                n for alias, n in state.get("aliases", {}).items() if alias in clean["context"] and n in names
            )
            if state.get("chapter") == chapter and state.get("speaker") in names:
                mentioned.append(state["speaker"])
            candidates = tuple(dict.fromkeys([*mentioned, *names]))[:4]
        evidence = predict(model_input, candidates)
        if evidence["speaker"][0] not in (*candidates, UNKNOWN):
            raise ValueError("invalid speaker candidate")
        suggestion, state = decide(clean, names, evidence, state)
        with self.db:
            self.db.execute("BEGIN IMMEDIATE")
            if lookup() != row:
                raise ValueError("checkpoint changed during prediction")
            self.db.execute(
                "INSERT OR REPLACE INTO continuity VALUES(?,?,?,?,?,?)",
                (book, seq, key, fingerprint, json.dumps(state), json.dumps(vars(suggestion))),
            )
        return suggestion
