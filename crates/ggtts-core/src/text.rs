//! Text in: the story file, clause chunking at a ceiling, and the chunk plan (render spec sections 1 and 2).
//!
//! The corrected story path preserves short tails and consecutive punctuation; punctuation-only input is refused.
//!
//! The split marks, the joiner, the minimum length and the ceilings come from the [`Profile`].

use crate::profile::Profile;
use unicode_general_category::{get_general_category, GeneralCategory};

/// True when a character has Unicode punctuation category (P*).
fn punctuation(ch: char) -> bool {
    matches!(
        get_general_category(ch),
        GeneralCategory::ConnectorPunctuation
            | GeneralCategory::DashPunctuation
            | GeneralCategory::OpenPunctuation
            | GeneralCategory::ClosePunctuation
            | GeneralCategory::InitialPunctuation
            | GeneralCategory::FinalPunctuation
            | GeneralCategory::OtherPunctuation
    )
}

/// Punctuation without spoken content is not a model request.
pub fn validate_speech(text: &str) -> Result<(), &'static str> {
    let mut chars = text.chars().filter(|c| !is_strip_space(*c));
    if let Some(first) = chars.next() {
        if punctuation(first) && chars.all(punctuation) {
            return Err("punctuation-only input cannot be rendered as speech");
        }
    }
    Ok(())
}

/// Whitespace as the reference strips it: Unicode `White_Space`, plus the four ASCII separators U+001C..U+001F.
pub fn is_strip_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Strip leading and trailing whitespace, by [`is_strip_space`].
pub fn strip(s: &str) -> &str {
    s.trim_matches(is_strip_space)
}

/// A story file: the first line is the title, every later non-empty line is a paragraph, each stripped.
/// Line endings `\r\n` and `\r` read as `\n`. No other normalisation.
pub fn read_text(contents: &str) -> (String, Vec<String>) {
    let normalised = contents.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = strip(&normalised).split('\n');
    let title = strip(lines.next().unwrap_or("")).to_string();
    let paragraphs = lines.map(strip).filter(|l| !l.is_empty()).map(str::to_string).collect();
    (title, paragraphs)
}

/// Split one paragraph into `(text, mark)` pairs no longer than `ceiling` code points (the mark not counted).
///
/// Clauses end at one of the profile's [`split_marks`](Profile::split_marks). Neighbouring clauses merge while the
/// merge, counting a one-character joiner, fits the ceiling; the first clause keeps its own mark as the joiner (or
/// the profile's [`unmarked_joiner`](Profile::unmarked_joiner) if it has none). A clause longer than the ceiling is
/// hard-cut, and the cut pieces carry no mark. Short tails are retained. When the profile's
/// [`split_at_sentence_end`](Profile::split_at_sentence_end) is set, a clause whose marks end a sentence
/// ([`sentence_end_marks`](Profile::sentence_end_marks)) closes its chunk: nothing merges after it.
///
/// # Panics
/// If `ceiling` is zero.
pub fn chunk(profile: &Profile, text: &str, ceiling: usize) -> Result<Vec<(String, String)>, &'static str> {
    validate_speech(text)?;
    assert!(ceiling > 0, "the chunk ceiling must be at least 1");
    let mut parts: Vec<(String, String)> = Vec::new();
    let mut buf = String::new();
    for ch in text.chars() {
        if profile.split_marks.contains(&ch) {
            parts.push((strip(&buf).to_string(), ch.to_string()));
            buf.clear();
        } else {
            buf.push(ch);
        }
    }
    let tail = strip(&buf);
    if !tail.is_empty() {
        parts.push((tail.to_string(), String::new()));
    }

    let mut combined: Vec<(String, String)> = Vec::new();
    let mut leading = String::new();
    for (body, mark) in parts {
        if body.is_empty() {
            if let Some((_, previous_mark)) = combined.last_mut() {
                previous_mark.push_str(&mark);
            } else {
                leading.push_str(&mark);
            }
        } else {
            combined.push((format!("{leading}{body}"), mark));
            leading.clear();
        }
    }
    if !leading.is_empty() {
        combined.push((String::new(), leading));
    }
    let mut out: Vec<(String, String)> = Vec::new();
    let mut cur: Vec<char> = Vec::new();
    let mut cur_mark = String::new();
    for (part, mark) in combined {
        if part.is_empty() {
            out.push((part, mark));
            continue;
        }
        let part: Vec<char> = part.chars().collect();
        if cur.is_empty() {
            cur = part;
            cur_mark = mark;
        } else if cur.len() + part.len() + cur_mark.chars().count().max(1) <= ceiling
            && !(profile.split_at_sentence_end && ends_sentence(profile, &cur_mark))
        {
            if cur_mark.is_empty() {
                cur.push(profile.unmarked_joiner);
            } else {
                cur.extend(cur_mark.chars());
            }
            cur.extend(part);
            cur_mark = mark;
        } else {
            out.push((cur.iter().collect(), cur_mark));
            cur = part;
            cur_mark = mark;
        }
        while cur.len() > ceiling {
            out.push((cur[..ceiling].iter().collect(), String::new()));
            cur = cur[ceiling..].to_vec();
        }
    }
    if !cur.is_empty() {
        out.push((cur.iter().collect(), cur_mark));
    }
    let mut speech: Vec<(String, String)> = Vec::new();
    for (body, mark) in out {
        if validate_speech(&format!("{body}{mark}")).is_err() {
            if let Some((_, prior_mark)) = speech.last_mut() {
                prior_mark.push_str(&body);
                prior_mark.push_str(&mark);
            } else {
                return Err("punctuation-only chunk cannot be rendered as speech");
            }
        } else {
            speech.push((body, mark));
        }
    }
    Ok(speech)
}

