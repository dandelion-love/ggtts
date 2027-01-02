"""Explicit, engine-independent audiobook direction for complete lines or paragraphs."""

from __future__ import annotations

from dataclasses import dataclass
from html import escape
from typing import Iterable, Mapping, Optional, Tuple

from ggtts import Audio, TTS


@dataclass(frozen=True)
class Cue:
    """A complete passage. The display text stays unchanged when a reading is supplied."""

    text: str
    role: str = "narrator"
    reading: Optional[str] = None
    pause_before_ms: int = 0


@dataclass(frozen=True)
class Span:
    """Half-open sample offsets of a rendered cue, excluding any additional padding."""

    cue: Cue
    start: int
    end: int


@dataclass(frozen=True)
class Chapter:
    audio: Audio
    spans: Tuple[Span, ...]

    def webvtt(self) -> str:
        """A UTF-8 WebVTT sidecar for the original text, timed against this audio."""

        def stamp(ms):
            minutes, ms = divmod(ms, 60000)
            hours, minutes = divmod(minutes, 60)
            seconds, ms = divmod(ms, 1000)
            return f"{hours:02d}:{minutes:02d}:{seconds:02d}.{ms:03d}"

        rate = self.audio.sample_rate
        lines = ["WEBVTT", ""]
        for span in self.spans:
            start = span.start * 1000 // rate
            end = max(start + 1, span.end * 1000 // rate)
            lines.append(f"{stamp(start)} --> {stamp(end)}")
            lines.extend(escape(line, quote=False) for line in span.cue.text.splitlines() if line.strip())
            lines.append("")
        return "\n".join(lines) + "\n"


def _zeros(samples, reverse=False):
    # Count exact silence only. Never trim low-level consonants or breaths.
    for i, sample in enumerate(reversed(samples) if reverse else samples):
        if sample != 0:
            return i
    return len(samples)


def render_chapter(cues: Iterable[Cue], cast: Mapping[str, TTS], *, seed: Optional[int] = None) -> Chapter:
    """Render one chapter with caller-owned engines, preserving their audio and order.

    A pause requests a minimum gap in milliseconds, including existing exact digital
    silence on both sides. Each engine must return the same mono sample rate.
    The optional seed is forwarded as the same story salt for each passage.
    """
    plan = []
    for i, cue in enumerate(cues):
        if not isinstance(cue, Cue):
            raise TypeError(f"cue {i}: expected Cue")
        if not isinstance(cue.role, str) or not cue.role.strip() or cue.role not in cast:
            raise ValueError(f"cue {i}: unknown cast role")
        if type(cue.pause_before_ms) is not int or not 0 <= cue.pause_before_ms <= 60000:
            raise ValueError(f"cue {i}: pause_before_ms must be an integer from 0 to 60000")
        spoken = cue.text if cue.reading is None else cue.reading
        for value in (cue.text, spoken):
            if not isinstance(value, str) or not value.strip() or "\0" in value:
                raise ValueError(f"cue {i}: empty or invalid text")
        plan.append((cue, cast[cue.role], spoken))
    if not plan:
        raise ValueError("empty chapter")

    pcm = bytearray()
    spans = []
    previous_tail = 0
    rate = None
    for i, (cue, engine, spoken) in enumerate(plan):
        audio = engine.render(spoken, seed=seed)
        if not len(audio) or len(audio.pcm) % 4 or audio.sample_rate <= 0:
            raise ValueError(f"cue {i}: invalid audio")
        if rate is None:
            rate = audio.sample_rate
        elif audio.sample_rate != rate:
            raise ValueError(f"cue {i}: cast sample rates differ")
        samples = memoryview(audio.pcm).cast("f")
        requested = (cue.pause_before_ms * rate + 999) // 1000
        extra = max(0, requested - previous_tail - _zeros(samples)) if requested else 0
        pcm.extend(bytes(4 * extra))
        start = len(pcm) // 4
        pcm.extend(audio.pcm)
        spans.append(Span(cue, start, len(pcm) // 4))
        previous_tail = _zeros(samples, reverse=True)
    return Chapter(Audio(pcm, rate), tuple(spans))
