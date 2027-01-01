//! Text planning for a read, independent of generation and playback.
//!
//! A planner chooses ordered, text-bearing work; a scheduler later decides when
//! to execute it. `ParagraphPlanner` can be fed one paragraph at a time, but
//! existing render entry points still collect the complete plan before rendering.
//! Callers that consume it incrementally must retain global chunk identities and
//! the same seed and resume contract as a complete plan.

use crate::profile::Profile;
use crate::text::{
    chunk, closes_sentence, first_chunks, is_strip_space, spaced, spaced_len, spaced_longest_clause, strip,
    validate_speech, PlannedChunk,
};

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
    let longest = if spaced(text) {
        spaced_longest_clause(strip(text))
    } else {
        text.split(|c| profile.split_marks.contains(&c))
            .map(|clause| strip(clause).chars().count())
            .max()
            .unwrap_or(0)
    };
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

/// The cost model of an engine on its device (#672, #1158): what a read costs to generate and how much audio it
/// plays, so a read someone hears as it is made can be planned against it. `docs/android/knowledge/research/cost-model.md`
/// derives it and fits it to measurements.
///
/// It is stated per **generation step**: one pass of the engine's generator, which makes
/// [`step_audio_s`](Self::step_audio_s) seconds of audio. For Qwen3-TTS a step is one 80 ms codec frame; for an engine
/// that makes a patch of latent frames a step, it is the patch.
///
/// * **Steps.** A chunk of `c` spoken characters takes [`steps`](Self::steps)`(c)` =
///   [`edge_steps`](Self::edge_steps) + [`steps_per_char`](Self::steps_per_char) · `c` steps. The edge steps are
///   the silence the model writes at the chunk's ends, which the trim removes; the rest is speech.
/// * **Audio.** The piece plays [`audio_s`](Self::audio_s)`(c)` = `steps_per_char · c · step_audio_s` +
///   [`kept_edge_s`](Self::kept_edge_s), plus the pause the join puts after it.
/// * **Step cost.** One row steps every [`solo_step_s`](Self::solo_step_s). A batched pass with `w` ≥ 2 rows live steps
///   every [`pass_step_s`](Self::pass_step_s) + `w` · [`row_step_s`](Self::row_step_s) ([`step_s`](Self::step_s)),
///   every live row making one step. Each chunk also costs [`chunk_s`](Self::chunk_s) once (its prefill).
/// * **Context.** Every batched step also costs [`kv_step_s`](Self::kv_step_s) for each step its live rows have
///   made so far, on average across them (#1022): a step attends over everything its row has made, so a chunk's
///   late steps cost more than its early ones. It was fitted on batched passes only, so a one-row step is
///   [`solo_step_s`](Self::solo_step_s) flat, as fitted (#1003). Without it the model predicts a pass's first piece late and its later pieces
///   early, which is the shape the live loop cannot correct from the first piece's arrival.
/// * **Decode.** A chunk's decode costs [`decode_s_per_audio_s`](Self::decode_s_per_audio_s) for each second of audio
///   it generated, edges included, and generation waits for it: the term is for a decoder that shares the
///   generator's processor. It is 0 for a decoder that runs beside generation, as Qwen3-TTS's does on the GPU.
///
/// So the RTF of a read is about `step_s(w) / (w · step_audio_s)` × `steps made / steps played` + the chunk and decode
/// costs. The per-step terms help every text; the edge steps, the chunk cost and the batch fill `w` depend on the plan.
///
/// **The engine supplies the rate, from its load** ([`Profile::stream_rate`](crate::profile::Profile::stream_rate)).
/// The numbers are a device's measurement; where a load setting changes what a step costs, the engine computes the
/// step terms from it ([`flow_step_s`]), so the plan follows the setting. A plan is derived from the rate, so a faster
/// device or a cheaper setting gets a different plan. It is a prediction for planning, not a measurement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamRate {
    /// Steps of edge silence every chunk generates whatever its length, removed by the trim.
    pub edge_steps: f64,
    /// Generation steps per spoken character.
    pub steps_per_char: f64,
    /// Seconds of audio one generation step makes.
    pub step_audio_s: f64,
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
    /// Seconds each batched step adds per step its live rows have already made, on average across them (#1022).
    /// Not applied to a one-row step.
    pub kv_step_s: f64,
    /// Seconds a chunk's decode costs per second of audio it generated, while generation waits (#1158). 0 for a
    /// decoder that does not compete with generation.
    pub decode_s_per_audio_s: f64,
}

/// A flow-matching engine's seconds per generation step (#1158): its language model's step, plus the solver's network
/// evaluations in a step at `eval_s` each. The evaluations follow the load's flow settings (solver steps, doubled
/// when guidance is on), so a rate built from this follows them too.
pub fn flow_step_s(lm_step_s: f64, eval_s: f64, evals: u32) -> f64 {
    lm_step_s + eval_s * f64::from(evals)
}

impl StreamRate {
    /// No rate: every read keeps the plan a read nobody hears live gets.
    pub const UNKNOWN: StreamRate = StreamRate {
        edge_steps: 0.0,
        steps_per_char: 0.0,
        step_audio_s: 0.0,
        kept_edge_s: 0.0,
        chunk_s: 0.0,
        solo_step_s: 0.0,
        pass_step_s: 0.0,
        row_step_s: 0.0,
        kv_step_s: 0.0,
        decode_s_per_audio_s: 0.0,
    };

