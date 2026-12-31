# v1.1.3 release page

The text of the GitHub release page, which holds corrections and measurements that the changelog does not. It was copied here on 31 December 2026, before superseded releases were removed, so its download links may no longer work.

---

The reader's play area can shrink to one row, and it stays that way across reads and restarts until you expand it. The row and focus mode share one compact player: play and pause, back 10 s, forward 10 s, a position you can drag, and the time. Moving between the row, the full play area and focus mode does not interrupt playback. Stop, progress, an unsaved read and an error stay in view, and the text takes the room the play area frees. The Restart button is gone: drag the position to 0:00 instead. Quick skips add up, and Play at the very end starts again from 0:00.

With the play area shrunk to one row, back 10 s, forward 10 s and dragging also work while a read is still being made, within the part already made ([#1397](https://github.com/dandelion-love/ggtts/issues/1397)). The full play area and focus mode show them once the read is finished. Forward stops at the newest audio, the position bar shows how much is ready, and the highlighted sentence follows the move. A screen reader names the ready range. These controls are off with adaptive buffering or a playback prebuffer on. If playback itself fails after such a move while audio is still being made, the read ends and has to be started again.

On Android, pausing a read while it is still being made no longer ends it. Before, the read failed after about 30 seconds ([#1407](https://github.com/dandelion-love/ggtts/issues/1407)), or sometimes at once, when 20 s of audio was queued ([#1415](https://github.com/dandelion-love/ggtts/issues/1415)). A paused read now waits until you resume or stop it, the app leaves the screen (the screen turning off counts), or another app takes the audio. With adaptive buffering on, a long pause can still end a read once all its audio is made. When a call or another app's audio ends a read just after its last piece, the reader now gives the cause.

After a read is made, dragging the position straight after Pause is no longer ignored. If playback gets stuck near the end of a live read, after all its audio is made, the read now ends with an error after 60 seconds instead of 30, and its audio is not kept ([#1418](https://github.com/dandelion-love/ggtts/issues/1418)). If you had moved within the read, it ends after 30 seconds, and the audio is kept for you to save. With adaptive buffering or a playback prebuffer on, the limit has not changed.

VoxCPM2 and VoxCPM 1.5 redraw a chunk that comes out silent, up to twice at new seeds, instead of keeping it ([#1399](https://github.com/dandelion-love/ggtts/issues/1399)). This covers stories, books and every chunk of a live read that is rendered ahead of playback. A chunk heard as it is generated, such as the first under `render.stream_unit` `frame`, is drawn once. A runaway chunk, one far too long for its text, is still kept, and a render that sets `render.redraw` (`--redraw`) itself still redraws every rejection. In a live read forced to the batched scheduler (`--scheduler batched`), a silent chunk that comes after the narrator is set is redrawn only after the rest of the read has been generated, and every chunk after it waits with it.

VoxCPM's silence check now finds a chunk that is quiet from end to end. A chunk is now also silent when it has under 0.01 s a character louder than -60 dBFS, before the read is levelled. Other engines are checked as before. With VoxCPM2 and no chosen voice, a silent chunk no longer sets the narrator; the next spoken chunk of at least 1 s does.

A chunk that is still silent when it is kept is reported as not spoken, for every engine. `ggtts-render` warns with the chunk's index, and its duration report gains `not_spoken` per chunk. The reader does not show them yet ([#1400](https://github.com/dandelion-love/ggtts/issues/1400)), and the C book render does not return them.

As with every update, a book begun with an earlier build renders again from the start when resumed. Finish an audiobook export before updating, or it starts over. Cancelling an export, or one that fails, no longer leaves its old status on screen ([#1402](https://github.com/dandelion-love/ggtts/issues/1402)).

Correction to the v1.0.7 notes: on Android, the spoken sentence in a book is highlighted without adaptive buffering.

- **Rust:** `Profile` gains `redraw_on`, the verdicts it redraws, and `silence_floor`, the -60 dBFS rule above. `RenderOptions` and `ggtts-book`'s `ChapterPlan` gain `redraw_on`, and `BoundaryStreamEvent::ChunkComplete` and `ggtts-book`'s `ChapterOutcome::Written` gain `not_spoken`. Code that builds or fully matches these must name the new fields. `ggtts_book::manifest::Draws::holds_at` takes a third argument, `redraw_on`. The report returned by `ggtts-book`'s render functions lists each chapter's `not_spoken` chunks with their text. The new silence rule does not stop a trace recorded before this release from replaying.

- **C ABI 22** sets flag 16 on a boundary stream's chunk completion when the chunk was not spoken. Ignore completion flags you do not know. The Flutter binding exposes this one as `PlannedAudioBoundary.notSpoken`; the binding before this release refuses flag 16, so update it with the library. See the [binding notes](https://github.com/dandelion-love/ggtts/blob/v1.1.3/docs/bindings/c.md).

### Measured speed

No speed work ships in this release and no speedup is claimed. On the Galaxy Z Fold3, Qwen3-TTS texts of 15, 20, 30 and 60 characters did not get under the limits set for them in the release check (real-time factors of 1.00 to 1.69), much as in v1.1.1. A VoxCPM chunk that comes out silent takes up to two more draws. See the attached `benchmark-waiver.md` for coverage and limitations.

**Correction to the speed text above.** It and `benchmark-waiver.md` describe a phone run on an earlier commit. On the released commit, on the same phone, 15, 20 and 25 characters missed their limits (median time to make the speech, as a multiple of its length: 1.49, 1.59 and 1.30). 30 and 60 characters met theirs (1.45 and 0.99), and so did 100, 150 and 240 (0.64, 0.73 and 0.67). All 14 functional checks passed on the phone, the fresh install among them. The full record is in #1426.

---

Built from d2cd4d290e318591c9e252886a4a96386ceb69fd. Each archive is named with the ggml commit it is pinned to and carries BUILDINFO.json. Verify one with: gh attestation verify <file> -R dandelion-love/ggtts



