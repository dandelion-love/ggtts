//! Text planning for a read, independent of generation and playback.
//!
//! A planner chooses ordered, text-bearing work; a scheduler later decides when
//! to execute it. `ParagraphPlanner` can be fed one paragraph at a time, but
//! existing render entry points still collect the complete plan before rendering.
//! Callers that consume it incrementally must retain global chunk identities and
//! the same seed and resume contract as a complete plan.

use crate::profile::Profile;
use crate::text::{chunk, first_chunks, is_strip_space, strip, validate_speech, PlannedChunk};

/// The shortest ceiling a balanced plan ([`Profile::balance_rows`], #971) chunks a paragraph at: a few characters
/// more than a clause of two or three words, so a short read is split at its clause marks and never into fragments.
pub const BALANCE_FLOOR: usize = 8;

/// The ceiling a balanced read aims every paragraph at (#971): the read's characters, whitespace aside, over the
/// profile's [`balance_rows`](Profile::balance_rows), so one batched pass holds the read. `None` when the profile does
/// not balance.
pub fn balance_target<'a>(profile: &Profile, paragraphs: impl IntoIterator<Item = &'a str>) -> Option<usize> {
    if profile.balance_rows < 2 {
        return None;
    }
    let total: usize = paragraphs
        .into_iter()
        .map(|p| p.chars().filter(|c| !is_strip_space(*c)).count())
        .sum();
    Some(total.div_ceil(profile.balance_rows))
}

/// The ceiling one paragraph is chunked at under a balanced plan aiming at `target`: `target`, raised to the
/// paragraph's longest clause and to [`BALANCE_FLOOR`], and never above `ceiling`. A clause is never hard-cut that
/// `ceiling` would have kept whole.
pub fn balanced_ceiling(profile: &Profile, text: &str, ceiling: usize, target: usize) -> usize {
    let longest = text
        .split(|c| profile.split_marks.contains(&c))
        .map(|clause| strip(clause).chars().count())
        .max()
        .unwrap_or(0);
    target.max(longest).max(BALANCE_FLOOR).min(ceiling)
}

/// One paragraph's chunks as `(text, mark)`: the text the engine reads, mark included, and the mark that ended it.
pub type Chunks = Vec<(String, String)>;

/// Incremental adapter for the existing story chunking rules. The first
/// paragraph's optional short-opening rule is applied exactly once.
#[derive(Debug, Clone)]
pub struct ParagraphPlanner {
    profile: Profile,
    ceiling: usize,
    next_paragraph: usize,
    /// The balanced plan's target ceiling ([`balance_target`]), when the whole read is known and the profile balances.
    balance: Option<usize>,
    /// The live read's plan ([`playback_plan`], #672), paragraph by paragraph, when the profile declares a
    /// [`StreamRate`]: each paragraph's text and its chunks as `(text, mark)`.
    playback: Option<Vec<(String, Chunks)>>,
}

impl ParagraphPlanner {
    /// Create a planner with the same profile and ceiling used by `text::plan`.
    /// As with `text::chunk`, planning valid text requires a positive ceiling.
    pub fn new(profile: Profile, ceiling: usize) -> Self {
        Self {
            profile,
            ceiling,
            next_paragraph: 0,
            balance: None,
            playback: None,
        }
    }

