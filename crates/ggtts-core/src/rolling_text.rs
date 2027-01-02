//! Experimental incremental clause cursor; not a release path.
use crate::profile::Profile;
use crate::text::{
    is_strip_space, punctuation, spaced, spaced_end, spaced_opening, split_mark, word_cut, PlannedChunk,
};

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
    fn take(&mut self, n: usize, cancel: Option<&crate::cancel::CancelSignal>) -> Option<String> {
        let mut out = String::new();
        let rest = &self.prefix[self.prefix_offset..];
        let from_prefix = self.prefix_chars.min(n);
        let split = prefix_bytes(rest, from_prefix, cancel)?;
        out.push_str(&rest[..split]);
        self.prefix_offset += split;
        self.prefix_chars -= from_prefix;
        let remaining = n - from_prefix;
        let split = prefix_bytes(self.body, remaining, cancel)?;
        out.push_str(&self.body[..split]);
        self.body = &self.body[split..];
        self.chars -= n;
        Some(out)
    }
}

fn prefix_bytes(text: &str, n: usize, cancel: Option<&crate::cancel::CancelSignal>) -> Option<usize> {
    for (i, (at, _)) in text.char_indices().enumerate() {
        if i.is_multiple_of(1024) && cancel.is_some_and(|signal| signal.is_cancelled()) {
            return None;
        }
        if i == n {
            return Some(at);
        }
    }
    if cancel.is_some_and(|signal| signal.is_cancelled()) {
        None
    } else {
        Some(text.len())
    }
}

