//! Experimental incremental clause cursor; not a release path.
use crate::profile::Profile;
use crate::text::{ends_sentence, strip, validate_speech, PlannedChunk};

#[derive(Clone)]
struct Clause<'a> {
    prefix: std::sync::Arc<str>,
    prefix_offset: usize,
    prefix_chars: usize,
    body: &'a str,
    mark: std::sync::Arc<str>,
    chars: usize,
}
impl Clause<'_> {
    fn take(&mut self, n: usize) -> String {
        let mut out = String::new();
        let rest = &self.prefix[self.prefix_offset..];
        let from_prefix = self.prefix_chars.min(n);
        let split = rest.char_indices().nth(from_prefix).map_or(rest.len(), |(i, _)| i);
        out.push_str(&rest[..split]);
        self.prefix_offset += split;
        self.prefix_chars -= from_prefix;
        let remaining = n - from_prefix;
        let split = self
            .body
            .char_indices()
            .nth(remaining)
            .map_or(self.body.len(), |(i, _)| i);
        out.push_str(&self.body[..split]);
        self.body = &self.body[split..];
        self.chars -= n;
        out
    }
}

/// Borrowed document cursor; lookahead never commits the next speech chunk.
#[derive(Clone)]
pub struct RollingText<'a> {
    profile: Profile,
    lines: std::str::Lines<'a>,
    scan: Option<&'a str>,
    raw: Option<(&'a str, String)>,
    clause: Option<Clause<'a>>,
    ready: Option<(String, String)>,
    paragraph: usize,
    next_paragraph: usize,
}
impl<'a> RollingText<'a> {
    pub fn new(profile: Profile, text: &'a str) -> Self {
        Self {
            profile,
            lines: text.lines(),
            scan: None,
            raw: None,
            clause: None,
            ready: None,
            paragraph: 0,
            next_paragraph: 0,
        }
    }
    pub fn paragraph_index(&self) -> usize {
        if self.scan.is_some() || self.raw.is_some() || self.clause.is_some() || self.ready.is_some() {
            self.paragraph
        } else {
            self.next_paragraph
        }
    }
    pub fn has_more(&self) -> bool {
        self.scan.is_some()
            || self.raw.is_some()
            || self.clause.is_some()
            || self.ready.is_some()
            || self.lines.clone().any(|line| !strip(line).is_empty())
    }
    fn load(&mut self) -> Result<bool, &'static str> {
        if self.scan.is_some() || self.raw.is_some() || self.clause.is_some() || self.ready.is_some() {
            return Ok(true);
        }
        let mut next = self.lines.clone();
        let Some(line) = next.by_ref().map(strip).find(|line| !line.is_empty()) else {
            return Ok(false);
        };
        validate_speech(line)?;
        self.lines = next;
        self.scan = Some(line);
        self.paragraph = self.next_paragraph;
        self.next_paragraph += 1;
        Ok(true)
    }
    fn raw(&mut self) -> Option<(&'a str, String)> {
        if let Some(raw) = self.raw.take() {
            return Some(raw);
        }
        let text = self.scan?;
        if text.is_empty() {
            self.scan = None;
            return None;
        }
        if let Some((at, ch)) = text.char_indices().find(|(_, c)| self.profile.split_marks.contains(c)) {
            self.scan = Some(&text[at + ch.len_utf8()..]);
            Some((strip(&text[..at]), ch.to_string()))
        } else {
            self.scan = None;
            let body = strip(text);
            (!body.is_empty()).then(|| (body, String::new()))
        }
    }
    fn clause(&mut self) -> Option<Clause<'a>> {
        if let Some(clause) = self.clause.take() {
            return Some(clause);
        }
        let mut prefix = String::new();
        let (body, mut mark) = loop {
            let (body, mark) = self.raw()?;
            if !body.is_empty() {
                break (body, mark);
            }
            prefix.push_str(&mark);
        };
        while let Some((next, next_mark)) = self.raw() {
            if next.is_empty() {
                mark.push_str(&next_mark);
            } else {
                self.raw = Some((next, next_mark));
                break;
            }
        }
        let prefix_chars = prefix.chars().count();
        let chars = prefix_chars + body.chars().count();
        Some(Clause {
            prefix: prefix.into(),
            prefix_offset: 0,
            prefix_chars,
            body,
            mark: mark.into(),
            chars,
        })
    }
    fn raw_chunk(&mut self, ceiling: usize) -> Option<(String, String)> {
        let mut part = self.clause()?;
        if part.chars > ceiling {
            let body = part.take(ceiling);
            self.clause = Some(part);
            return Some((body, String::new()));
        }
        let count = part.chars;
        let mut current = part.take(count);
        let mut mark = part.mark.to_string();
        while let Some(mut next) = self.clause() {
            let can_merge = current.chars().count() + next.chars + mark.chars().count().max(1) <= ceiling
                && !(self.profile.split_at_sentence_end && ends_sentence(&self.profile, &mark));
            if !can_merge {
                self.clause = Some(next);
                break;
            }
            if mark.is_empty() {
                current.push(self.profile.unmarked_joiner);
            } else {
                current.push_str(&mark);
            }
            let count = next.chars;
            current.push_str(&next.take(count));
            mark = next.mark.to_string();
        }
        Some((current, mark))
    }
    pub fn next(&mut self, ceiling: usize, opening: Option<usize>) -> Result<Option<PlannedChunk>, &'static str> {
        if ceiling == 0 {
            return Err("the chunk ceiling must be at least 1");
        }
        let fresh = self.scan.is_none() && self.raw.is_none() && self.clause.is_none() && self.ready.is_none();
        if !self.load()? {
            return Ok(None);
        }
        if fresh {
            if let Some(short_ceiling) = opening.filter(|&n| n > 0 && n < ceiling) {
                let line = self.scan.expect("fresh paragraph has a source");
                let mut whole = self.clone();
                let first_whole = whole.next(ceiling, None)?.expect("validated paragraph");
                if first_whole.last_in_para {
                    *self = whole;
                    return Ok(Some(first_whole));
                }
                let mut short = self.clone();
                let first_short = short.next(short_ceiling, None)?.expect("validated paragraph");
                let body_len = first_short.text.chars().count() - first_short.punct.chars().count();
                let whole_body_len = first_whole.text.chars().count() - first_whole.punct.chars().count();
                if !first_short.punct.is_empty()
                    && !first_short.last_in_para
                    && !first_whole.last_in_para
                    && body_len < whole_body_len
                {
                    let taken = first_short
                        .text
                        .chars()
                        .filter(|c| self.profile.split_marks.contains(c))
                        .count();
                    if let Some((at, mark)) = line
                        .char_indices()
                        .filter(|(_, c)| self.profile.split_marks.contains(c))
                        .nth(taken.saturating_sub(1))
                    {
                        let end = at + mark.len_utf8();
                        let rest = &line[end..];
                        if strip(&line[..end]) == first_short.text && validate_speech(rest).is_ok() {
                            self.scan = Some(rest);
                            return Ok(Some(first_short));
                        }
                    }
                }
            }
        }
        if !fresh {
            if let Some(short_ceiling) = opening.filter(|&n| n > 0 && n < ceiling) {
                let mut short = self.clone();
                let mut whole = self.clone();
                let short_chunk = short.next(short_ceiling, None)?;
                let whole_chunk = whole.next(ceiling, None)?;
                if let (Some(short_chunk), Some(whole_chunk)) = (short_chunk, whole_chunk) {
                    let short_body = short_chunk.text.chars().count() - short_chunk.punct.chars().count();
                    let whole_body = whole_chunk.text.chars().count() - whole_chunk.punct.chars().count();
                    if !short_chunk.punct.is_empty() && !short_chunk.last_in_para && short_body < whole_body {
                        *self = short;
                        return Ok(Some(short_chunk));
                    }
                }
            }
        }
        let mut current = self
            .ready
            .take()
            .or_else(|| self.raw_chunk(ceiling))
            .ok_or("paragraph has no chunks")?;
        if validate_speech(&format!("{}{}", current.0, current.1)).is_err() {
            return Err("punctuation-only chunk cannot be rendered as speech");
        }
        let mut last = true;
        loop {
            let mut preview = self.clone();
            let Some(next) = preview.raw_chunk(ceiling) else { break };
            if validate_speech(&format!("{}{}", next.0, next.1)).is_err() {
                *self = preview;
                current.1.push_str(&next.0);
                current.1.push_str(&next.1);
            } else {
                last = false;
                break;
            }
        }
        if last {
            self.scan = None;
            self.raw = None;
            self.clause = None;
        }
        let (body, punct) = current;
        Ok(Some(PlannedChunk {
            para: self.paragraph,
            text: format!("{body}{punct}"),
            punct,
            last_in_para: last,
        }))
    }
}