    /// A planner for a read whose paragraphs are all known, balanced for the batch when the profile asks
    /// ([`Profile::balance_rows`], #971): each paragraph's ceiling is [`balanced_ceiling`] toward the read's
    /// [`balance_target`], and the first paragraph opens at [`Profile::balance_opening`] unless the profile sets
    /// its own [`first_chunk_ceiling`](Profile::first_chunk_ceiling). A profile that does not balance plans as
    /// [`new`](Self::new).
    ///
    /// A profile that also declares a [`StreamRate`] (a read someone hears live, #672) plans each paragraph as
    /// [`playback_plan`] does instead, when the paragraph is the one given here and is planned at `ceiling`.
    pub fn for_read<'a>(profile: Profile, ceiling: usize, paragraphs: impl IntoIterator<Item = &'a str>) -> Self {
        let paragraphs: Vec<&str> = paragraphs.into_iter().collect();
        let balance = balance_target(&profile, paragraphs.iter().copied());
        let playback = match playback_plan(&profile, ceiling, &paragraphs) {
            Ok(Some(plan)) => Some(paragraphs.iter().map(|p| p.to_string()).zip(plan.paragraphs).collect()),
            // Text the chunker refuses is refused again, with its reason, when its paragraph is planned.
            _ => None,
        };
        let mut profile = profile;
        if balance.is_some() && profile.first_chunk_ceiling == 0 {
            profile.first_chunk_ceiling = profile.balance_opening;
        }
        Self {
            profile,
            ceiling,
            next_paragraph: 0,
            balance,
            playback,
        }
    }

    /// Plan one paragraph without retaining previous text. A rejected paragraph
    /// does not advance the paragraph index, so a caller may retry safely.
    pub fn plan_next(&mut self, text: &str) -> Result<Vec<PlannedChunk>, &'static str> {
        self.plan_at(text, self.ceiling, None)
    }

    /// Plan the next paragraph at a caller-selected ceiling. Selection is made
    /// before any of the paragraph is planned; already emitted chunks are never
    /// changed. Invalid input leaves the next paragraph identity untouched.
    pub fn plan_next_with_ceiling(&mut self, text: &str, ceiling: usize) -> Result<Vec<PlannedChunk>, &'static str> {
        if ceiling == 0 {
            return Err("the chunk ceiling must be at least 1");
        }
        self.plan_at(text, ceiling, None)
    }

    /// Prefer a shorter natural opening in this paragraph, without cutting a
    /// clause just to satisfy the opening ceiling. The remaining text uses the
    /// normal ceiling. Zero disables the optional short opening.
    pub fn plan_next_with_opening(
        &mut self,
        text: &str,
        ceiling: usize,
        opening_ceiling: usize,
    ) -> Result<Vec<PlannedChunk>, &'static str> {
        if ceiling == 0 {
            return Err("the chunk ceiling must be at least 1");
        }
        self.plan_at(text, ceiling, Some(opening_ceiling))
    }

    fn plan_at(
        &mut self,
        text: &str,
        ceiling: usize,
        opening: Option<usize>,
    ) -> Result<Vec<PlannedChunk>, &'static str> {
        let para = self.next_paragraph;
        if opening.is_none() && ceiling == self.ceiling {
            if let Some((planned, chunks)) = self.playback.as_ref().and_then(|p| p.get(para)) {
                if planned == text {
                    let n = chunks.len();
                    let result = chunks
                        .iter()
                        .enumerate()
                        .map(|(i, (text, punct))| PlannedChunk {
                            para,
                            text: text.clone(),
                            punct: punct.clone(),
                            last_in_para: i + 1 == n,
                        })
                        .collect();
                    self.next_paragraph += 1;
                    return Ok(result);
                }
            }
        }
        let ceiling = match (self.balance, opening) {
            (Some(target), None) => balanced_ceiling(&self.profile, text, ceiling, target),
            _ => ceiling,
        };
        let chunks = if let Some(opening) = opening {
            let mut profile = self.profile;
            profile.first_chunk_ceiling = opening;
            first_chunks(&profile, text, ceiling)?
        } else if para == 0 {
            first_chunks(&self.profile, text, ceiling)?
        } else {
            chunk(&self.profile, text, ceiling)?
        };
        let n = chunks.len();
        let result = chunks
            .into_iter()
            .enumerate()
            .map(|(i, (body, punct))| PlannedChunk {
                para,
                text: format!("{body}{punct}"),
                punct,
                last_in_para: i + 1 == n,
            })
            .collect();
        self.next_paragraph += 1;
        Ok(result)
    }
}

/// A borrowed, incremental source of non-empty paragraphs. Only the current
/// paragraph is chunked; callers may choose a new ceiling before requesting the
/// next one. A failed request does not consume its paragraph.
pub struct StoryPlanner<'a> {
    lines: std::str::Lines<'a>,
    planner: ParagraphPlanner,
}

impl<'a> StoryPlanner<'a> {
    pub fn new(profile: Profile, text: &'a str) -> Self {
        let paragraphs = text.lines().map(str::trim).filter(|line| !line.is_empty());
        Self {
            lines: text.lines(),
            planner: ParagraphPlanner::for_read(profile, profile.story_ceiling, paragraphs),
        }
    }

    /// Whether any nonempty paragraph remains, without planning it.
    pub fn has_more(&self) -> bool {
        self.lines.clone().any(|line| !line.trim().is_empty())
    }

    /// Plan a paragraph with a short natural opening chosen by the caller.
    pub fn next_paragraph_with_opening(
        &mut self,
        ceiling: usize,
        opening_ceiling: usize,
    ) -> Result<Option<Vec<PlannedChunk>>, &'static str> {
        let mut next = self.lines.clone();
        let Some(text) = next.by_ref().map(str::trim).find(|line| !line.is_empty()) else {
            return Ok(None);
        };
        let chunks = self.planner.plan_next_with_opening(text, ceiling, opening_ceiling)?;
        self.lines = next;
        Ok(Some(chunks))
    }

    /// Plan the next nonempty paragraph. `None` means end of input; errors
    /// leave both the paragraph and its index in place for a caller to retry.
    pub fn next_paragraph(&mut self, ceiling: usize) -> Result<Option<Vec<PlannedChunk>>, &'static str> {
        let mut next = self.lines.clone();
        let Some(text) = next.by_ref().map(str::trim).find(|line| !line.is_empty()) else {
            return Ok(None);
        };
        let chunks = self.planner.plan_next_with_ceiling(text, ceiling)?;
        self.lines = next;
        Ok(Some(chunks))
    }
}

/// Delivery goal. Offline generation never waits for playback reserve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanningMode {
    Playback,
    Offline,
}

/// A playback adapter's estimate of audio available before output catches up.
/// Both values use the same units; this is not a measurement of audible sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaybackReserve {
    pub available: usize,
    pub target: usize,
}

/// Work to plan next. A short opening is a preference for a natural boundary,
/// never permission to cut an otherwise intact clause at that ceiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanningChoice {
    pub ceiling: usize,
    pub opening_ceiling: Option<usize>,
}

