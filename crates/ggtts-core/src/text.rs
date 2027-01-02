//! Text in: the story file, clause chunking at a ceiling, and the chunk plan (render spec sections 1 and 2).
//!
//! The corrected story path preserves short tails and consecutive punctuation; punctuation-only input is refused.
//!
//! The split marks, the joiner, the minimum length and the ceilings come from the [`Profile`].

use crate::profile::Profile;
use unicode_general_category::{get_general_category, GeneralCategory};

/// True when a character has Unicode punctuation category (P*).
pub(crate) fn punctuation(ch: char) -> bool {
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
/// hard-cut, outside a word where it can be, and the cut pieces carry no mark. A paragraph in a script that puts
/// spaces between words ([`spaced`]) is split by [`spaced_end`] instead. Short tails are retained. When the profile's
/// [`split_at_sentence_end`](Profile::split_at_sentence_end) is set, a clause whose marks end a sentence
/// ([`sentence_end_marks`](Profile::sentence_end_marks)) closes its chunk: nothing merges after it.
///
/// # Panics
/// If `ceiling` is zero.
pub fn chunk(profile: &Profile, text: &str, ceiling: usize) -> Result<Vec<(String, String)>, &'static str> {
    validate_speech(text)?;
    assert!(ceiling > 0, "the chunk ceiling must be at least 1");
    if spaced(text) {
        let mut out = Vec::new();
        let mut rest = strip(text);
        while !rest.is_empty() {
            let end = spaced_end(profile, rest, ceiling);
            out.push(split_mark(strip(&rest[..end])));
            rest = strip(&rest[end..]);
        }
        return Ok(out);
    }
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
            let cut = word_cut(&cur, ceiling);
            out.push((cur[..cut].iter().collect(), String::new()));
            cur = cur[cut..].to_vec();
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
    if spaced(text) {
        let text = strip(text);
        let Some(end) = spaced_opening(text, first).filter(|&end| end < spaced_end(profile, text, ceiling)) else {
            return Ok(whole);
        };
        let mut out = vec![split_mark(strip(&text[..end]))];
        let mut rest = strip(&text[end..]);
        while !rest.is_empty() {
            let end = spaced_end(profile, rest, ceiling);
            out.push(split_mark(strip(&rest[..end])));
            rest = strip(&rest[end..]);
        }
        return Ok(out);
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

/// Whether a chunk that ends at `marks` ends a sentence, where an ASCII mark counts as the full-width one it stands
/// for. Such a mark ends a chunk only in a [`spaced`] text, before a space.
pub(crate) fn closes_sentence(profile: &Profile, marks: &str) -> bool {
    ends_sentence(profile, marks)
        || marks
            .chars()
            .filter_map(full_width)
            .any(|c| profile.sentence_end_marks.contains(&c))
}

/// The full-width mark that an ASCII, Arabic, Urdu or Hindi one stands for: the profiles give their pauses and sentence
/// ends for those.
pub(crate) fn full_width(c: char) -> Option<char> {
    Some(match c {
        '.' | '…' | '۔' | '।' | '॥' => '。',
        '!' => '！',
        '?' | '؟' => '？',
        ',' | '—' | '–' | '،' => '，',
        ';' | '؛' => '；',
        ':' => '：',
        _ => return None,
    })
}

/// A character of a script written without spaces between words: Chinese, kana, and the scripts of mainland
/// South-East Asia.
fn unspaced(c: char) -> bool {
    is_cjk(c)
        || ('\u{3040}'..='\u{30ff}').contains(&c)
        || ('\u{0e00}'..='\u{0eff}').contains(&c)
        || ('\u{1000}'..='\u{109f}').contains(&c)
        || ('\u{1780}'..='\u{17ff}').contains(&c)
}

/// Whether `text` is in a script that puts spaces between words, such as English, Russian or Korean: it has letters
/// and a space, and no character of a script without them. Such a text is split at sentence ends, then clause marks,
/// then spaces, and never inside a word (#1390).
pub fn spaced(text: &str) -> bool {
    alphabetic_only(text) && strip(text).contains(is_strip_space)
}

fn alphabetic_only(text: &str) -> bool {
    !text.chars().any(unspaced) && text.chars().any(char::is_alphabetic)
}

/// A character's share of a chunk's ceiling, in eighths of a Chinese character. About 120 letters and spaces of
/// English take as long to say as 45 Chinese characters; a Korean syllable takes about as long as one.
fn eighths(c: char) -> usize {
    let hangul = ('\u{1100}'..='\u{11ff}').contains(&c) || ('\u{ac00}'..='\u{d7af}').contains(&c);
    if hangul {
        8
    } else {
        3
    }
}

/// The length of a text in Chinese characters' worth of speech: for a [`spaced`] script by [`eighths`], else `None`.
pub(crate) fn spaced_len(text: &str) -> Option<usize> {
    alphabetic_only(text).then(|| {
        text.chars()
            .filter(|c| c.is_alphanumeric())
            // Two letters to a character here, as the spaces are left out.
            .map(|c| eighths(c).min(6))
            .sum::<usize>()
            .div_ceil(6)
    })
}

/// The longest clause of a [`spaced`] text, in ceiling units.
pub(crate) fn spaced_longest_clause(text: &str) -> usize {
    let mut longest = 0;
    let mut from = 0;
    for (end, level) in breaks(text) {
        if level > 1 {
            longest = longest.max(text[from..end].chars().map(eighths).sum());
            from = end;
        }
    }
    longest = longest.max(text[from..].chars().map(eighths).sum());
    longest.div_ceil(8)
}

fn closer(c: char) -> bool {
    matches!(c, '"' | '\'' | '”' | '’' | ')' | ']' | '»')
}

/// Words that end in a dot without ending a sentence.
const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "vs", "etc", "no", "vol", "pp", "fig",
];

/// Where a [`spaced`] text may be split, each as the byte offset after the break and its level: 3 after a sentence,
/// 2 after a clause mark, 1 at a space. A mark counts only before a space, so `3.5` and `www.example.com` stay whole,
/// and only once something has been said.
fn breaks(text: &str) -> impl Iterator<Item = (usize, u8)> + '_ {
    let mut spoken = false;
    let mut word = 0;
    // Whether the word opens a sentence.
    let mut first = true;
    // The last mark of the word, and its level.
    let mut level = 1;
    let mut chars = text.char_indices();
    std::iter::from_fn(move || {
        for (at, c) in chars.by_ref() {
            if !is_strip_space(c) {
                spoken |= c.is_alphanumeric();
                if !closer(c) {
                    level = match full_width(c).unwrap_or(c) {
                        '。' | '！' | '？' => 3,
                        '，' | '、' | '；' | '：' => 2,
                        _ => 1,
                    };
                }
                continue;
            }
            let said = &text[word..at];
            let next = text[at..].chars().find(|c| !is_strip_space(*c));
            let mut found = if spoken { level } else { 0 };
            if found == 3 && said.trim_end_matches(closer).ends_with('.') {
                let bare = said.trim_matches(|c: char| !c.is_alphanumeric());
                if next.is_some_and(char::is_lowercase)
                    || ABBREVIATIONS.contains(&bare.to_lowercase().as_str())
                    || (bare.chars().count() == 1 && bare.chars().all(char::is_uppercase))
                    // "U.S." and "e.g."
                    || (bare.contains('.') && bare.split('.').all(|part| part.chars().count() <= 2))
                    // "1." before an item of a list
                    || (first && bare.chars().all(|c| c.is_ascii_digit()))
                {
                    found = 1;
                }
            }
            level = 1;
            word = at + c.len_utf8();
            if !said.is_empty() {
                first = found == 3;
            }
            if found > 0 && !said.is_empty() {
                return Some((at, found));
            }
        }
        None
    })
}