    /// Whether the model is usable: steps per character, a step's audio and both step times positive, the rest finite
    /// and not negative.
    pub fn is_known(&self) -> bool {
        let positive = |v: f64| v.is_finite() && v > 0.0;
        let some = |v: f64| v.is_finite() && v >= 0.0;
        some(self.edge_steps)
            && positive(self.steps_per_char)
            && positive(self.step_audio_s)
            && some(self.kept_edge_s)
            && some(self.chunk_s)
            && positive(self.solo_step_s)
            && positive(self.pass_step_s)
            && some(self.row_step_s)
            && some(self.kv_step_s)
            && some(self.decode_s_per_audio_s)
    }

    /// This rate with every step and decode `factor` times as long: what a plan is also scored at ([`PESSIMISM`]), so one whose
    /// pieces arrive only just in time does not win on a fragile prediction (#1003).
    pub fn slower(&self, factor: f64) -> StreamRate {
        StreamRate {
            solo_step_s: self.solo_step_s * factor,
            pass_step_s: self.pass_step_s * factor,
            row_step_s: self.row_step_s * factor,
            kv_step_s: self.kv_step_s * factor,
            chunk_s: self.chunk_s * factor,
            decode_s_per_audio_s: self.decode_s_per_audio_s * factor,
            ..*self
        }
    }

    /// The generation steps a chunk of `chars` spoken characters takes, edge silence included.
    pub fn steps(&self, chars: usize) -> f64 {
        self.edge_steps + self.steps_per_char * chars as f64
    }

    /// Seconds the decode of a chunk of `steps` generation steps costs, while generation waits: 0 for a decoder that
    /// does not compete with generation.
    pub fn decode_s(&self, steps: f64) -> f64 {
        self.decode_s_per_audio_s * steps * self.step_audio_s
    }

    /// The seconds of audio a chunk of `chars` spoken characters plays after the trim, before any pause.
    pub fn audio_s(&self, chars: usize) -> f64 {
        self.steps_per_char * chars as f64 * self.step_audio_s + self.kept_edge_s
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

    /// Seconds for `frames` batched steps at `step` seconds a step, starting when the live rows have made `from`
    /// steps on average: each step adds [`kv_step_s`](Self::kv_step_s) for the context it attends over. A one-row step
    /// costs [`solo_step_s`](Self::solo_step_s) flat.
    pub fn steps_s(&self, frames: f64, step: f64, from: f64) -> f64 {
        frames * (step + self.kv_step_s * (from + frames / 2.0))
    }
}

/// One planned piece, as the playback prediction sees it: its spoken characters, the pause the join puts after it, and
/// the most a live read may hold there on top of the pause.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    /// Spoken characters ([`spoken_chars`]).
    pub chars: usize,
    /// The pause after it in the read, in seconds: the mark's pause, and a paragraph's extra at its end.
    pub pause_s: f64,
    /// The most a live read may hold after it, on top of the pause, in seconds (#1003): the profile's
    /// [`hold_sentence_s`](Profile::hold_sentence_s) at a sentence or paragraph end,
    /// [`hold_clause_s`](Profile::hold_clause_s) at another clause mark, and 0 where the chunk ends at no mark.
    pub hold_cap_s: f64,
}