/// Frontend-independent decision based on a playback adapter's reserve.
/// The caller supplies ceilings rather than the policy assuming model or
/// language-specific character counts. Unknown feedback after startup keeps
/// the normal context; it is not treated as an empty buffer.
#[derive(Debug, Clone, Copy)]
pub struct AdaptivePlanning {
    ceiling: usize,
    opening_ceiling: usize,
}

impl AdaptivePlanning {
    /// A natural-boundary preference scaled to the configured model ceiling.
    pub fn default_for(ceiling: usize) -> Result<Self, &'static str> {
        if ceiling == 0 {
            return Err("regular ceiling must be positive");
        }
        Ok(Self {
            ceiling,
            opening_ceiling: ceiling.div_ceil(4).min(ceiling - 1),
        })
    }

    pub fn new(ceiling: usize, opening_ceiling: usize) -> Result<Self, &'static str> {
        if ceiling == 0 || opening_ceiling == 0 || opening_ceiling >= ceiling {
            return Err("opening ceiling must be positive and below the regular ceiling");
        }
        Ok(Self {
            ceiling,
            opening_ceiling,
        })
    }

    pub fn choose(&self, mode: PlanningMode, first: bool, reserve: Option<PlaybackReserve>) -> PlanningChoice {
        let low = reserve.is_some_and(|r| r.target > 0 && r.available < r.target);
        let short = mode == PlanningMode::Playback && (first || low);
        PlanningChoice {
            ceiling: self.ceiling,
            opening_ceiling: (short && self.opening_ceiling > 0).then_some(self.opening_ceiling),
        }
    }
}

/// One playback planning session. Until the output adapter has bound and
/// reported its first reserve, every admission remains part of startup.
/// After feedback has appeared, a later unavailable snapshot is unknown,
/// rather than evidence that playback has started over or run empty. A zero
/// target is not a usable reserve observation and is treated as unknown.
#[derive(Debug, Clone, Copy)]
pub struct AdaptivePlanningSession {
    policy: AdaptivePlanning,
    feedback_seen: bool,
}

impl AdaptivePlanningSession {
    pub fn new(policy: AdaptivePlanning) -> Self {
        Self {
            policy,
            feedback_seen: false,
        }
    }

    pub fn choose(&mut self, mode: PlanningMode, reserve: Option<PlaybackReserve>) -> PlanningChoice {
        let reserve = reserve.filter(|value| value.target > 0);
        if mode == PlanningMode::Playback && reserve.is_some() {
            self.feedback_seen = true;
        }
        self.policy.choose(mode, !self.feedback_seen, reserve)
    }
}

// ── live reads (#672) ──────────────────────────────────────────────────────────────────────────────────────────────

/// The cost model of a batching engine on its device (#672): what a read costs to generate and how much audio it
/// plays, so a read someone hears as it is made can be planned against it. `docs/android/knowledge/research/cost-model.md`
/// derives it and fits it to measurements.
///
/// * **Frames.** A chunk of `c` spoken characters generates [`frames`](Self::frames)`(c)` =
///   [`edge_frames`](Self::edge_frames) + [`frames_per_char`](Self::frames_per_char) · `c` frames. The edge frames are
///   the silence the model writes at the chunk's ends, which the trim removes; the rest is speech.
/// * **Audio.** The piece plays [`audio_s`](Self::audio_s)`(c)` = `frames_per_char · c · frame_s` +
///   [`kept_edge_s`](Self::kept_edge_s), plus the pause the join puts after it.
/// * **Steps.** One row steps every [`solo_step_s`](Self::solo_step_s). A batched pass with `w` ≥ 2 rows live steps
///   every [`pass_step_s`](Self::pass_step_s) + `w` · [`row_step_s`](Self::row_step_s) ([`step_s`](Self::step_s)),
///   every live row making one frame. Each chunk also costs [`chunk_s`](Self::chunk_s) once (its prefill).
///
/// So the RTF of a read is about `step_s(w) / (w · frame_s)` × `frames generated / frames played` + the chunk costs.
/// The per-step terms help every text; the edge frames, the chunk cost and the batch fill `w` depend on the plan.
/// The numbers are a device's measurement, carried by the engine's profile; a plan is derived from them, so a faster
/// device gets a different plan. It is a prediction for planning, not a measurement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamRate {
    /// Frames of edge silence every chunk generates whatever its length, removed by the trim.
    pub edge_frames: f64,
    /// Frames of speech per spoken character.
    pub frames_per_char: f64,
    /// Seconds of audio in one frame.
    pub frame_s: f64,
    /// Seconds of edge audio a piece keeps after the trim.
    pub kept_edge_s: f64,
    /// Seconds each chunk costs once, whatever its length (its prefill).
    pub chunk_s: f64,
    /// Seconds per generation step of a chunk drawn alone.
    pub solo_step_s: f64,
    /// Seconds per step of a batched pass, before its live rows.
    pub pass_step_s: f64,
    /// Seconds each live row adds to a batched step.
    pub row_step_s: f64,
}

