//! Text planning for a read, independent of generation and playback.
//!
//! A planner chooses ordered, text-bearing work; a scheduler later decides when
//! to execute it. `ParagraphPlanner` can be fed one paragraph at a time, but
//! existing render entry points still collect the complete plan before rendering.
//! Callers that consume it incrementally must retain global chunk identities and
//! the same seed and resume contract as a complete plan.

use crate::profile::Profile;
use crate::text::{chunk, first_chunks, is_strip_space, strip, PlannedChunk};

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

/// Incremental adapter for the existing story chunking rules. The first
/// paragraph's optional short-opening rule is applied exactly once.
#[derive(Debug, Clone)]
pub struct ParagraphPlanner {
    profile: Profile,
    ceiling: usize,
    next_paragraph: usize,
    /// The balanced plan's target ceiling ([`balance_target`]), when the whole read is known and the profile balances.
    balance: Option<usize>,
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
        }
    }

    /// A planner for a read whose paragraphs are all known, balanced for the batch when the profile asks
    /// ([`Profile::balance_rows`], #971): each paragraph's ceiling is [`balanced_ceiling`] toward the read's
    /// [`balance_target`], and the first paragraph opens at [`Profile::balance_opening`] unless the profile sets
    /// its own [`first_chunk_ceiling`](Profile::first_chunk_ceiling). A profile that does not balance plans as
    /// [`new`](Self::new).
    pub fn for_read<'a>(profile: Profile, ceiling: usize, paragraphs: impl IntoIterator<Item = &'a str>) -> Self {
        let balance = balance_target(&profile, paragraphs);
        let mut profile = profile;
        if balance.is_some() && profile.first_chunk_ceiling == 0 {
            profile.first_chunk_ceiling = profile.balance_opening;
        }
        Self {
            profile,
            ceiling,
            next_paragraph: 0,
            balance,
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