/// The ceiling a [`spaced`] text is split at, in [`eighths`]. A piece stays under about ten seconds of speech
/// whatever the profile's own ceiling: a voice may stop a longer one before its last words (#1390).
fn spaced_limit(ceiling: usize) -> usize {
    ceiling.min(45) * 8
}

/// Where the next chunk of a [`spaced`] text ends, as a byte offset: after the whole text if it fits the ceiling, else
/// at the best break that fits, a sentence end before a clause mark before a space. A text that makes two chunks is
/// split near its middle, so that no word is left alone. Only a word longer than the ceiling is cut inside.
pub(crate) fn spaced_end(profile: &Profile, text: &str, ceiling: usize) -> usize {
    let limit = spaced_limit(ceiling);
    let mut total = 0;
    // What fits the ceiling, and whether the rest would fit another chunk.
    let mut fits = text.len();
    let mut two = true;
    for (at, c) in text.char_indices() {
        total += eighths(c);
        if total > limit && fits == text.len() {
            fits = at;
        }
        if total > 2 * limit {
            two = false;
            break;
        }
    }
    let sentence = |end: &usize| profile.split_at_sentence_end && !strip(&text[*end..]).is_empty();
    if profile.split_at_sentence_end {
        if let Some((end, _)) = breaks(text)
            .take_while(|(end, _)| *end <= fits)
            .find(|(end, level)| *level == 3 && sentence(end))
        {
            return spoken_rest(text, end);
        }
    }
    if total <= limit {
        return text.len();
    }
    let weight = |end: usize| text[..end].chars().map(eighths).sum::<usize>();
    let mut best: Option<(u8, usize, usize)> = None;
    for (end, level) in breaks(text).take_while(|(end, _)| *end <= fits) {
        let at = weight(end);
        // A mark very early would leave a chunk of a word or two.
        let level = if at * 4 < limit { 1 } else { level };
        // Further from the middle, or earlier, is worse.
        let miss = if two { (2 * at).abs_diff(total) } else { limit - at };
        if best.is_none_or(|(l, m, _)| level > l || (level == l && miss <= m)) {
            best = Some((level, miss, end));
        }
    }
    let end = match best {
        Some((_, _, end)) => end,
        // One word longer than the ceiling.
        None if fits > 0 => fits,
        None => text.chars().next().map_or(text.len(), char::len_utf8),
    };
    spoken_rest(text, end)
}