/// A story's first paragraph, chunked so its first chunk is short (#863): the first chunk is what [`chunk`] gives at
/// the profile's [`first_chunk_ceiling`](Profile::first_chunk_ceiling), whole clauses ending at a mark, and the rest
/// of the paragraph after that mark is chunked at `ceiling` as usual. The paragraph's chunks at `ceiling` alone are
/// kept instead whenever the short chunk would not help or would cut a clause: the option is off (0) or not under
/// `ceiling`; the first clause is longer than the first ceiling (a hard cut, no mark); the short chunk is no shorter
/// than the usual first chunk; the paragraph is one chunk; or the short chunk is not exactly the paragraph's opening
/// text. So a first chunk is never later than without the option, and a text it does not split is planned the same.
pub fn first_chunks(profile: &Profile, text: &str, ceiling: usize) -> Result<Vec<(String, String)>, &'static str> {
    let whole = chunk(profile, text, ceiling)?;
    let first = profile.first_chunk_ceiling;
    if first == 0 || first >= ceiling || whole.len() < 2 {
        return Ok(whole);
    }
    let short = chunk(profile, text, first)?;
    let (body, mark) = &short[0];
    if mark.is_empty() || short.len() < 2 || body.chars().count() >= whole[0].0.chars().count() {
        return Ok(whole);
    }
    // The rest starts after the split marks the short chunk took; the short chunk must be the text up to there.
    let head = format!("{body}{mark}");
    let taken = head.chars().filter(|c| profile.split_marks.contains(c)).count();
    let Some((at, c)) = text
        .char_indices()
        .filter(|(_, c)| profile.split_marks.contains(c))
        .nth(taken.saturating_sub(1))
    else {
        return Ok(whole);
    };
    let end = at + c.len_utf8();
    let rest = &text[end..];
    if strip(&text[..end]) != head || validate_speech(rest).is_err() {
        return Ok(whole);
    }
    let mut out = vec![short[0].clone()];
    out.extend(chunk(profile, rest, ceiling)?);
    Ok(out)
}

/// Whether a chunk's marks end a sentence, by the profile's [`sentence_end_marks`](Profile::sentence_end_marks).
pub fn ends_sentence(profile: &Profile, marks: &str) -> bool {
    marks.chars().any(|c| profile.sentence_end_marks.contains(&c))
}

/// One chunk of a story, in reading order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedChunk {
    /// The paragraph's index in the story.
    pub para: usize,
    /// The text the engine reads: the chunk's text followed by its mark.
    pub text: String,
    /// The mark that ended the chunk, or empty for a hard cut or an unmarked end.
    pub punct: String,
    /// Whether this is the paragraph's last chunk.
    pub last_in_para: bool,
}

/// Boundaries known from the actual plan, not inferred from audio callback sizes.
///
/// `sentence_end` recognizes only the active profile's sentence marks; an unmarked
/// cut is not necessarily a hard cut, and an end-of-input is not necessarily a sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannedBoundary {
    pub sentence_end: bool,
    pub paragraph_end: bool,
}

impl PlannedChunk {
    /// Classify the marks retained by the shared planner at this chunk's end.
    pub fn boundary(&self, profile: &Profile) -> PlannedBoundary {
        PlannedBoundary {
            sentence_end: ends_sentence(profile, &self.punct),
            paragraph_end: self.last_in_para,
        }
    }
}

/// Chunk every paragraph at `ceiling`, by the profile's rules, and list the chunks in reading order. The first
/// paragraph's first chunk closes early when the profile sets a [`first_chunk_ceiling`](Profile::first_chunk_ceiling)
/// ([`first_chunks`]).
pub fn plan(profile: &Profile, paragraphs: &[String], ceiling: usize) -> Result<Vec<PlannedChunk>, &'static str> {
    let mut out = Vec::new();
    for (para, text) in paragraphs.iter().enumerate() {
        let chunks = if para == 0 {
            first_chunks(profile, text, ceiling)?
        } else {
            chunk(profile, text, ceiling)?
        };
        let n = chunks.len();
        for (ci, (body, punct)) in chunks.into_iter().enumerate() {
            out.push(PlannedChunk {
                para,
                text: format!("{body}{punct}"),
                punct,
                last_in_para: ci + 1 == n,
            });
        }
    }
    Ok(out)
}

/// Whether a code point counts as one CJK character: U+3400..U+9FFF or U+20000..U+2FFFF, inclusive.
pub fn is_cjk(c: char) -> bool {
    ('\u{3400}'..='\u{9fff}').contains(&c) || ('\u{20000}'..='\u{2ffff}').contains(&c)
}

/// The number of CJK characters in `s`, by [`is_cjk`].
pub fn cjk_len(s: &str) -> usize {
    s.chars().filter(|&c| is_cjk(c)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_matches_reference_whitespace() {
        assert_eq!(strip("\u{1c}\u{3000} 文字 \t\n"), "文字");
    }
}