impl StreamRate {
    /// No rate: every read keeps the plan a read nobody hears live gets.
    pub const UNKNOWN: StreamRate = StreamRate {
        edge_frames: 0.0,
        frames_per_char: 0.0,
        frame_s: 0.0,
        kept_edge_s: 0.0,
        chunk_s: 0.0,
        solo_step_s: 0.0,
        pass_step_s: 0.0,
        row_step_s: 0.0,
    };

    /// Whether the model is usable: frames per character, frame length and both step times positive, the rest finite
    /// and not negative.
    pub fn is_known(&self) -> bool {
        let positive = |v: f64| v.is_finite() && v > 0.0;
        let some = |v: f64| v.is_finite() && v >= 0.0;
        some(self.edge_frames)
            && positive(self.frames_per_char)
            && positive(self.frame_s)
            && some(self.kept_edge_s)
            && some(self.chunk_s)
            && positive(self.solo_step_s)
            && positive(self.pass_step_s)
            && some(self.row_step_s)
    }

    /// The frames a chunk of `chars` spoken characters generates, edge silence included.
    pub fn frames(&self, chars: usize) -> f64 {
        self.edge_frames + self.frames_per_char * chars as f64
    }

    /// The seconds of audio a chunk of `chars` spoken characters plays after the trim, before any pause.
    pub fn audio_s(&self, chars: usize) -> f64 {
        self.frames_per_char * chars as f64 * self.frame_s + self.kept_edge_s
    }

    /// Seconds per step with `width` of a graph's `rows` rows live: [`solo_step_s`](Self::solo_step_s) on a graph of
    /// one row, else [`pass_step_s`](Self::pass_step_s) + `width` · [`row_step_s`](Self::row_step_s). A padded graph
    /// steps every row, so one live row on a graph of four still costs a pass, not one row's step.
    pub fn step_s(&self, width: usize, rows: usize) -> f64 {
        if rows <= 1 {
            return self.solo_step_s;
        }
        self.pass_step_s + self.row_step_s * width.clamp(1, rows) as f64
    }
}

/// One planned piece, as the playback prediction sees it: its spoken characters and the pause the join puts after it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    /// Spoken characters ([`spoken_chars`]).
    pub chars: usize,
    /// The pause after it in the read, in seconds: the mark's pause, and a paragraph's extra at its end.
    pub pause_s: f64,
}

impl Piece {
    /// The piece a chunk of `text`, ending at `punct`, makes in a read by `profile`.
    pub fn of(profile: &Profile, text: &str, punct: &str, last_in_para: bool) -> Piece {
        let extra = if last_in_para { profile.para_extra_s } else { 0.0 };
        Piece {
            chars: spoken_chars(profile, text),
            pause_s: profile.pause_s(punct) + extra,
        }
    }

    /// Every chunk of a plan as a piece, in order.
    pub fn of_plan(profile: &Profile, chunks: &[PlannedChunk]) -> Vec<Piece> {
        chunks
            .iter()
            .map(|c| Piece::of(profile, &c.text, &c.punct, c.last_in_para))
            .collect()
    }

    fn audio_s(&self, rate: &StreamRate) -> f64 {
        rate.audio_s(self.chars) + self.pause_s
    }
}

/// The characters of `text` that are spoken: neither whitespace nor one of the profile's clause marks.
pub fn spoken_chars(profile: &Profile, text: &str) -> usize {
    text.chars()
        .filter(|c| !is_strip_space(*c) && !profile.split_marks.contains(c))
        .count()
}

/// How many seconds of waiting before first audio one second of silence after it is worth, when plans are compared
/// ([`PlaybackPrediction::wait_s`]). A listener minds a stop mid-read more than a wait before it starts, so silence
/// counts several times over; but a plan that starts a minute late is not better for avoiding half a second of silence.
pub const GAP_WEIGHT: f64 = 4.0;

/// When each piece of a batched read reaches the output and plays, as predicted from a [`StreamRate`] (#672).
///
/// The model is the batched scheduler's, with refilling rows: the first [`alone`](Self::alone) chunks drawn alone, one
/// after another, then every later chunk, in plan order, in the first row to come free, the pass stepping
/// at [`StreamRate::step_s`] for the rows live. A piece reaches the output when its chunk and every chunk before it are
/// drawn, and plays, with the pause after it, when it has arrived and the piece before it has ended. Decode time is left
/// out.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackPrediction {
    /// How many of the plan's first chunks are drawn alone, one after another, before the batched pass: 0 when the
    /// opener is drawn in the first pass.
    pub alone: usize,
    /// Seconds from the start of the read to each piece reaching the output, in plan order.
    pub ready_s: Vec<f64>,
    /// Seconds from the start of the read to each piece starting to play.
    pub start_s: Vec<f64>,
    /// Silence before each piece after the first: how long the listener waits once audio has started.
    pub gap_s: Vec<f64>,
    /// Each piece's predicted length in seconds, the pause after it included.
    pub audio_s: Vec<f64>,
    /// The pause after the last piece, which the read does not play.
    pub last_pause_s: f64,
    /// Seconds from the start of the read to the end of the last piece.
    pub end_s: f64,
}

impl PlaybackPrediction {
    /// Seconds to the first audio.
    pub fn first_audio_s(&self) -> f64 {
        self.start_s.first().copied().unwrap_or(0.0)
    }

