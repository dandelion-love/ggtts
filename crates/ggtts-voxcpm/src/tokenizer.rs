//! VoxCPM's text tokenizer: byte-pair encoding over the whole text, then multi-character Chinese tokens split into
//! single characters.
//!
//! The reference tokenizer is a SentencePiece-style BPE: every space becomes `▁`, the text is prefixed with `▁`
//! unless it already starts with one, and the merges run over the whole string. A character that is not in the
//! vocabulary becomes its UTF-8 bytes as `<0xNN>` tokens, or the unknown token when those are absent too. VoxCPM
//! then wraps it: a token that, without its `▁`, is two or more CJK ideographs and is itself in the vocabulary is
//! replaced by its characters, so Chinese text is read one character a step whatever the merges learned.
//!
//! One deliberate difference: the reference reads a control token's spelling in the text (`<s>`, `<|im_end|>`) as
//! that control token. This tokenizer reads it as ordinary characters, so a story's text cannot inject the tokens
//! that start and end audio.
//!
//! The vocabulary and merges are read from the model file (`tokenizer.ggml.tokens`, `tokenizer.ggml.merges`), so the
//! engine needs no second file.

use std::collections::{HashMap, HashSet};

use ggtts_core::gguf_meta::{Header, Kv};

use crate::layout::Refusal;

const KEY_TOKENS: &str = "tokenizer.ggml.tokens";
const KEY_MERGES: &str = "tokenizer.ggml.merges";
const KEY_UNKNOWN: &str = "tokenizer.ggml.unknown_token_id";
const TYPE_U32: u32 = 4;
const TYPE_STRING: u32 = 8;
const TYPE_ARRAY: u32 = 9;

/// The word-start mark the normalizer writes for the start of the text and for each space.
pub const WORD_START: char = '\u{2581}';

/// The token that ends the text and starts the audio, appended to every request's text tokens.
pub const AUDIO_START: u32 = 101;
/// The token that opens a reference clip placed ahead of the text (VoxCPM2).
pub const REF_AUDIO_START: u32 = 103;
/// The token that closes it.
pub const REF_AUDIO_END: u32 = 104;
/// The token that ends the audio of a continued clip.
pub const AUDIO_END: u32 = 102;
/// The tokens around a reference clip's audio.
pub const REFERENCE_START: u32 = 103;
pub const REFERENCE_END: u32 = 104;

/// A loaded tokenizer.
#[derive(Debug, Clone)]
pub struct Tokenizer {
    ids: HashMap<String, u32>,
    /// `(left, right)` to `(rank, merged)`: a lower rank merges first.
    merges: HashMap<(u32, u32), (u32, u32)>,
    unknown: u32,
    /// The tokens that are two or more CJK ideographs.
    multichar: HashSet<String>,
    tokens: Vec<String>,
}

fn strings(header: &Header, key: &str) -> Result<Vec<String>, Refusal> {
    let kv: &Kv = header
        .kv
        .iter()
        .find(|k| k.key == key)
        .ok_or_else(|| Refusal::MissingKey { key: key.to_string() })?;
    let bad = |why: &str| Refusal::BadKey {
        key: key.to_string(),
        why: why.to_string(),
    };
    if kv.ty != TYPE_ARRAY || kv.raw.len() < 12 {
        return Err(bad("it is not an array"));
    }
    if u32::from_le_bytes(kv.raw[..4].try_into().unwrap()) != TYPE_STRING {
        return Err(bad("it is not an array of strings"));
    }
    let n = u64::from_le_bytes(kv.raw[4..12].try_into().unwrap());
    let mut at = 12usize;
    let mut out = Vec::new();
    for _ in 0..n {
        let len = kv
            .raw
            .get(at..at + 8)
            .map(|b| u64::from_le_bytes(b.try_into().unwrap()) as usize)
            .ok_or_else(|| bad("it ends early"))?;
        at += 8;
        let bytes = at
            .checked_add(len)
            .and_then(|end| kv.raw.get(at..end))
            .ok_or_else(|| bad("it ends early"))?;
        at += len;
        out.push(String::from_utf8(bytes.to_vec()).map_err(|_| bad("it holds a string that is not UTF-8"))?);
    }
    Ok(out)
}

fn is_cjk(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c)
}