impl Piece {
    /// The piece a chunk of `text`, ending at `punct`, makes in a read by `profile`.
    pub fn of(profile: &Profile, text: &str, punct: &str, last_in_para: bool) -> Piece {
        let extra = if last_in_para { profile.para_extra_s } else { 0.0 };
        let sentence = last_in_para || closes_sentence(profile, punct);
        let hold_cap_s = if punct.is_empty() {
            0.0
        } else if sentence {
            profile.hold_sentence_s
        } else {
            profile.hold_clause_s
        };
        Piece {
            chars: spoken_chars(profile, text),
            pause_s: profile.pause_s(punct) + extra,
            hold_cap_s: hold_cap_s.max(0.0),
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
///
/// In a script that puts spaces between words, letters count as the Chinese characters they take as long to say as.
pub fn spoken_chars(profile: &Profile, text: &str) -> usize {
    if let Some(len) = spaced_len(text) {
        return len;
    }
    text.chars()
        .filter(|c| !is_strip_space(*c) && !profile.split_marks.contains(c))
        .count()
}

/// How much slower than its rate a plan is also scored at ([`StreamRate::slower`], #1003). On a Galaxy Z Fold5 a frame
/// on one row took about 85 ms early in a read and 111 to 121 ms warm: 1.3 to 1.4 times as long.
pub const PESSIMISM: f64 = 1.4;

/// What a live read is planned for, in the owner's order (#1003): no long silence mid-read, then the lowest RTF, then
/// the earliest first audio, with a ceiling on first audio so the RTF step cannot push the start out without bound
/// ([`choose_playback`]). Each is a profile value ([`Profile::objectives`]) and a render option.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Objectives {
    /// The longest silence mid-read a plan may leave, at the rate and at [`PESSIMISM`] times the step times
    /// (`render.max_gap_s`). Holds at marks within their caps are not silence; neither is the wait before first audio.
    pub max_gap_s: f64,
    /// The latest first audio, at the rate, a plan may predict before RTF is compared (`render.max_first_audio_s`).
    pub max_first_audio_s: f64,
    /// How close two plans' RTF must be, as a fraction of the lower, to count as a tie that first audio then breaks
    /// (`render.rtf_tie`).
    pub rtf_tie: f64,
}

impl Objectives {
    /// The defaults every voice declares: 0.8 s, a sentence's hold cap on a batching Qwen3-TTS voice; 10 s; and 5%.
    pub const DEFAULT: Objectives = Objectives {
        max_gap_s: 0.8,
        max_first_audio_s: 10.0,
        rtf_tie: 0.05,
    };
}

/// When each piece of a batched read reaches the output and plays, as predicted from a [`StreamRate`] (#672).
///
/// The model is the batched scheduler's, with refilling rows: the first [`alone`](Self::alone) chunks drawn alone, one
/// after another, then every later chunk, in plan order, in the first row to come free, the pass stepping
/// at [`StreamRate::step_s`] for the rows live. A piece reaches the output when its chunk and every chunk before it are
/// drawn and decoded, and plays, with the pause after it, when it has arrived and the piece before it has ended. A
/// chunk's decode is counted where the rate gives it a cost ([`StreamRate::decode_s_per_audio_s`]); generation waits
/// for it.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackPrediction {
    /// How many of the plan's first chunks are drawn alone, one after another, before the batched pass: 0 when the
    /// opener is drawn in the first pass.
    pub alone: usize,
    /// Seconds from the start of the read to each piece reaching the output, in plan order.
    pub ready_s: Vec<f64>,
    /// Seconds from the start of the read to each piece starting to play.
    pub start_s: Vec<f64>,
    /// Silence before each piece after the first that no hold covered: a gap mid-read, beyond the pause and the hold.
    pub gap_s: Vec<f64>,
    /// Silence held before the first piece plays (#1003): what the marks' holds could not absorb, moved into the wait
    /// for first audio. 0 without holds.
    pub start_hold_s: f64,
    /// Silence held after each piece but the last, on top of its pause, within the piece's
    /// [`hold_cap_s`](Piece::hold_cap_s) (#1003). All 0 without holds.
    pub holds_s: Vec<f64>,
    /// The longest gap no hold covers at [`PESSIMISM`] times the step times, the start hold and holds planned again for
    /// the slower rate, as a live read re-plans them ([`LiveHolds`]); `None` when not scored.
    pub pessimistic_max_gap_s: Option<f64>,
    /// First audio at [`PESSIMISM`] times the step times, the start hold planned again; `None` when not scored.
    pub pessimistic_first_audio_s: Option<f64>,
    /// Each piece's predicted length in seconds, the pause after it included.
    pub audio_s: Vec<f64>,
    /// The pause after the last piece, which the read does not play.
    pub last_pause_s: f64,
    /// Seconds from the start of the read to the end of the last piece.
    pub end_s: f64,
}

impl PlaybackPrediction {
    /// Seconds to the first audio, the start hold included.
    pub fn first_audio_s(&self) -> f64 {
        self.start_s.first().copied().unwrap_or(0.0)
    }

    /// The silence held at marks, in all (#1003).
    pub fn held_s(&self) -> f64 {
        self.holds_s.iter().sum()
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
    /// The hold the last piece placed allows after it ([`Piece::hold_cap_s`]).
    last_cap: f64,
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
            last_cap: 0.0,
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
            let steps = self.rate.steps(chars);
            return after + self.rate.chunk_s + steps * self.rate.solo_step_s + self.rate.decode_s(steps);
        }
        let step = self.rate.step_s(self.rows, self.rows);
        let steps = self.rate.steps(chars);
        self.free[self.earliest_row()]
            + self.rate.chunk_s
            + self.rate.steps_s(steps, step, 0.0)
            + self.rate.decode_s(steps)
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
        self.last_cap = piece.hold_cap_s;
    }
}