    /// The predicted underrun: the total silence after first audio. 0 when the read plays without a gap.
    pub fn underrun_s(&self) -> f64 {
        self.gap_s.iter().sum()
    }

    /// The longest silence after first audio.
    pub fn max_gap_s(&self) -> f64 {
        self.gap_s.iter().copied().fold(0.0, f64::max)
    }

    /// The start hold that makes this plan play without a gap (#672): how long a playback sink holds the first piece
    /// before starting it, so every later piece is predicted to arrive before the audio ahead of it runs out. 0 when
    /// the plan already plays without a gap. It comes from the same [`StreamRate`] as the plan, so the plan and the
    /// hold are one decision: a live plan shrinks the hold, and the hold covers what the plan cannot.
    pub fn hold_s(&self) -> f64 {
        let Some(&first) = self.ready_s.first() else {
            return 0.0;
        };
        let mut queued = 0.0;
        let mut hold: f64 = 0.0;
        for (ready, audio) in self.ready_s.iter().zip(&self.audio_s) {
            hold = hold.max(ready - first - queued);
            queued += audio;
        }
        hold
    }

    /// Seconds until the last piece has been generated: the render time.
    pub fn generated_s(&self) -> f64 {
        self.ready_s.last().copied().unwrap_or(0.0)
    }

    /// The predicted real-time factor: render time over the audio the read plays, the pauses between pieces included.
    pub fn rtf(&self) -> f64 {
        let audio: f64 = self.audio_s.iter().sum::<f64>() - self.last_pause_s;
        if audio > 0.0 {
            self.generated_s() / audio
        } else {
            0.0
        }
    }

    /// What the listener is predicted to wait, weighted: first audio plus [`GAP_WEIGHT`] times the silence after it.
    /// It bounds both: a plan buys no gaps with a long first wait, nor a quick start with gaps.
    pub fn wait_s(&self) -> f64 {
        self.first_audio_s() + GAP_WEIGHT * self.underrun_s()
    }

    /// Whether this prediction serves a listener better than `other`: a shorter weighted wait ([`wait_s`](Self::wait_s)),
    /// then (within 10 ms) a shorter render.
    pub fn better_than(&self, other: &PlaybackPrediction) -> bool {
        let (a, b) = (self.wait_s(), other.wait_s());
        if (a - b).abs() > 0.01 {
            return a < b;
        }
        self.generated_s() < other.generated_s()
    }
}

/// The batched scheduler's timing as the greedy plan grows, one chunk at a time, every row of a pass counted live
/// (the cautious case). [`predict_playback`] times a finished plan exactly.
#[derive(Debug, Clone)]
struct Timeline {
    rate: StreamRate,
    rows: usize,
    alone: usize,
    /// When each row comes free; empty until the chunks drawn alone have been placed.
    free: Vec<f64>,
    ready: Vec<f64>,
    /// When the last piece placed stops playing.
    end: f64,
}

impl Timeline {
    fn new(rate: StreamRate, rows: usize, alone: usize) -> Self {
        let rows = rows.max(1);
        Timeline {
            rate,
            rows,
            alone,
            free: if alone > 0 { Vec::new() } else { vec![0.0; rows] },
            ready: Vec::new(),
            end: 0.0,
        }
    }

    fn is_empty(&self) -> bool {
        self.ready.is_empty()
    }

    fn earliest_row(&self) -> usize {
        let mut best = 0;
        for (i, t) in self.free.iter().enumerate() {
            if *t < self.free[best] {
                best = i;
            }
        }
        best
    }

    /// When a chunk of `chars` would be drawn if it came next, every row of the pass live (the cautious case: the
    /// greedy plan does not yet know how many chunks follow).
    fn done_if(&self, chars: usize) -> f64 {
        if self.ready.len() < self.alone {
            let after = self.free.first().copied().unwrap_or(0.0);
            return after + self.rate.chunk_s + self.rate.frames(chars) * self.rate.solo_step_s;
        }
        let step = self.rate.step_s(self.rows, self.rows);
        self.free[self.earliest_row()] + self.rate.chunk_s + self.rate.frames(chars) * step
    }

    /// When a chunk of `chars` would reach the output if it came next.
    fn ready_if(&self, chars: usize) -> f64 {
        let done = self.done_if(chars);
        self.ready.last().map_or(done, |r| r.max(done))
    }

    fn push(&mut self, piece: Piece) {
        let chars = piece.chars;
        let done = self.done_if(chars);
        let ready = self.ready_if(chars);
        if self.ready.len() < self.alone {
            self.free = vec![done; self.rows];
        } else {
            let row = self.earliest_row();
            self.free[row] = done;
        }
        let start = if self.is_empty() { ready } else { ready.max(self.end) };
        self.ready.push(ready);
        self.end = start + piece.audio_s(&self.rate);
    }
}

