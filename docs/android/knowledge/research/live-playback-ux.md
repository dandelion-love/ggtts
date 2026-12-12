---
type: Research Finding
title: What a listener minds in a live read, and the defaults the live plan takes from it
description: Studies of streamed video and of conversation agree that a stop mid-play costs more than a slow start, and that a start costs more the longer it runs. The live plan's objective order (no long silence, then RTF, then first audio) and its defaults (0.8 s, 10 s, 5%) rest on that evidence, borrowed from video and conversation, none of it about Cantonese read-aloud speech; the defaults are provisional until a listening test on the device.
tags: [android, planning, playback, ux]
status: draft
generated: { by: claude-code/opus-5.5, at: 2026-12-12T00:00:00-08:00 }
stale_after: 2027-06-12T00:00:00-07:00
sources:
  - { id: hossfeld, resource: "https://researchr.org/publication/HossfeldESFML12", title: "Hoßfeld, Egger, Schatz, Fiedler, Masuch, Lorentzen: Initial delay vs. interruptions: Between the devil and the deep blue sea (QoMEX 2012)" }
  - { id: krishnan, resource: "https://groups.cs.umass.edu/ramesh/wp-content/uploads/sites/3/2019/12/Video-stream-quality-impacts-viewer-behavior-inferring-causality-using-quasi-experimental-designs.pdf", title: "Krishnan, Sitaraman: Video stream quality impacts viewer behavior (IMC 2012; IEEE/ACM ToN 2013)" }
  - { id: campione, resource: "https://mail.sprosig.org/sp2002/pdf/campione-veronis.pdf", title: "Campione, Véronis: A Large-Scale Multilingual Study of Silent Pause Duration (Speech Prosody 2002)" }
---
# The objective order

A live read, heard as it is made, can fail a listener in three ways: it stops mid-read, it renders slowly (a high RTF,
which on a phone is also heat and battery), or it starts late. The live plan ([cost model](cost-model.md)) is chosen in
that order of harm (`ggtts_core::planning::choose_playback`, `Objectives`):

1. **No long silence mid-read.** Only plans whose longest gap is at most `render.max_gap_s`, at the predicted rate and
   with steps 1.4 times as long, stay. Holds at clause and sentence marks within their caps are not gaps.
2. **The start ceiling.** Plans predicted to start after `render.max_first_audio_s` are dropped, unless that drops
   them all, when the earliest is taken.
3. **The lowest RTF**, plans within `render.rtf_tie` of the lowest counting as a tie.
4. **The earliest first audio** among those.

This is a lexicographic order, not a weighted sum: no amount of earlier start or lower RTF buys a long gap back. The
ceiling exists so that step 3 cannot push the start out without bound.

# The evidence

**Interruptions cost more than a slow start** ([hossfeld]). A crowdsourced study of streamed video found users far
more sensitive to interruptions than to initial delay, and concluded that a service should buffer longer at the start
rather than risk a stall. Only the abstract was read. This is the basis for putting gaps first and for the start hold,
which moves unavoidable silence before first audio.

**A slow start still loses listeners, and short content tolerates it least** ([krishnan]). Over a very large sample of
real video views, abandonment began after about 2 s of startup delay and rose about 5.8% for each further second.
Whether that 5.8% is relative or in percentage points is not verified here: the paper was not checked on that point. Viewers of short videos were the least patient. A rebuffer taking 1% of a video's duration cut viewing by about
5%. This is why first audio stays an objective and why it carries a ceiling. The ceiling is higher than 2 s because a
1.7B model on a phone cannot start a gap-free read sooner than about 3 to 5 s (see the table in the [cost model](cost-model.md)).

**A pause inside speech has a normal length** ([campione]). Silent pauses in read and spontaneous speech, in five
languages, fell into three groups: brief, medium and long. Two details are not verified here: the count of pauses,
quoted as about 6,000, and the cutoffs between the groups, which were not retrieved from the paper. A pause
at a comma or a full stop within the range a reader uses is not heard as a stop, which is why holds at marks, within
caps of 0.4 s at a clause and 0.8 s at a sentence on top of the usual pause, do not count as silence.

**Not verified here, recorded as such.** Two figures are often quoted and were not traced to their sources for this
note:
- Nielsen's 10 s limit for keeping a user's attention on a wait.
- Jefferson's "standard maximum" of about 1 s of silence in conversation.

They agree with the defaults below. They are not part of the evidence for them.

# The defaults

| Setting | Default | Why |
|---|---|---|
| `render.max_gap_s` | 0.8 s | A sentence's hold cap. A gap no longer than the longest hold a reader would make at a full stop is treated as a pause, not a stop. |
| Hold caps | 0.4 s at a clause mark, 0.8 s at a sentence end | Unchanged from the holds that shipped with the live plan. |
| `render.max_first_audio_s` | 10 s | Above the 2 s where abandonment begins in video, which a phone cannot meet gap-free; at the attention limit often quoted (not verified). On the 32 reads of the ladder and the size fixture, 8 s changed 7 reads of 60 to 240 characters: they started 0.9 to 3.3 s earlier for an RTF 0.03 to 0.49 higher. 12 s changed two 150-character reads: they started 3.1 to 3.9 s later, past 10 s, for an RTF 0.04 to 0.06 lower. |
| `render.rtf_tie` | 5% | The resolution of the prediction, not the phone's noise; see below. |

## Why the tie is 5% and not the phone's spread

The tie is kept at 5%, and it is justified by the cost model rather than by the phone. The phone's run-to-run spread is
larger, about 15%: one 25-character text read cold three times gave RTF 0.73, 0.77 and 0.84, and 0.84 / 0.73 is 1.15.
So a predicted RTF difference under 15% may not show on a given read. The tie is instead the resolution of the
prediction: on 24 held-out texts the [cost model](cost-model.md) predicts each text's frames 4.5% off on average, so
plans within 5% of each other are ones the model cannot rank.

It is not raised to the phone's 15% because RTF is ranked before first audio, and a wider tie hands the choice to
first audio more often. Re-planned with a 15% tie, the 32 reads of the ladder and the size fixture change as follows:

| Start ceiling | Reads that change | First audio | Predicted RTF |
|---|---|---|---|
| 8 s | 3 (20, 30 and 60 characters) | 0.2 to 2.2 s earlier | 0.07 to 0.10 higher |
| 10 s | 4 (20, 30, 60 and 240 characters) | 0.2 to 4.3 s earlier | 0.03 to 0.14 higher |
| 12 s | 6 (20, 30, 60, two of 150, 240 characters) | 0.2 to 4.3 s earlier | 0.03 to 0.14 higher |

No change opens a gap. The 15% figure comes from one text over three runs, so a listening test on the device, together
with more cold runs, is what should set the tie.

# Limits

- **Borrowed evidence.** Every study above is about streamed video or conversation. None is about read-aloud speech,
  and none is about Cantonese. Read-aloud listening may tolerate a slow start better or worse than video, and a
  Cantonese listener's sense of a normal pause may differ from the five languages measured.
- **Provisional defaults.** The defaults are a reasoned starting point. They hold until a listening test on the device
  measures where a pause starts to sound like a stop, and how long a start a listener accepts for each length of text.