/// Borrowed document cursor; lookahead never commits the next speech chunk.
#[derive(Clone)]
pub struct RollingText<'a> {
    profile: Profile,
    cancel: Option<crate::cancel::CancelSignal>,
    #[cfg(test)]
    scan_hook: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    remaining: &'a str,
    scan: Option<&'a str>,
    raw: Option<(&'a str, String)>,
    clause: Option<Clause<'a>>,
    ready: Option<(String, String)>,
    paragraph: usize,
    next_paragraph: usize,
    /// The current paragraph is in a script that puts spaces between words.
    spaced: bool,
}
impl<'a> RollingText<'a> {
    pub fn new(profile: Profile, text: &'a str) -> Self {
        Self {
            profile,
            cancel: None,
            #[cfg(test)]
            scan_hook: None,
            remaining: text,
            scan: None,
            raw: None,
            clause: None,
            ready: None,
            paragraph: 0,
            next_paragraph: 0,
            spaced: false,
        }
    }
    pub(crate) fn set_cancel(&mut self, cancel: Option<crate::cancel::CancelSignal>) {
        self.cancel = cancel;
    }
    fn cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(|signal| signal.is_cancelled())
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
            || self.remaining.chars().any(|ch| !is_strip_space(ch) || self.cancelled())
    }
    fn count_checked(&self, text: &str) -> Option<usize> {
        let mut count = 0usize;
        for _ in text.chars() {
            if count.is_multiple_of(1024) && self.cancelled() {
                return None;
            }
            count += 1;
        }
        if self.cancelled() {
            None
        } else {
            Some(count)
        }
    }
    fn ends_sentence_checked(&self, text: &str) -> Option<bool> {
        for (i, ch) in text.chars().enumerate() {
            if i.is_multiple_of(1024) && self.cancelled() {
                return None;
            }
            if self.profile.sentence_end_marks.contains(&ch) {
                return Some(true);
            }
        }
        if self.cancelled() {
            None
        } else {
            Some(false)
        }
    }
    fn trim_checked<'b>(&self, text: &'b str) -> Result<&'b str, &'static str> {
        let mut start = text.len();
        for (i, (at, ch)) in text.char_indices().enumerate() {
            if i.is_multiple_of(1024) && self.cancelled() {
                return Err("planning cancelled");
            }
            if !is_strip_space(ch) {
                start = at;
                break;
            }
        }
        if start == text.len() {
            return Ok("");
        }
        let mut end = start;
        for (i, (at, ch)) in text.char_indices().rev().enumerate() {
            if i.is_multiple_of(1024) && self.cancelled() {
                return Err("planning cancelled");
            }
            if !is_strip_space(ch) {
                end = at + ch.len_utf8();
                break;
            }
        }
        Ok(&text[start..end])
    }
    fn validate_checked(&self, text: &str) -> Result<(), &'static str> {
        let mut first = true;
        for (i, ch) in text.chars().enumerate() {
            if i.is_multiple_of(1024) && self.cancelled() {
                return Err("planning cancelled");
            }
            if is_strip_space(ch) {
                continue;
            }
            if first {
                first = false;
                if !punctuation(ch) {
                    return Ok(());
                }
            } else if !punctuation(ch) {
                return Ok(());
            }
        }
        if first {
            Ok(())
        } else {
            Err("punctuation-only input cannot be rendered as speech")
        }
    }
    fn load(&mut self) -> Result<bool, &'static str> {
        if self.scan.is_some() || self.raw.is_some() || self.clause.is_some() || self.ready.is_some() {
            return Ok(true);
        }
        while !self.remaining.is_empty() {
            let mut end = self.remaining.len();
            let mut after = end;
            for (i, (at, ch)) in self.remaining.char_indices().enumerate() {
                if i.is_multiple_of(1024) && self.cancelled() {
                    return Err("planning cancelled");
                }
                if ch == '\n' {
                    end = at;
                    after = at + 1;
                    break;
                }
            }
            let line = self.trim_checked(&self.remaining[..end])?;
            let rest = &self.remaining[after..];
            if line.is_empty() {
                self.remaining = rest;
                continue;
            }
            self.validate_checked(line)?;
            self.remaining = rest;
            self.scan = Some(line);
            self.paragraph = self.next_paragraph;
            self.next_paragraph += 1;
            return Ok(true);
        }
        Ok(false)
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
        if self.cancelled() {
            return None;
        }
        let signal = self.cancel.as_ref();
        let mut visited = 0usize;
        let found = text.char_indices().find(|(_, c)| {
            visited += 1;
            #[cfg(test)]
            if visited == 1024 {
                if let Some(hook) = &self.scan_hook {
                    hook();
                }
            }
            (visited.is_multiple_of(1024) && signal.is_some_and(|s| s.is_cancelled()))
                || self.profile.split_marks.contains(c)
        });
        if self.cancelled() {
            return None;
        }
        if let Some((at, ch)) = found {
            self.scan = Some(&text[at + ch.len_utf8()..]);
            Some((self.trim_checked(&text[..at]).ok()?, ch.to_string()))
        } else {
            self.scan = None;
            let body = self.trim_checked(text).ok()?;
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
        let prefix_chars = self.count_checked(&prefix)?;
        let chars = prefix_chars + self.count_checked(body)?;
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
            let ahead: Vec<char> = part.prefix[part.prefix_offset..]
                .chars()
                .chain(part.body.chars())
                .take(ceiling + 1)
                .collect();
            let body = part.take(word_cut(&ahead, ceiling), self.cancel.as_ref())?;
            self.clause = Some(part);
            return Some((body, String::new()));
        }
        let count = part.chars;
        let mut current = part.take(count, self.cancel.as_ref())?;
        let mut mark = part.mark.to_string();
        while let Some(mut next) = self.clause() {
            let can_merge = self.count_checked(&current)? + next.chars + self.count_checked(&mark)?.max(1) <= ceiling
                && !(self.profile.split_at_sentence_end && self.ends_sentence_checked(&mark)?);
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
            current.push_str(&next.take(count, self.cancel.as_ref())?);
            mark = next.mark.to_string();
        }
        Some((current, mark))
    }
    pub fn next(&mut self, ceiling: usize, opening: Option<usize>) -> Result<Option<PlannedChunk>, &'static str> {
        if self.cancelled() {
            return Err("planning cancelled");
        }
        let mut candidate = self.clone();
        let result = candidate.next_in_place(ceiling, opening);
        if self.cancelled() {
            return Err("planning cancelled");
        }
        let result = result?;
        *self = candidate;
        Ok(result)
    }
    fn next_in_place(&mut self, ceiling: usize, opening: Option<usize>) -> Result<Option<PlannedChunk>, &'static str> {
        if ceiling == 0 {
            return Err("the chunk ceiling must be at least 1");
        }
        let fresh = self.scan.is_none() && self.raw.is_none() && self.clause.is_none() && self.ready.is_none();
        if !self.load()? {
            return Ok(None);
        }
        if fresh {
            self.spaced = self.scan.is_some_and(spaced);
        }
        if let Some(line) = self.scan.filter(|_| self.spaced) {
            let whole = spaced_end(&self.profile, line, ceiling);
            let end = opening
                // A paragraph that fits one chunk stays whole, as in an offline plan. Further on, a short chunk is
                // wanted to come back from a gap, also where the rest would fit one.
                .filter(|&n| n > 0 && n < ceiling && !(fresh && line[whole..].trim().is_empty()))
                .and_then(|n| spaced_opening(line, n))
                .filter(|&end| end < whole)
                .unwrap_or(whole);
            let (body, punct) = split_mark(self.trim_checked(&line[..end])?);
            let rest = self.trim_checked(&line[end..])?;
            self.scan = (!rest.is_empty()).then_some(rest);
            return Ok(Some(PlannedChunk {
                para: self.paragraph,
                text: format!("{body}{punct}"),
                punct,
                last_in_para: rest.is_empty(),
            }));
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
                let body_len = self.count_checked(&first_short.text).ok_or("planning cancelled")?
                    - self.count_checked(&first_short.punct).ok_or("planning cancelled")?;
                let whole_body_len = self.count_checked(&first_whole.text).ok_or("planning cancelled")?
                    - self.count_checked(&first_whole.punct).ok_or("planning cancelled")?;
                if !first_short.punct.is_empty()
                    && !first_short.last_in_para
                    && !first_whole.last_in_para
                    && body_len < whole_body_len
                {
                    let mut taken = 0usize;
                    for (i, ch) in first_short.text.chars().enumerate() {
                        if i.is_multiple_of(1024) && self.cancelled() {
                            return Err("planning cancelled");
                        }
                        if self.profile.split_marks.contains(&ch) {
                            taken += 1;
                        }
                    }
                    let mut seen = 0usize;
                    let mut found = None;
                    for (i, (at, mark)) in line.char_indices().enumerate() {
                        if i.is_multiple_of(1024) && self.cancelled() {
                            return Err("planning cancelled");
                        }
                        if self.profile.split_marks.contains(&mark) {
                            seen += 1;
                            if seen == taken {
                                found = Some((at, mark));
                                break;
                            }
                        }
                    }
                    if let Some((at, mark)) = found {
                        let end = at + mark.len_utf8();
                        let rest = &line[end..];
                        if self.trim_checked(&line[..end])? == first_short.text && self.validate_checked(rest).is_ok() {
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
                    let short_body = self.count_checked(&short_chunk.text).ok_or("planning cancelled")?
                        - self.count_checked(&short_chunk.punct).ok_or("planning cancelled")?;
                    let whole_body = self.count_checked(&whole_chunk.text).ok_or("planning cancelled")?
                        - self.count_checked(&whole_chunk.punct).ok_or("planning cancelled")?;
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
        if self.validate_checked(&format!("{}{}", current.0, current.1)).is_err() {
            return Err("punctuation-only chunk cannot be rendered as speech");
        }
        let mut last = true;
        loop {
            let mut preview = self.clone();
            let Some(next) = preview.raw_chunk(ceiling) else { break };
            if self.validate_checked(&format!("{}{}", next.0, next.1)).is_err() {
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

#[cfg(test)]
mod cancellation_tests {
    use super::RollingText;
    use crate::cancel::CancelSignal;
    use std::sync::Arc;

    fn test_profile() -> crate::profile::Profile {
        crate::profile::Profile {
            name: "test",
            protocol: "test",
            story_ceiling: 45,
            passage_ceiling: 45,
            min_chunk_chars: 1,
            split_marks: &['，', '。'],
            unmarked_joiner: '，',
            split_at_sentence_end: false,
            sentence_end_marks: &['。'],
            first_chunk_ceiling: 0,
            balance_rows: 0,
            balance_opening: 0,
            stream_rate: crate::planning::StreamRate::UNKNOWN,
            redraw: 0,
            redraw_on: None,
            edge_s: 0.0,
            top_db: 40.0,
            runaway_spc: 1.0,
            silent_spc: 0.0,
            silence_floor: None,
            pauses: &[],
            default_pause_s: 0.0,
            para_extra_s: 0.0,
            hold_clause_s: 0.0,
            hold_sentence_s: 0.0,
            objectives: crate::planning::Objectives::DEFAULT,
            target_rms_db: -20.0,
            level_floor: 0.001,
            clip: 1.0,
        }
    }

    #[test]
    fn cancellation_during_split_search_keeps_cursor_uncommitted() {
        let text = format!("{}，尾。", "甲".repeat(10_000));
        let mut cursor = RollingText::new(test_profile(), &text);
        let signal = CancelSignal::new();
        cursor.set_cancel(Some(signal.clone()));
        let on_scan = signal.clone();
        cursor.scan_hook = Some(Arc::new(move || on_scan.cancel()));
        assert!(cursor.next(45, None).is_err());
        assert!(signal.is_cancelled());
        assert_eq!(cursor.remaining, text);
        assert!(cursor.scan.is_none());
        cursor.set_cancel(None);
        cursor.scan_hook = None;
        let actual = cursor.next(45, None).unwrap().unwrap();
        let mut baseline = RollingText::new(test_profile(), &text);
        assert_eq!(actual, baseline.next(45, None).unwrap().unwrap());
    }
}