/// The predicted playback of a plan of `pieces`, drawn in passes of `rows` rows at `rate`, with its first `alone`
/// chunks drawn alone, one after another, and the rest in passes ([`PlaybackPrediction`]); `alone` 0 draws the opener
/// in the first pass. A pass steps at the rate for the rows still live, so
/// its last chunks, with fewer rows beside them, step faster.
pub fn predict_playback(pieces: &[Piece], rate: &StreamRate, rows: usize, alone: usize) -> PlaybackPrediction {
    let rows = rows.max(1);
    let n = pieces.len();
    let alone = alone.min(n);
    let mut done = vec![0.0; n];
    let mut t = 0.0;
    for (i, piece) in pieces.iter().enumerate().take(alone) {
        t += rate.chunk_s + rate.frames(piece.chars) * rate.solo_step_s;
        done[i] = t;
    }
    let mut next = alone;
    // Each live row: its chunk and the frames it has left.
    let mut live: Vec<(usize, f64)> = Vec::with_capacity(rows);
    loop {
        while live.len() < rows && next < n {
            live.push((next, rate.frames(pieces[next].chars)));
            t += rate.chunk_s;
            next += 1;
        }
        if live.is_empty() {
            break;
        }
        // The batched scheduler draws a lone chunk left after those drawn alone by itself, on one row; any more go
        // to one call on the padded graph of `rows` rows, which steps every row.
        let graph = if n - alone <= 1 { 1 } else { rows };
        let step = rate.step_s(live.len(), graph);
        let least = live.iter().map(|(_, left)| *left).fold(f64::INFINITY, f64::min);
        t += least * step;
        for (_, left) in live.iter_mut() {
            *left -= least;
        }
        live.retain(|&(i, left)| {
            if left <= 1e-9 {
                done[i] = t;
                false
            } else {
                true
            }
        });
    }
    let mut ready_s = Vec::with_capacity(n);
    let mut start_s = Vec::with_capacity(n);
    let mut gap_s = Vec::with_capacity(n.saturating_sub(1));
    let mut audio_s = Vec::with_capacity(n);
    let mut end = 0.0;
    for (i, piece) in pieces.iter().enumerate() {
        let ready = ready_s.last().map_or(done[i], |r: &f64| r.max(done[i]));
        let start = if i == 0 { ready } else { ready.max(end) };
        if i > 0 {
            gap_s.push((start - end).max(0.0));
        }
        end = start + piece.audio_s(rate);
        ready_s.push(ready);
        start_s.push(start);
        audio_s.push(piece.audio_s(rate));
    }
    PlaybackPrediction {
        alone,
        ready_s,
        start_s,
        gap_s,
        audio_s,
        last_pause_s: pieces.last().map_or(0.0, |p| p.pause_s),
        end_s: end,
    }
}

/// The most chunks a live read draws alone, one after another, before its first pass (#672), short of drawing every
/// chunk alone. One row steps faster than real time on a phone, so a short opener drawn alone is heard soon, and each
/// chunk drawn alone after it, sized to be ready when the one before has played, adds a little audio to the queue,
/// until the queue covers the first pass's longer wait. A read the first pass cannot follow without a gap may instead
/// draw every chunk alone: slower to render, but on time.
pub const MAX_ALONE: usize = 6;

/// How many chunks [`playback_plan`] plans ahead to compare the ways a read can open. Openings differ only in the
/// first few chunks, after which every greedy plan settles to chunks that each just keep up, so a window this long
/// decides the opening and the search's cost does not grow with the read.
pub const PLAN_WINDOW: usize = 12;

/// The best of [`predict_playback`]'s openings for a plan: 0, 1 or up to [`MAX_ALONE`] chunks drawn alone before the
/// first pass, or every chunk drawn alone, by [`PlaybackPrediction::better_than`]; on a tie, fewer drawn alone.
pub fn best_playback(pieces: &[Piece], rate: &StreamRate, rows: usize) -> PlaybackPrediction {
    let mut best = predict_playback(pieces, rate, rows, 0);
    let n = pieces.len();
    for alone in (1..=MAX_ALONE.min(n)).chain((n > MAX_ALONE).then_some(n)) {
        let p = predict_playback(pieces, rate, rows, alone);
        if p.better_than(&best) {
            best = p;
        }
    }
    best
}

/// How many of a live batched read's first chunks are drawn alone before its first pass (#672): the count
/// [`best_playback`] predicts serves the listener best. A plan of one chunk has nothing to batch with, so it is drawn
/// alone.
pub fn playback_alone(pieces: &[Piece], rate: &StreamRate, rows: usize) -> usize {
    if pieces.len() < 2 {
        return pieces.len();
    }
    best_playback(pieces, rate, rows).alone
}

/// A live read's plan ([`playback_plan`]) and what it is predicted to do.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackPlan {
    /// Each paragraph's chunks, as `(text, mark)`: the text the engine reads, with its mark.
    pub paragraphs: Vec<Chunks>,
    /// The plan's predicted playback, with the better opening.
    pub prediction: PlaybackPrediction,
    /// The balanced plan's (the plan a read nobody hears live gets), for comparison.
    pub balanced: PlaybackPrediction,
}

impl PlaybackPlan {
    /// Each chunk as the prediction sees it, in plan order.
    pub fn pieces(&self, profile: &Profile) -> Vec<Piece> {
        pieces_of(profile, &self.paragraphs)
    }
}

fn pieces_of(profile: &Profile, paragraphs: &[Chunks]) -> Vec<Piece> {
    paragraphs
        .iter()
        .flat_map(|chunks| {
            let n = chunks.len();
            chunks
                .iter()
                .enumerate()
                .map(move |(i, (text, punct))| Piece::of(profile, text, punct, i + 1 == n))
        })
        .collect()
}