impl Tokenizer {
    /// Build a tokenizer from its tokens (the index is the id), its merges (`"left right"`, the first merging
    /// first) and its unknown token's id.
    pub fn new(tokens: Vec<String>, merges: &[String], unknown: u32) -> Result<Self, String> {
        if unknown as usize >= tokens.len() {
            return Err(format!(
                "the unknown token's id {unknown} is past the {} tokens",
                tokens.len()
            ));
        }
        let mut ids = HashMap::with_capacity(tokens.len());
        for (i, t) in tokens.iter().enumerate() {
            // The first id wins, as in the reference's vocabulary map.
            ids.entry(t.clone()).or_insert(i as u32);
        }
        let mut table = HashMap::with_capacity(merges.len());
        for (rank, line) in merges.iter().enumerate() {
            // A token never holds a space (the normalizer turns each into the word-start mark), so the one space
            // of a merge line parts its two sides.
            let pair = line.split_once(' ').and_then(|(l, r)| {
                let merged = format!("{l}{r}");
                Some((*ids.get(l)?, *ids.get(r)?, *ids.get(&merged)?))
            });
            let (l, r, merged) =
                pair.ok_or_else(|| format!("merge {rank} ({line:?}) names a token not in the vocabulary"))?;
            table.entry((l, r)).or_insert((rank as u32, merged));
        }
        let multichar = tokens
            .iter()
            .filter(|t| t.chars().count() >= 2 && t.chars().all(is_cjk))
            .cloned()
            .collect();
        Ok(Tokenizer {
            ids,
            merges: table,
            unknown,
            multichar,
            tokens,
        })
    }

    /// Read the tokenizer a model file carries.
    pub fn from_header(header: &Header) -> Result<Self, Refusal> {
        let tokens = strings(header, KEY_TOKENS)?;
        let merges = strings(header, KEY_MERGES)?;
        let unknown = header
            .kv
            .iter()
            .find(|k| k.key == KEY_UNKNOWN)
            .filter(|k| k.ty == TYPE_U32 && k.raw.len() == 4)
            .map(|k| u32::from_le_bytes(k.raw[..4].try_into().unwrap()))
            .ok_or_else(|| Refusal::MissingKey {
                key: KEY_UNKNOWN.to_string(),
            })?;
        Self::new(tokens, &merges, unknown).map_err(|why| Refusal::BadKey {
            key: KEY_MERGES.to_string(),
            why,
        })
    }

    /// How many tokens the vocabulary holds.
    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    /// The token with id `id`.
    pub fn token(&self, id: u32) -> Option<&str> {
        self.tokens.get(id as usize).map(String::as_str)
    }

    /// The ids of one character before any merge: itself, else its bytes, else the unknown token.
    fn char_ids(&self, c: char, out: &mut Vec<u32>) {
        let mut buf = [0u8; 4];
        let s = c.encode_utf8(&mut buf);
        if let Some(id) = self.ids.get(&*s) {
            out.push(*id);
            return;
        }
        let bytes: Option<Vec<u32>> = s
            .bytes()
            .map(|b| self.ids.get(&format!("<0x{b:02X}>")).copied())
            .collect();
        match bytes {
            Some(ids) => out.extend(ids),
            // Unknown tokens in a row are fused into one.
            None if out.last() == Some(&self.unknown) => {}
            None => out.push(self.unknown),
        }
    }

    /// The byte-pair encoding of `text`, before the Chinese split: the reference's base tokenizer.
    pub fn bpe(&self, text: &str) -> Vec<u32> {
        let mut word = Vec::new();
        // The text gets a word start unless it opens with a space, which is one already. An empty text has none.
        if !text.is_empty() && !text.starts_with(' ') {
            self.char_ids(WORD_START, &mut word);
        }
        for c in text.chars() {
            self.char_ids(if c == ' ' { WORD_START } else { c }, &mut word);
        }
        loop {
            // The lowest-ranked pair merges first; of equal ranks, the leftmost.
            let best = word
                .windows(2)
                .enumerate()
                .filter_map(|(i, w)| self.merges.get(&(w[0], w[1])).map(|(rank, merged)| (*rank, i, *merged)))
                .min();
            let Some((_, i, merged)) = best else { break };
            word[i] = merged;
            word.remove(i + 1);
        }
        word
    }

