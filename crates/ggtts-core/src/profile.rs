//! The protocol profile: every number the story path reads, declared by an engine.
//!
//! The core holds the rules (how to chunk, judge, trim, join and level) and no protocol number. The numbers that
//! tune those rules for one architecture (the chunk ceilings, the pause table, the judge bars, the level target)
//! live in a [`Profile`] that the engine declares through [`Engine::profile`](crate::engine::Engine::profile).
//! A profile is named `{protocol}/{family}`, for example `story-v1/qwen3-tts`. Changing a number in a published
//! profile is a new protocol version, with a changed set of pipeline cases.
//!
//! The fields are public and the type is `Copy`, so a test can derive a profile from another with struct update
//! syntax, for example a planted ceiling: `Profile { story_ceiling: 44, ..base }`.

/// The numbers of one protocol for one architecture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Profile {
    /// The profile's name, `{protocol}/{family}`, for provenance.
    pub name: &'static str,
    /// The protocol version these numbers belong to, for example `story-v1`.
    pub protocol: &'static str,

    // ── chunking (render spec sections 1 and 2) ──
    /// The story path's chunk ceiling, in code points.
    pub story_ceiling: usize,
    /// The passage path's ceiling. Not a mode: a caller passes it explicitly.
    pub passage_ceiling: usize,
    /// Historical profile minimum; retained for compatibility, but no longer drops short text.
    pub min_chunk_chars: usize,
    /// The clause marks the chunker splits on.
    pub split_marks: &'static [char],
    /// The joiner inserted when two clauses merge and the first carries no mark.
    pub unmarked_joiner: char,
    /// Every sentence end closes its chunk: a clause whose marks include one of
    /// [`sentence_end_marks`](Self::sentence_end_marks) never merges with the clause after it, whatever the ceiling.
    /// `render.split_at_sentence_end` overrides it per render.
    pub split_at_sentence_end: bool,
    /// The split marks that end a sentence, for [`split_at_sentence_end`](Self::split_at_sentence_end). Each is also
    /// one of [`split_marks`](Self::split_marks); a mark that is not (an ASCII `.`, as in `3.5`) never splits.
    pub sentence_end_marks: &'static [char],
    /// A story's first chunk closes at the last clause mark within this many code points, so the first piece is
    /// short and the first audio comes early; the rest of the paragraph is chunked at the story ceiling. 0 (or a value
    /// not under the ceiling) leaves the first chunk to the ceiling. A first clause longer than this is read whole, as
    /// without it. `render.first_chunk_ceiling` overrides it per render.
    pub first_chunk_ceiling: usize,
    /// The rows a batched pass draws together, when the engine that loaded this profile draws a read in batches
    /// (`render.scheduler` `auto` under a device profile that batches, #885); 0 or 1 leaves the plan to the ceilings
    /// above. Set, a whole read is planned for the batch (#971): each paragraph is chunked at the read's length over
    /// this many rows, never above [`story_ceiling`](Self::story_ceiling), never below its own longest clause (so no
    /// clause is hard-cut that the story ceiling would keep whole) nor [`BALANCE_FLOOR`](crate::planning::BALANCE_FLOOR),
    /// and the first paragraph opens at [`balance_opening`](Self::balance_opening). So a short read is several chunks
    /// one pass draws together instead of one chunk drawn alone, which one row of generation cannot draw in real time on
    /// a phone. Not a protocol number: the engine sets it from its load, and `render.chunk_ceiling` turns it off.
    pub balance_rows: usize,
    /// The first chunk's ceiling under [`balance_rows`](Self::balance_rows), as
    /// [`first_chunk_ceiling`](Self::first_chunk_ceiling) means it, used when that is 0.
    pub balance_opening: usize,
    /// How fast the engine that loaded this profile generates on its device, for planning a read someone hears as it
    /// is made (#672, [`crate::planning::playback_plan`]). Known, with [`balance_rows`](Self::balance_rows) set, a live
    /// read is planned so the audio already queued covers the predicted wait for the next piece, at real clause marks
    /// only; [`StreamRate::UNKNOWN`](crate::planning::StreamRate::UNKNOWN) leaves every read to the balanced plan. Not a
    /// protocol number: the engine sets it from its load, and `Options::chunk_profile` clears it for a read nobody hears
    /// live (a file, a book export).
    pub stream_rate: crate::planning::StreamRate,

    // ── redraw, trim and judge (sections 4 to 6) ──
    /// Redraws of a chunk the judge rejects, by default.
    pub redraw: u32,
    /// The verdicts [`redraw`](Self::redraw) redraws, by default; `None` redraws every rejection. A draw whose verdict
    /// is not listed is kept, as a first draw with no redraws left is. A render that sets `render.redraw` itself
    /// redraws every rejection.
    pub redraw_on: Option<&'static [crate::audio::Verdict]>,
    /// Silence kept at each edge of a chunk after trimming, in seconds.
    pub edge_s: f64,
    /// A frame is loud when its RMS is less than this many dB below the loudest frame's, strictly.
    pub top_db: f64,
    /// Above this many seconds of speech per character, a draw is a runaway (strict).
    pub runaway_spc: f64,
    /// Below this many seconds of speech per character, a draw is near-silent (strict).
    pub silent_spc: f64,
    /// An absolute floor for the silent verdict, or `None` to judge silence by the speech span alone. The span is
    /// measured against the draw's own loudest frame, so a draw that is quiet from end to end reads as speech
    /// throughout; this floor catches it.
    pub silence_floor: Option<crate::audio::SilenceFloor>,

    // ── joins (section 7) ──
    /// The pause after a chunk, by the mark that ended it, in seconds.
    pub pauses: &'static [(&'static str, f64)],
    /// The pause after a chunk whose mark is not in [`pauses`](Self::pauses), or that has none, in seconds.
    pub default_pause_s: f64,
    /// Extra pause after a paragraph's last chunk, in seconds.
    pub para_extra_s: f64,
    /// The most a live read may hold at a clause mark that ends a chunk, on top of its pause, in seconds (#1003): the
    /// live plan spends silence it cannot avoid there rather than as a gap mid-read. 0 holds nothing.
    pub hold_clause_s: f64,
    /// As [`hold_clause_s`](Self::hold_clause_s), at a sentence end ([`sentence_end_marks`](Self::sentence_end_marks))
    /// or a paragraph end.
    pub hold_sentence_s: f64,
    /// What a live read is planned for, in order (#1003): the longest gap mid-read it may leave, the latest first audio,
    /// and the RTF tie ([`Objectives`](crate::planning::Objectives)). Every voice declares
    /// [`Objectives::DEFAULT`](crate::planning::Objectives::DEFAULT); they act only on a live plan, which runs only for
    /// a voice that batches with a declared [`stream_rate`](Self::stream_rate).
    pub objectives: crate::planning::Objectives,

    // ── level ──
    /// The read's loudness target: RMS over the samples above [`level_floor`](Self::level_floor), in dBFS.
    pub target_rms_db: f64,
    /// Samples at or below this magnitude are not measured by the level step.
    pub level_floor: f32,
    /// The level step clips to this magnitude.
    pub clip: f64,
}

impl Profile {
    /// Use the first recognized punctuation in a retained multi-mark suffix;
    /// unknown suffixes use the default pause.
    pub fn pause_s(&self, punct: &str) -> f64 {
        if let Some((_, seconds)) = self.pauses.iter().find(|(mark, _)| *mark == punct) {
            return *seconds;
        }
        for ch in punct.chars() {
            if let Some((_, seconds)) = self.pauses.iter().find(|(mark, _)| {
                let mut chars = mark.chars();
                chars.next() == Some(ch) && chars.next().is_none()
            }) {
                return *seconds;
            }
        }
        // An ASCII mark pauses like the full-width one it stands for.
        for ch in punct.chars().filter_map(crate::text::full_width) {
            if let Some((_, seconds)) = self.pauses.iter().find(|(mark, _)| mark.chars().eq([ch])) {
                return *seconds;
            }
        }
        self.default_pause_s
    }
}