/// The heads ([`heads`]) found so far, by paragraph and byte offset into it, so the plans [`playback_plan`] compares
/// share the chunking of the text they share.
type HeadCache = std::collections::HashMap<(usize, usize), Vec<Head>>;

/// One way a paragraph's remaining text can start: its first chunk at some ceiling, ending at a real clause mark.
#[derive(Debug, Clone)]
struct Head {
    text: String,
    mark: String,
    /// Where the rest of the paragraph starts, in bytes into the text the head was taken from.
    end: usize,
    spoken: usize,
    len: usize,
}

/// The start of `rest` the chunker needs to place its first chunk at any ceiling up to `ceiling`: up to the first
/// clause mark (and any marks right after it) at least twice the ceiling in, so the clause after the longest first
/// chunk is whole. All of `rest` when it has no such mark.
fn lookahead<'t>(profile: &Profile, rest: &'t str, ceiling: usize) -> &'t str {
    let want = ceiling.saturating_mul(2).saturating_add(2);
    for (n, (i, c)) in rest.char_indices().enumerate() {
        if n >= want && profile.split_marks.contains(&c) {
            let mut end = i + c.len_utf8();
            for (j, d) in rest[end..].char_indices() {
                if !profile.split_marks.contains(&d) {
                    break;
                }
                end = i + c.len_utf8() + j + d.len_utf8();
            }
            return &rest[..end];
        }
    }
    rest
}

/// Every distinct first chunk [`chunk`] gives `rest` at a ceiling from 1 to `ceiling` that ends at a clause mark (or
/// is all of `rest`), shortest first. A first chunk that is a hard cut, or whose text is not exactly where `rest`
/// starts, is left out, so a head never cuts a clause and the chunks after it are the paragraph's own text.
fn heads(profile: &Profile, rest: &str, ceiling: usize) -> Result<Vec<Head>, &'static str> {
    let ahead = lookahead(profile, rest, ceiling);
    let all = ahead.len() == rest.len();
    let squeeze = |s: &str| s.chars().filter(|c| !is_strip_space(*c)).collect::<String>();
    let mut out: Vec<Head> = Vec::new();
    for c in 1..=ceiling {
        let pieces = chunk(profile, ahead, c)?;
        let Some((body, mark)) = pieces.first() else {
            break;
        };
        if body.is_empty() {
            continue;
        }
        let text = format!("{body}{mark}");
        let len = text.chars().count();
        if out.iter().any(|h| h.len == len) {
            continue;
        }
        let end = if pieces.len() == 1 && all {
            rest.len()
        } else if mark.is_empty() {
            continue;
        } else {
            let taken = text.chars().filter(|c| profile.split_marks.contains(c)).count();
            let Some((at, m)) = rest
                .char_indices()
                .filter(|(_, c)| profile.split_marks.contains(c))
                .nth(taken.saturating_sub(1))
            else {
                continue;
            };
            at + m.len_utf8()
        };
        let after = &rest[end..];
        if squeeze(&rest[..end]) != squeeze(&text) || validate_speech(after).is_err() {
            continue;
        }
        out.push(Head {
            spoken: spoken_chars(profile, &text),
            text,
            mark: mark.clone(),
            end,
            len,
        });
    }
    out.sort_by_key(|h| h.len);
    Ok(out)
}

/// The greedy live plan with the given opener and the first `alone` chunks drawn alone: each next chunk the longest
/// first chunk of the remaining paragraph that is predicted to reach the output before the audio already queued runs
/// out, else the shortest. A chunk drawn alone after the opener is sized the same way, at the cost of a row of its own,
/// so it is ready when the opener has played. `None` when the first paragraph cannot open with a chunk of `opener`
/// characters. With `window`, it stops after that many chunks: enough to compare openings, which differ only at the
/// start of a read ([`PLAN_WINDOW`]).
#[allow(clippy::too_many_arguments)]
fn greedy_plan(
    profile: &Profile,
    ceiling: usize,
    paragraphs: &[&str],
    opener: usize,
    alone: usize,
    window: Option<usize>,
    known: &mut HeadCache,
) -> Result<Option<Vec<Chunks>>, &'static str> {
    let mut timeline = Timeline::new(profile.stream_rate, profile.balance_rows, alone);
    let mut out = Vec::with_capacity(paragraphs.len());
    let full = |timeline: &Timeline| window.is_some_and(|w| timeline.ready.len() >= w);
    for (p, text) in paragraphs.iter().enumerate() {
        if full(&timeline) {
            break;
        }
        let mut chunks = Vec::new();
        let mut rest: &str = text;
        while !strip(rest).is_empty() && !full(&timeline) {
            let options: &Vec<Head> = match known.entry((p, text.len() - rest.len())) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => e.insert(heads(profile, rest, ceiling)?),
            };
            if options.is_empty() {
                // No first chunk ends at a mark within the ceiling: the rest is chunked as any plan chunks it.
                let tail = chunk(profile, rest, ceiling)?;
                let n = tail.len();
                for (i, (body, mark)) in tail.into_iter().enumerate() {
                    let text = format!("{body}{mark}");
                    timeline.push(Piece::of(profile, &text, &mark, i + 1 == n));
                    chunks.push((text, mark));
                }
                break;
            }
            let pick = if timeline.is_empty() {
                match options.iter().find(|h| h.len == opener) {
                    Some(h) => h,
                    None => return Ok(None),
                }
            } else {
                let deadline = timeline.end + 1e-9;
                options
                    .iter()
                    .filter(|h| timeline.ready_if(h.spoken) <= deadline)
                    .max_by_key(|h| h.len)
                    .unwrap_or(&options[0])
            };
            rest = &rest[pick.end..];
            timeline.push(Piece::of(profile, &pick.text, &pick.mark, strip(rest).is_empty()));
            chunks.push((pick.text.clone(), pick.mark.clone()));
        }
        if chunks.is_empty() {
            return Ok(None);
        }
        out.push(chunks);
    }
    Ok(Some(out))
}