    /// The ids VoxCPM reads `text` as: the byte-pair encoding, with each multi-character Chinese token replaced by
    /// its characters. Nothing is added at either end.
    pub fn encode(&self, text: &str) -> Vec<u32> {
        let mut out = Vec::new();
        for id in self.bpe(text) {
            let token = &self.tokens[id as usize];
            let clean: String = token.chars().filter(|c| *c != WORD_START).collect();
            match self.multichar.contains(&clean) {
                true => {
                    let mut buf = [0u8; 4];
                    out.extend(
                        clean
                            .chars()
                            .map(|c| *self.ids.get(&*c.encode_utf8(&mut buf)).unwrap_or(&self.unknown)),
                    );
                }
                false => out.push(id),
            }
        }
        out
    }

    /// The text tokens of a request: [`Self::encode`], then [`AUDIO_START`].
    pub fn request(&self, text: &str) -> Vec<u32> {
        let mut ids = self.encode(text);
        ids.push(AUDIO_START);
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> Tokenizer {
        let tokens: Vec<String> = [
            "<unk>",
            "▁",
            "a",
            "b",
            "c",
            "ab",
            "abc",
            "▁ab",
            "你",
            "好",
            "你好",
            "▁你好",
            "世",
            "界",
            "世界",
            "<0xC3>",
            "<0xA9>",
            "bc",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        // Rank order matters: "a b" merges before "b c", so "abc" is reached through "ab".
        let merges: Vec<String> = ["a b", "ab c", "▁ ab", "你 好", "▁ 你好", "世 界", "b c"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        Tokenizer::new(tokens, &merges, 0).unwrap()
    }

    fn names(t: &Tokenizer, ids: &[u32]) -> Vec<String> {
        ids.iter().map(|i| t.token(*i).unwrap().to_string()).collect()
    }

    #[test]
    fn merges_run_in_rank_order_over_the_whole_text() {
        let t = tiny();
        // "▁abc": "a b" (rank 0) first, then "ab c" (rank 1); "▁ ab" (rank 2) no longer applies.
        assert_eq!(names(&t, &t.bpe("abc")), ["▁", "abc"]);
        assert_eq!(names(&t, &t.bpe("ab")), ["▁ab"]);
        // A space is a word start, and merges cross nothing but what the table allows.
        assert_eq!(names(&t, &t.bpe("ab ab")), ["▁ab", "▁ab"]);
        // "b c" (rank 6) applies only where "a b" has not taken the b.
        assert_eq!(names(&t, &t.bpe("cbc")), ["▁", "c", "bc"]);
    }

    #[test]
    fn a_character_outside_the_vocabulary_becomes_its_bytes_or_one_unknown() {
        let t = tiny();
        assert_eq!(names(&t, &t.bpe("aéb")), ["▁", "a", "<0xC3>", "<0xA9>", "b"]);
        // "z" has no token and no byte tokens; a run of them is one unknown token.
        assert_eq!(names(&t, &t.bpe("azzzb")), ["▁", "a", "<unk>", "b"]);
    }

    #[test]
    fn multi_character_chinese_tokens_are_split_and_lose_their_word_start() {
        let t = tiny();
        assert_eq!(names(&t, &t.bpe("你好世界")), ["▁你好", "世界"]);
        assert_eq!(names(&t, &t.encode("你好世界")), ["你", "好", "世", "界"]);
        // A token that is not all ideographs is kept whole.
        assert_eq!(names(&t, &t.encode("ab你")), ["▁ab", "你"]);
        assert_eq!(t.request("你").last(), Some(&AUDIO_START));
    }

    #[test]
    fn the_word_start_is_added_once_and_never_to_an_empty_text() {
        let t = tiny();
        assert!(t.encode("").is_empty());
        assert_eq!(t.request(""), [AUDIO_START]);
        // A leading space is the word start; it is not doubled.
        assert_eq!(names(&t, &t.bpe(" ab")), ["▁ab"]);
        assert_eq!(names(&t, &t.bpe(" ")), ["▁"]);
        assert_eq!(names(&t, &t.bpe("  ab")), ["▁", "▁ab"]);
    }

    #[test]
    fn a_merge_that_names_a_missing_token_is_refused() {
        let tokens: Vec<String> = ["<unk>", "a", "b"].iter().map(|s| s.to_string()).collect();
        let err = Tokenizer::new(tokens.clone(), &["a b".to_string()], 0).unwrap_err();
        assert!(err.contains("merge 0"), "{err}");
        assert!(Tokenizer::new(tokens, &[], 9).unwrap_err().contains("unknown token"));
    }
}
