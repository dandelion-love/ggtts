//! Text planning for a read, independent of generation and playback.
//!
//! A planner chooses ordered, text-bearing work; a scheduler later decides when
//! to execute it. `ParagraphPlanner` can be fed one paragraph at a time, but
//! existing render entry points still collect the complete plan before rendering.
//! Callers that consume it incrementally must retain global chunk identities and
//! the same seed and resume contract as a complete plan.

use crate::profile::Profile;
use crate::text::{chunk, first_chunks, PlannedChunk};

/// Incremental adapter for the existing story chunking rules. The first
/// paragraph's optional short-opening rule is applied exactly once.
#[derive(Debug, Clone)]
pub struct ParagraphPlanner {
    profile: Profile,
    ceiling: usize,
    next_paragraph: usize,
}

impl ParagraphPlanner {
    /// Create a planner with the same profile and ceiling used by `text::plan`.
    /// As with `text::chunk`, planning valid text requires a positive ceiling.
    pub fn new(profile: Profile, ceiling: usize) -> Self {
        Self {
            profile,
            ceiling,
            next_paragraph: 0,
        }
    }

    /// Plan one paragraph without retaining previous text. A rejected paragraph
    /// does not advance the paragraph index, so a caller may retry safely.
    pub fn plan_next(&mut self, text: &str) -> Result<Vec<PlannedChunk>, &'static str> {
        let para = self.next_paragraph;
        let chunks = if para == 0 {
            first_chunks(&self.profile, text, self.ceiling)?
        } else {
            chunk(&self.profile, text, self.ceiling)?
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