/// `end`, or the end of the text when nothing but marks would be left after it.
fn spoken_rest(text: &str, end: usize) -> usize {
    if text[end..].chars().any(char::is_alphanumeric) {
        end
    } else {
        text.len()
    }
}

/// Where a short first chunk of a [`spaced`] text ends: the last sentence end or clause mark within `ceiling`.
pub(crate) fn spaced_opening(text: &str, ceiling: usize) -> Option<usize> {
    let limit = spaced_limit(ceiling);
    breaks(text)
        .filter(|(_, level)| *level > 1)
        .map(|(end, _)| end)
        .take_while(|&end| text[..end].chars().map(eighths).sum::<usize>() <= limit)
        .last()
        .filter(|&end| spoken_rest(text, end) == end)
}

/// A chunk of a [`spaced`] text as its words and the marks that end it, closing quotes included.
pub(crate) fn split_mark(text: &str) -> (String, String) {
    let bare = text.trim_end_matches(closer);
    let body = bare.trim_end_matches(|c| full_width(c).is_some() || "。！？，、；：".contains(c));
    if body.len() == bare.len() || body.is_empty() {
        return (text.to_string(), String::new());
    }
    (body.to_string(), text[body.len()..].to_string())
}

/// Where a text that is longer than `ceiling` is cut: at the ceiling, or before the word that spans it, such as an
/// English word in a Chinese sentence.
pub(crate) fn word_cut(chars: &[char], ceiling: usize) -> usize {
    let word = |c: char| c.is_alphanumeric() && !unspaced(c);
    if ceiling >= chars.len() || !word(chars[ceiling - 1]) || !word(chars[ceiling]) {
        return ceiling;
    }
    match chars[..ceiling].iter().rposition(|&c| !word(c)) {
        Some(before) => before + 1,
        None => ceiling,
    }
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
            sentence_end: closes_sentence(profile, &self.punct),
            paragraph_end: self.last_in_para,
        }
    }
}

/// Chunk every paragraph at `ceiling`, by the profile's rules, and list the chunks in reading order. The first
/// paragraph's first chunk closes early when the profile sets a [`first_chunk_ceiling`](Profile::first_chunk_ceiling)
/// ([`first_chunks`]).
pub fn plan(profile: &Profile, paragraphs: &[String], ceiling: usize) -> Result<Vec<PlannedChunk>, &'static str> {
    // Preserve the empty-input behavior even when no ceiling is needed.
    if paragraphs.is_empty() {
        return Ok(Vec::new());
    }
    let mut planner =
        crate::planning::ParagraphPlanner::for_read(*profile, ceiling, paragraphs.iter().map(String::as_str));
    let mut out = Vec::new();
    for paragraph in paragraphs {
        out.extend(planner.plan_next(paragraph)?);
    }
    Ok(out)
}

/// The characters' worth of speech in `text`, in thirds: a Chinese character, a kana or a Korean syllable is one, and a
/// letter or a digit of any other script is a third.
pub(crate) fn spoken_thirds(text: &str) -> usize {
    text.chars()
        .map(|c| match c {
            _ if is_cjk(c) => 3,
            // The middle dot and the lone voicing marks sit among the kana and are not said.
            '\u{30fb}' | '\u{309b}' | '\u{309c}' => 0,
            // Kana, full and half width, and whole Korean syllables.
            '\u{3041}'..='\u{30ff}' | '\u{ff66}'..='\u{ff9d}' | '\u{ac00}'..='\u{d7a3}' => 3,
            // Korean written letter by letter: each syllable has one of the leading letters.
            '\u{1100}'..='\u{115f}' => 3,
            '\u{1160}'..='\u{11ff}' => 0,
            // Full-width digits and letters count as nothing: the reference cases hold the judge to that.
            '\u{ff00}'..='\u{ff5e}' => 0,
            _ if c.is_alphanumeric() => 1,
            _ => 0,
        })
        .sum()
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