/// When each chunk of a plan of `pieces` reaches the output, drawn in passes of `rows` rows at `rate` with its first
/// `alone` chunks drawn alone: the batched scheduler's model ([`PlaybackPrediction`]).
fn arrivals(pieces: &[Piece], rate: &StreamRate, rows: usize, alone: usize) -> Vec<f64> {
    let rows = rows.max(1);
    let n = pieces.len();
    let alone = alone.min(n);
    let mut done = vec![0.0; n];
    let mut t = 0.0;
    for (i, piece) in pieces.iter().enumerate().take(alone) {
        let steps = rate.steps(piece.chars);
        t += rate.chunk_s + steps * rate.solo_step_s;
        // Generation waits for the decode (0 where the decoder runs beside it).
        t += rate.decode_s(steps);
        done[i] = t;
    }
    let mut next = alone;
    // Each live row: its chunk, the steps it has left and those it has made.
    let mut live: Vec<(usize, f64, f64)> = Vec::with_capacity(rows);
    loop {
        while live.len() < rows && next < n {
            live.push((next, rate.steps(pieces[next].chars), 0.0));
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
        let least = live.iter().map(|(_, left, _)| *left).fold(f64::INFINITY, f64::min);
        let made = live.iter().map(|(_, _, made)| *made).sum::<f64>() / live.len() as f64;
        // The context term was fitted on the padded graph only; a graph of one row steps at its flat cost.
        t += if graph > 1 {
            rate.steps_s(least, step, made)
        } else {
            least * step
        };
        for (_, left, made) in live.iter_mut() {
            *left -= least;
            *made += least;
        }
        // A chunk that has made its last step is decoded before the pass goes on, in row order.
        let mut still = Vec::with_capacity(live.len());
        for (i, left, made) in live.drain(..) {
            if left <= 1e-9 {
                t += rate.decode_s(rate.steps(pieces[i].chars));
                done[i] = t;
            } else {
                still.push((i, left, made));
            }
        }
        live = still;
    }
    // A piece reaches the output once every piece before it has.
    let mut ready = Vec::with_capacity(n);
    for d in done {
        let r = ready.last().map_or(d, |r: &f64| r.max(d));
        ready.push(r);
    }
    ready
}

/// The longest silence a live read of `pieces` is predicted to leave when its first chunk is handed to the output as it
/// is made (`render.stream_unit` `frame`), at `rate` on passes of `rows` rows (#1158). Infinite without a rate.
///
/// The first chunk is drawn alone and heard from its first step. Each step costs
/// [`solo_step_s`](StreamRate::solo_step_s) and its decode, and plays [`step_audio_s`](StreamRate::step_audio_s),
/// edge steps included: a chunk streamed by frame is not trimmed. Where a step costs more than it plays, playback
/// falls behind by the difference at every step, and the sum over the chunk is counted as one silence. The later
/// chunks are drawn as the batched scheduler draws them once the first is done, and each plays when it has arrived and
/// the piece before it has ended. A read streamed by frame holds nothing at its marks, so every wait is a silence.
pub fn frame_stream_gap_s(pieces: &[Piece], rate: &StreamRate, rows: usize) -> f64 {
    let Some(first) = pieces.first() else {
        return 0.0;
    };
    if !rate.is_known() {
        return f64::INFINITY;
    }
    let steps = rate.steps(first.chars);
    let cost = rate.solo_step_s + rate.decode_s(1.0);
    let behind = (steps - 1.0).max(0.0) * (cost - rate.step_audio_s).max(0.0);
    let drawn = rate.chunk_s + steps * cost;
    let mut worst = behind;
    let mut end = rate.chunk_s + cost + steps * rate.step_audio_s + behind + first.pause_s;
    let later = &pieces[1..];
    for (piece, at) in later.iter().zip(arrivals(later, rate, rows, 0)) {
        let ready = drawn + at;
        worst = worst.max(ready - end);
        end = ready.max(end) + piece.audio_s(rate);
    }
    worst
}

/// Whether a live read of `pieces` may hand its first chunk to the output as it is made (#1158): only when its
/// longest predicted silence ([`frame_stream_gap_s`]) is within `objectives.max_gap_s`, at the rate and at
/// [`PESSIMISM`] times the step times. An early start is worth nothing to a listener who then waits: a phone whose
/// steps cost more than they play started a frame-streamed read at 1.1 s and then left 4.4 s of silence. Without a
/// rate the answer is no.
pub fn frame_stream_fits(pieces: &[Piece], rate: &StreamRate, rows: usize, objectives: &Objectives) -> bool {
    rate.is_known()
        && frame_stream_gap_s(pieces, rate, rows) <= objectives.max_gap_s
        && frame_stream_gap_s(pieces, &rate.slower(PESSIMISM), rows) <= objectives.max_gap_s
}

/// The holds that cover `need` within `caps` (#1003), spread as evenly as the caps allow: `need[m]` is the silence the
/// holds at joins `0..=m` must add up to before piece `m + 1` can play on time, and `caps[m]` the most join `m` may
/// hold. Each need is met by raising the lowest holds before it first, so the silence lands across the marks rather
/// than at the last one. A need the caps cannot meet is met as far as they allow; what is left is a gap.
pub fn spread_holds(need: &[f64], caps: &[f64]) -> Vec<f64> {
    let n = need.len().min(caps.len());
    let mut holds = vec![0.0; n];
    for m in 0..n {
        let want = need[m] - holds[..=m].iter().sum::<f64>();
        if want <= 1e-9 {
            continue;
        }
        let room: f64 = (0..=m).map(|k| (caps[k] - holds[k]).max(0.0)).sum();
        if room <= want {
            for k in 0..=m {
                holds[k] = holds[k].max(caps[k]);
            }
            continue;
        }
        // The level the joins up to m are raised to: every hold below it comes up to it, within its cap.
        let added = |level: f64, holds: &[f64]| -> f64 {
            (0..=m).map(|k| (level.min(caps[k]) - holds[k]).max(0.0)).sum::<f64>()
        };
        let (mut lo, mut hi) = (0.0, caps[..=m].iter().copied().fold(0.0, f64::max));
        for _ in 0..60 {
            let mid = 0.5 * (lo + hi);
            if added(mid, &holds) < want {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        for k in 0..=m {
            holds[k] = holds[k].max(hi.min(caps[k]));
        }
    }
    holds
}

/// The silence each piece after the first needs before it can play on time, cumulative, for a read whose pieces play
/// back to back from `first_start` with nothing held: `ready[j]` less piece `j`'s start, the largest so far, never
/// below 0. `need[m]` is for piece `m + 1`.
fn cumulative_need(ready: &[f64], audio: &[f64], first_start: f64) -> Vec<f64> {
    let mut need = Vec::with_capacity(ready.len().saturating_sub(1));
    let mut at = first_start;
    let mut most: f64 = 0.0;
    for j in 1..ready.len() {
        at += audio[j - 1];
        most = most.max(ready[j] - at);
        need.push(most);
    }
    need
}

/// The start hold and the holds at marks that let pieces arriving at `ready` play without a gap (#1003): the holds
/// spread across the marks within their caps ([`spread_holds`]), and the start hold the least that makes the rest fit.
/// With `start_hold` given, it is kept, and what the caps cannot cover is left as gaps.
fn plan_holds(ready: &[f64], audio: &[f64], caps: &[f64], start_hold: Option<f64>) -> (f64, Vec<f64>) {
    let n = ready.len();
    if n == 0 {
        return (0.0, Vec::new());
    }
    let need = cumulative_need(ready, audio, ready[0]);
    let start = start_hold.unwrap_or_else(|| {
        let mut room = 0.0;
        let mut start: f64 = 0.0;
        for (m, want) in need.iter().enumerate() {
            room += caps[m];
            start = start.max(want - room);
        }
        start
    });
    let need: Vec<f64> = need.iter().map(|w| (w - start).max(0.0)).collect();
    (start, spread_holds(&need, caps))
}

/// [`predict_playback`] with or without holds, and with a given start hold or the least one.
fn schedule(
    pieces: &[Piece],
    rate: &StreamRate,
    rows: usize,
    alone: usize,
    start_hold: Option<f64>,
) -> PlaybackPrediction {
    let n = pieces.len();
    let alone = alone.min(n);
    let ready_s = arrivals(pieces, rate, rows, alone);
    let audio_s: Vec<f64> = pieces.iter().map(|p| p.audio_s(rate)).collect();
    let caps: Vec<f64> = pieces.iter().take(n.saturating_sub(1)).map(|p| p.hold_cap_s).collect();
    // The holds are planned as the live loop plans them: for later pieces that may come their draw spread late.
    let late = spread_ready(&ready_s, &draw_spread_s(pieces, rate, rows, alone));
    let (start_hold_s, holds_s) = if caps.iter().any(|c| *c > 0.0) {
        plan_holds(&late, &audio_s, &caps, start_hold)
    } else {
        (0.0, vec![0.0; caps.len()])
    };
    let mut start_s = Vec::with_capacity(n);
    let mut gap_s = Vec::with_capacity(n.saturating_sub(1));
    let mut end = 0.0;
    for i in 0..n {
        let start = if i == 0 {
            ready_s[0] + start_hold_s
        } else {
            let due = end + holds_s[i - 1];
            let start = ready_s[i].max(due);
            gap_s.push((start - due).max(0.0));
            start
        };
        end = start + audio_s[i];
        start_s.push(start);
    }
    PlaybackPrediction {
        alone,
        ready_s,
        start_s,
        gap_s,
        start_hold_s,
        holds_s,
        pessimistic_max_gap_s: None,
        pessimistic_first_audio_s: None,
        audio_s,
        last_pause_s: pieces.last().map_or(0.0, |p| p.pause_s),
        end_s: end,
    }
}

/// The predicted playback of a plan of `pieces`, drawn in passes of `rows` rows at `rate`, with its first `alone`
/// chunks drawn alone, one after another, and the rest in passes ([`PlaybackPrediction`]); `alone` 0 draws the opener
/// in the first pass. A pass steps at the rate for the rows still live, so its last chunks, with fewer rows beside them,
/// step faster.
///
/// Where the pieces allow holds ([`Piece::hold_cap_s`], a live read's, #1003), the silence the read cannot avoid is
/// held at the marks between pieces, spread within each mark's cap, and what the caps cannot absorb is held before
/// first audio ([`PlaybackPrediction::start_hold_s`]); at the rate, no gap is left. The plan is also scored at
/// [`PESSIMISM`] times the step times with its start hold and holds planned again, as a live read re-plans both from
/// the first piece's measured arrival ([`LiveHolds`]); a plan whose pieces come just in time then pays a longer start
/// hold, and a gap where the caps and the start hold cannot cover it. It is scored a third way, with its first piece
/// on time and each later one [`DRAW_SPREAD`] of its own generation time late (#1022), and
/// [`PlaybackPrediction::pessimistic_max_gap_s`] is the longer of the two.
pub fn predict_playback(pieces: &[Piece], rate: &StreamRate, rows: usize, alone: usize) -> PlaybackPrediction {
    let mut p = schedule(pieces, rate, rows, alone, None);
    // The live loop sets the start hold when the first piece arrives, from how late it came ([`LiveHolds`]), so the
    // slower rate plans its own start hold too.
    let slow = schedule(pieces, &rate.slower(PESSIMISM), rows, alone, None);
    // The live loop learns how slow the read runs from the first piece alone, so a later piece may also come later than
    // that piece suggests: its own draw may run longer than its frames predict (#1022). The plan is also scored with
    // its first piece on time and each later one [`DRAW_SPREAD`] of its own generation time late, holds planned by the
    // live loop.
    let late = late_after_first_gap(pieces, rate, rows, alone, &p.ready_s);
    p.pessimistic_max_gap_s = Some(slow.max_gap_s().max(late));
    p.pessimistic_first_audio_s = Some(slow.first_audio_s());
    p
}

/// How much longer than its predicted generation time a later piece of a live read is also scored as taking
/// ([`predict_playback`], #1022). A draw's length varies with the seed, and the live loop sees only the first piece's
/// arrival. **A margin chosen on two cold runs of one phone** (a Galaxy Z Fold5, the 24 `hk-sizes.json` texts, 138
/// later pieces), not a property of the model: the least share, in steps of 0.05, under which 85% of the later pieces
/// of the training reads came no later than the live loop expects them once the first has arrived (its predictions
/// rescaled by the first piece's measured arrival, as [`LiveHolds`] does). Chosen with the costs refitted on the
/// training reads alone, it came out at 0.2 on every fold: holding out a third of the texts at a time, 91%, 91% and
/// 92% of the held-out later pieces were covered; holding out one run, 78% and 97%. At 0.1 those were 83%, 73%, 75%,
/// 61% and 88%; with none, 38% in-sample (`scripts/fit_stream_rate.py`). A run that drifts more after its first piece,
/// a warmer or throttled phone, is not covered. The holds a plan is given, offline and live, allow for it too.
pub const DRAW_SPREAD: f64 = 0.2;

/// The longest gap a live read of `pieces` leaves when its first piece arrives when `ready` predicts and each later
/// piece [`DRAW_SPREAD`] of its own generation time late, its holds planned by [`LiveHolds`] as the pieces arrive
/// (#1022).
fn late_after_first_gap(pieces: &[Piece], rate: &StreamRate, rows: usize, alone: usize, ready: &[f64]) -> f64 {
    let n = pieces.len();
    if n < 2 || ready.len() != n {
        return 0.0;
    }
    let mut holds = LiveHolds::new(pieces, rate, rows, alone);
    let late = spread_ready(ready, &draw_spread_s(pieces, rate, rows, alone));
    let mut end = 0.0;
    let mut worst: f64 = 0.0;
    for (i, piece) in pieces.iter().enumerate() {
        let at = late[i];
        let speech = rate.audio_s(piece.chars);
        let (lead, hold) = holds.as_mut().map_or((0.0, 0.0), |h| h.on_piece(i, at, speech));
        let start = if i == 0 {
            at + lead
        } else {
            worst = worst.max(at - end);
            at.max(end)
        };
        end = start + speech + if i + 1 < n { piece.pause_s + hold } else { 0.0 };
    }
    worst
}

/// How late each piece of a plan may come beyond its predicted arrival ([`DRAW_SPREAD`] of its own generation time;
/// 0 for the first, whose arrival the live loop measures).
fn draw_spread_s(pieces: &[Piece], rate: &StreamRate, rows: usize, alone: usize) -> Vec<f64> {
    let n = pieces.len();
    let batched = rows > 1 && n.saturating_sub(alone) > 1;
    pieces
        .iter()
        .enumerate()
        .map(|(i, piece)| {
            if i == 0 {
                return 0.0;
            }
            let frames = rate.steps(piece.chars);
            DRAW_SPREAD
                * if i < alone || !batched {
                    frames * rate.solo_step_s
                } else {
                    rate.steps_s(frames, rate.step_s(rows, rows), 0.0)
                }
        })
        .collect()
}

/// `ready` with each later piece its `spread` late, in order: a piece reaches the output once every piece before it has.
fn spread_ready(ready: &[f64], spread: &[f64]) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::with_capacity(ready.len());
    for (r, s) in ready.iter().zip(spread) {
        let at = r + s;
        out.push(out.last().map_or(*r, |last: &f64| last.max(at)));
    }
    out
}

/// The longest gap `p` leaves mid-read, at the rate or at [`PESSIMISM`] times the step times, whichever is longer.
fn worst_gap(p: &PlaybackPrediction) -> f64 {
    p.max_gap_s().max(p.pessimistic_max_gap_s.unwrap_or(0.0))
}

/// Which of `candidates` a live read takes (#1003), in the owner's order of [`Objectives`]; `None` when there are none.
///
/// 1. **No long silence.** Only the candidates whose longest gap mid-read is at most `max_gap_s`, at the rate and at
///    [`PESSIMISM`] times the step times, stay. Holds at marks within their caps are not gaps, nor is the wait before
///    first audio. If none qualifies, those with the shortest longest gap at the slower rate (within 10 ms) stay:
///    the fallback ranks on that slow-rate gap only, and does not compare the gap at the rate.
/// 2. **The start ceiling.** Of those, the ones whose first audio at the rate is after `max_first_audio_s` are
///    dropped; if that drops them all, the earliest is taken.
/// 3. **The lowest RTF.** Of those, the ones whose predicted RTF is within `rtf_tie` of the lowest stay. Over one
///    read's text the audio is the same, so this ranks generation time.
/// 4. **The earliest first audio** of those; then the lower RTF; then the earlier candidate.
///
/// The rule never trades a long gap for anything after it, and never trades RTF for a quicker start beyond the tie.
pub fn choose_playback(candidates: &[PlaybackPrediction], objectives: &Objectives) -> Option<usize> {
    const EPS: f64 = 1e-9;
    if candidates.is_empty() {
        return None;
    }
    let all = 0..candidates.len();
    let mut keep: Vec<usize> = all
        .clone()
        .filter(|&i| worst_gap(&candidates[i]) <= objectives.max_gap_s + EPS)
        .collect();
    if keep.is_empty() {
        let slow = |i: usize| candidates[i].pessimistic_max_gap_s.unwrap_or(candidates[i].max_gap_s());
        let least = all.clone().map(slow).fold(f64::INFINITY, f64::min);
        keep = all.filter(|&i| slow(i) <= least + 0.01).collect();
    }
    // The first of `among` by first audio, then RTF.
    let earliest = |among: &[usize]| -> usize {
        let mut best = among[0];
        for &i in &among[1..] {
            let (a, b) = (&candidates[i], &candidates[best]);
            let earlier = a.first_audio_s() < b.first_audio_s() - EPS;
            let same = (a.first_audio_s() - b.first_audio_s()).abs() <= EPS;
            if earlier || (same && a.rtf() < b.rtf() - EPS) {
                best = i;
            }
        }
        best
    };
    let started: Vec<usize> = keep
        .iter()
        .copied()
        .filter(|&i| candidates[i].first_audio_s() <= objectives.max_first_audio_s + EPS)
        .collect();
    if started.is_empty() {
        return Some(earliest(&keep));
    }
    let least = started
        .iter()
        .map(|&i| candidates[i].rtf())
        .fold(f64::INFINITY, f64::min);
    let tied: Vec<usize> = started
        .into_iter()
        .filter(|&i| candidates[i].rtf() <= least * (1.0 + objectives.rtf_tie.max(0.0)) + EPS)
        .collect();
    Some(earliest(&tied))
}

/// A live read's holds, planned again as each piece arrives (#1003): the predictive and adaptive halves of the live
/// plan in one loop. It starts from the plan's prediction; when a piece reaches the output, the arrivals of those
/// still to come are re-predicted from how late or early this one came, and the holds at the marks still ahead are
/// planned again for them. Only the hold after the piece in hand, and before the first piece its start hold, are
/// applied: the rest are re-planned at the next arrival. It plans holds exactly as [`predict_playback`] does, so the gaps
/// [`choose_playback`] judged a plan on are the ones the live loop leaves: none where the marks and the start hold can
/// cover a late piece, and only what they cannot.
#[derive(Debug, Clone)]
pub struct LiveHolds {
    ready: Vec<f64>,
    /// How late each piece may come beyond its prediction ([`DRAW_SPREAD`]), held for until it arrives.
    spread: Vec<f64>,
    audio: Vec<f64>,
    pauses: Vec<f64>,
    caps: Vec<f64>,
    /// When the audio handed over so far stops playing, in seconds from the start of the read.
    queue_end: f64,
}

impl LiveHolds {
    /// The holds of a plan of `pieces` drawn as [`predict_playback`] times it with `alone` chunks drawn alone; `None`
    /// when no piece may hold.
    pub fn new(pieces: &[Piece], rate: &StreamRate, rows: usize, alone: usize) -> Option<LiveHolds> {
        let n = pieces.len();
        if n == 0 || !rate.is_known() || pieces.iter().take(n - 1).all(|p| p.hold_cap_s <= 0.0) {
            return None;
        }
        Some(LiveHolds {
            ready: arrivals(pieces, rate, rows, alone),
            spread: draw_spread_s(pieces, rate, rows, alone),
            audio: pieces.iter().map(|p| p.audio_s(rate)).collect(),
            pauses: pieces.iter().map(|p| p.pause_s).collect(),
            caps: pieces.iter().take(n - 1).map(|p| p.hold_cap_s).collect(),
            queue_end: 0.0,
        })
    }

    /// Piece `i` reached the output `now_s` seconds into the read with `speech_s` seconds of audio before its pause.
    /// Gives the silence to hold before it (the start hold, for the first piece; else 0) and after it, on top of its
    /// pause (0 after the last).
    pub fn on_piece(&mut self, i: usize, now_s: f64, speech_s: f64) -> (f64, f64) {
        let n = self.ready.len();
        if i >= n {
            return (0.0, 0.0);
        }
        // How late this piece came against its prediction scales the waits still ahead.
        let predicted = self.ready[i];
        let factor = if predicted > 1e-6 {
            (now_s / predicted).clamp(0.5, 4.0)
        } else {
            1.0
        };
        // The pieces still to come may each also be their draw spread late (#1022).
        let mut ready: Vec<f64> = Vec::with_capacity(n - i);
        for j in i..n {
            let at = now_s + (self.ready[j] - predicted) * factor + if j > i { self.spread[j] } else { 0.0 };
            ready.push(ready.last().map_or(at, |r: &f64| r.max(at)));
        }
        let mut audio = self.audio[i..].to_vec();
        audio[0] = speech_s + self.pauses[i];
        let caps = &self.caps[i.min(self.caps.len())..];
        let begins = if i == 0 { now_s } else { now_s.max(self.queue_end) };
        let mut lead = 0.0;
        let hold = if i + 1 < n {
            let need = cumulative_need(&ready, &audio, begins);
            if i == 0 {
                let mut room = 0.0;
                for (m, want) in need.iter().enumerate() {
                    room += caps[m];
                    lead = f64::max(lead, want - room);
                }
            }
            let need: Vec<f64> = need.iter().map(|w| (w - lead).max(0.0)).collect();
            spread_holds(&need, caps).first().copied().unwrap_or(0.0)
        } else {
            0.0
        };
        self.queue_end = begins + lead + audio[0] + hold;
        (lead, hold)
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

/// The best of [`predict_playback`]'s openings for a plan, by [`Objectives::DEFAULT`]: 0, 1 or up to [`MAX_ALONE`]
/// chunks drawn alone before the first pass, or every chunk drawn alone ([`best_playback_with`]).
pub fn best_playback(pieces: &[Piece], rate: &StreamRate, rows: usize) -> PlaybackPrediction {
    best_playback_with(pieces, rate, rows, &Objectives::DEFAULT)
}

/// The opening of a plan of `pieces` [`choose_playback`] takes by `objectives`: none drawn alone first, then each count
/// up to [`MAX_ALONE`], or every chunk drawn alone; on a tie, fewer drawn alone.
pub fn best_playback_with(
    pieces: &[Piece],
    rate: &StreamRate,
    rows: usize,
    objectives: &Objectives,
) -> PlaybackPrediction {
    let mut all = openings(pieces, rate, rows);
    let pick = choose_playback(&all, objectives).unwrap_or(0);
    all.swap_remove(pick)
}

/// Every opening [`best_playback_with`] compares, predicted: none drawn alone first, then each count it offers.
fn openings(pieces: &[Piece], rate: &StreamRate, rows: usize) -> Vec<PlaybackPrediction> {
    let n = pieces.len();
    let mut all = vec![predict_playback(pieces, rate, rows, 0)];
    for alone in (1..=MAX_ALONE.min(n)).chain((n > MAX_ALONE).then_some(n)) {
        // One chunk left after those drawn alone is drawn by itself, and holds the pieces before it until it is done
        // (#1002), so that opening is not offered.
        if alone + 1 == n {
            continue;
        }
        all.push(predict_playback(pieces, rate, rows, alone));
    }
    all
}

/// How many of a live batched read's first chunks are drawn alone before its first pass (#672): the opening
/// [`best_playback_with`] takes by `objectives`, which the planner took for the same pieces. A plan of one chunk has
/// nothing to batch with, so it is drawn alone.
pub fn playback_alone(pieces: &[Piece], rate: &StreamRate, rows: usize, objectives: &Objectives) -> usize {
    if pieces.len() < 2 {
        return pieces.len();
    }
    best_playback_with(pieces, rate, rows, objectives).alone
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
    if spaced(rest) {
        // Three letters or so to a Chinese character, and two chunks' room to place the first one's end.
        let want = ceiling.saturating_mul(6).saturating_add(2);
        return match rest.char_indices().skip(want).find(|(_, c)| is_strip_space(*c)) {
            Some((end, _)) => &rest[..end],
            None => rest,
        };
    }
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
        } else if !mark.is_empty() && spaced(ahead) {
            // Its chunks are the text itself, spaces and all.
            (rest.len() - rest.trim_start_matches(is_strip_space).len()) + text.len()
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
/// start of a read ([`PLAN_WINDOW`]). With `slack`, a chunk may also be predicted to arrive up to the hold the mark
/// before it allows ([`Piece::hold_cap_s`], #1003): a longer chunk, paid for with a hold rather than a gap.
#[allow(clippy::too_many_arguments)]
fn greedy_plan(
    profile: &Profile,
    ceiling: usize,
    paragraphs: &[&str],
    opener: usize,
    alone: usize,
    slack: bool,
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
                let deadline = timeline.end + if slack { timeline.last_cap } else { 0.0 } + 1e-9;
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
/// planned to the end. Of that plan and the balanced plan, it keeps the one [`choose_playback`] takes by the profile's
/// [`Objectives`]: no long gap mid-read, then first audio within the ceiling, then the lowest RTF, then the earliest
/// first audio. The balanced plan is always a candidate, and where no plan avoids every gap, the gap left is
/// [`PlaybackPlan::prediction`]'s, not hidden. The ceiling is a maximum, not a target:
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
    let objectives = profile.objectives;
    let balanced_prediction = best_playback_with(&pieces_of(profile, &balanced), &rate, rows, &objectives);
    let openers = heads(profile, paragraphs[0], ceiling)?;
    let limit = profile.first_chunk_ceiling;
    let within: Vec<&Head> = openers.iter().filter(|h| limit == 0 || h.len <= limit).collect();
    let openers: Vec<&Head> = if within.is_empty() {
        openers.iter().collect()
    } else {
        within
    };
    // Openings differ only in the read's first chunks, so each is compared on its first PLAN_WINDOW chunks, and only
    // the best is planned to the end: the search costs the same for a page and for a book. A read of PLAN_WINDOW chunks
    // or fewer is compared whole.
    let mut known = HeadCache::new();
    let mut starts: Vec<(usize, usize, bool)> = Vec::new();
    let mut predictions: Vec<PlaybackPrediction> = Vec::new();
    let slacks: &[bool] = if profile.hold_clause_s > 0.0 || profile.hold_sentence_s > 0.0 {
        &[false, true]
    } else {
        &[false]
    };
    for opener in openers {
        for (alone, &slack) in (0..=MAX_ALONE)
            .chain([usize::MAX])
            .flat_map(|a| slacks.iter().map(move |s| (a, s)))
        {
            let window = Some(PLAN_WINDOW);
            let Some(start) = greedy_plan(
                profile, ceiling, paragraphs, opener.len, alone, slack, window, &mut known,
            )?
            else {
                continue;
            };
            let pieces = pieces_of(profile, &start);
            if alone != usize::MAX && (alone > pieces.len() || alone + 1 == pieces.len()) {
                continue;
            }
            starts.push((opener.len, alone, slack));
            predictions.push(predict_playback(&pieces, &rate, rows, alone));
        }
    }
    let mut best = (balanced, balanced_prediction.clone());
    if let Some(pick) = choose_playback(&predictions, &objectives) {
        let (opener, alone, slack) = starts[pick];
        if let Some(plan) = greedy_plan(profile, ceiling, paragraphs, opener, alone, slack, None, &mut known)? {
            // The plan's own opening, as the scheduler takes it from the same pieces ([`playback_alone`]); then the
            // balanced plan and this one are compared by the same rule.
            let prediction = best_playback_with(&pieces_of(profile, &plan), &rate, rows, &objectives);
            if choose_playback(&[best.1.clone(), prediction.clone()], &objectives) == Some(1) {
                best = (plan, prediction);
            }
        }
    }
    let (paragraphs, prediction) = best;
    Ok(Some(PlaybackPlan {
        paragraphs,
        prediction,
        balanced: balanced_prediction,
    }))
}