/// The plan for a read someone hears as it is made (#672), or `None` when the profile does not batch
/// ([`Profile::balance_rows`]) or declares no [`StreamRate`].
///
/// The read's chunks are chosen so each piece is predicted to reach the output before the pieces already queued finish
/// playing ([`PlaybackPrediction`]): it tries each first chunk the first paragraph can open with, with none, one or up
/// to [`MAX_ALONE`] chunks drawn alone before the first pass, and grows each later chunk greedily while it stays on
/// time; a chunk boundary is always one the chunker gives at some ceiling up to `ceiling`, so it falls at a real clause
/// mark and never inside a clause. The openings are compared on their first [`PLAN_WINDOW`] chunks and only the best is
/// planned to the end. Of that plan and the balanced plan, it keeps the one predicted to serve the listener best
/// ([`PlaybackPrediction::better_than`]): the shortest weighted wait, first audio plus silence after it counted
/// [`GAP_WEIGHT`] times. So it never predicts a longer wait than the balanced plan, and where no plan avoids every
/// gap, the gap left is [`PlaybackPlan::prediction`]'s underrun, not hidden. The ceiling is a maximum, not a target:
/// with a high one, the plan still opens with a short first chunk at a real mark. A profile whose
/// [`first_chunk_ceiling`](Profile::first_chunk_ceiling) is set opens within it where the first paragraph can.
pub fn playback_plan(
    profile: &Profile,
    ceiling: usize,
    paragraphs: &[&str],
) -> Result<Option<PlaybackPlan>, &'static str> {
    let rate = profile.stream_rate;
    let rows = profile.balance_rows;
    if rows < 2 || !rate.is_known() || ceiling == 0 || paragraphs.is_empty() {
        return Ok(None);
    }
    // The plan a read nobody hears live gets: the balanced one.
    let offline = Profile {
        stream_rate: StreamRate::UNKNOWN,
        ..*profile
    };
    let mut planner = ParagraphPlanner::for_read(offline, ceiling, paragraphs.iter().copied());
    let mut balanced = Vec::with_capacity(paragraphs.len());
    for p in paragraphs {
        balanced.push(
            planner
                .plan_next(p)?
                .into_iter()
                .map(|c| (c.text, c.punct))
                .collect::<Vec<_>>(),
        );
    }
    let balanced_prediction = best_playback(&pieces_of(profile, &balanced), &rate, rows);
    let openers = heads(profile, paragraphs[0], ceiling)?;
    let limit = profile.first_chunk_ceiling;
    let within: Vec<&Head> = openers.iter().filter(|h| limit == 0 || h.len <= limit).collect();
    let openers: Vec<&Head> = if within.is_empty() {
        openers.iter().collect()
    } else {
        within
    };
    // Openings differ only in the read's first chunks, so each is compared on its first PLAN_WINDOW chunks, and only
    // the best is planned to the end: the search costs the same for a page and for a book.
    let mut known = HeadCache::new();
    let mut opening: Option<(usize, usize, PlaybackPrediction)> = None;
    for opener in openers {
        for alone in (0..=MAX_ALONE).chain([usize::MAX]) {
            let window = Some(PLAN_WINDOW);
            let Some(start) = greedy_plan(profile, ceiling, paragraphs, opener.len, alone, window, &mut known)? else {
                continue;
            };
            let pieces = pieces_of(profile, &start);
            if alone != usize::MAX && alone > pieces.len() {
                continue;
            }
            let prediction = predict_playback(&pieces, &rate, rows, alone);
            if opening.as_ref().is_none_or(|(_, _, best)| prediction.better_than(best)) {
                opening = Some((opener.len, alone, prediction));
            }
        }
    }
    let mut best = (balanced, balanced_prediction.clone());
    if let Some((opener, alone, _)) = opening {
        if let Some(plan) = greedy_plan(profile, ceiling, paragraphs, opener, alone, None, &mut known)? {
            let prediction = best_playback(&pieces_of(profile, &plan), &rate, rows);
            if prediction.better_than(&best.1) {
                best = (plan, prediction);
            }
        }
    }
    Ok(Some(PlaybackPlan {
        paragraphs: best.0,
        prediction: best.1,
        balanced: balanced_prediction,
    }))
}
