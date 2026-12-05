//! `first_chunk_ceiling` (#863): a story's first chunk closes at the last clause mark within the first ceiling, so the
//! first piece is short; the rest of the first paragraph is chunked at the story ceiling. A first clause longer than
//! the first ceiling, a one-chunk paragraph and the option off plan exactly as without it.

use ggtts_core::options::Options;
use ggtts_core::profile::Profile;
use ggtts_core::text::{chunk, first_chunks, plan};
use ggtts_qwen3_tts::PROFILE;

/// A 56-character first paragraph: two short clauses, then clauses up to the 45 ceiling.
const OPENING: &str =
    "從前有一隻狐狸，佢好肚餓，行咗成日都搵唔到嘢食，最後喺葡萄園見到一串好靚嘅葡萄，佢跳咗好多次都摘唔到。";

fn first(n: usize) -> Profile {
    Profile {
        first_chunk_ceiling: n,
        ..PROFILE
    }
}

fn joined(chunks: &[(String, String)]) -> String {
    chunks.iter().map(|(b, m)| format!("{b}{m}")).collect()
}

#[test]
fn the_first_chunk_closes_at_the_last_mark_within_the_first_ceiling() {
    let usual = chunk(&PROFILE, OPENING, PROFILE.story_ceiling).unwrap();
    let got = first_chunks(&first(12), OPENING, PROFILE.story_ceiling).unwrap();
    // "從前有一隻狐狸，佢好肚餓，": two clauses, 12 characters with the joining mark, within 12.
    assert_eq!(got[0], ("從前有一隻狐狸，佢好肚餓".to_string(), "，".to_string()));
    assert!(got[0].0.chars().count() < usual[0].0.chars().count());
    // Nothing added or lost; the rest is chunked at the story ceiling.
    assert_eq!(joined(&got), joined(&usual));
    let rest = &OPENING["從前有一隻狐狸，佢好肚餓，".len()..];
    assert_eq!(got[1..], chunk(&PROFILE, rest, PROFILE.story_ceiling).unwrap()[..]);
    assert!(got.iter().all(|(b, _)| b.chars().count() <= PROFILE.story_ceiling));
}

#[test]
fn a_first_clause_longer_than_the_first_ceiling_is_read_whole_as_without_it() {
    // The first clause is 7 characters: a first ceiling of 5 would hard-cut it, so the usual plan stands.
    let usual = chunk(&PROFILE, OPENING, PROFILE.story_ceiling).unwrap();
    assert_eq!(first_chunks(&first(5), OPENING, PROFILE.story_ceiling).unwrap(), usual);
}

#[test]
fn a_one_chunk_text_the_option_off_and_a_first_ceiling_at_or_over_the_ceiling_are_unchanged() {
    let one = "今日天氣幾好，我哋出去行下啦。";
    assert_eq!(
        first_chunks(&first(8), one, PROFILE.story_ceiling).unwrap(),
        chunk(&PROFILE, one, PROFILE.story_ceiling).unwrap()
    );
    for n in [0, PROFILE.story_ceiling, PROFILE.story_ceiling + 10] {
        assert_eq!(
            first_chunks(&first(n), OPENING, PROFILE.story_ceiling).unwrap(),
            chunk(&PROFILE, OPENING, PROFILE.story_ceiling).unwrap(),
            "{n}"
        );
    }
}

#[test]
fn only_the_first_paragraph_is_affected_and_its_flags_hold() {
    let paragraphs = vec![OPENING.to_string(), OPENING.to_string()];
    let p = first(12);
    let got = plan(&p, &paragraphs, p.story_ceiling).unwrap();
    let usual = plan(&PROFILE, &paragraphs, PROFILE.story_ceiling).unwrap();
    // The 39-character usual first chunk becomes 12 + 26; the rest re-merges, so the count is the same here.
    assert_eq!(got.len(), usual.len());
    assert_eq!(got[0].text, "從前有一隻狐狸，佢好肚餓，");
    assert!(!got[0].last_in_para && got[0].para == 0);
    let second: Vec<_> = got.iter().filter(|c| c.para == 1).collect();
    let usual_second: Vec<_> = usual.iter().filter(|c| c.para == 1).collect();
    assert_eq!(second, usual_second);
    assert_eq!(got.iter().filter(|c| c.last_in_para).count(), 2);
}

#[test]
fn the_render_option_sets_the_profile_and_is_off_by_default() {
    let mut o = Options::default();
    assert_eq!(o.chunk_profile(&PROFILE).first_chunk_ceiling, 0);
    o.render.first_chunk_ceiling = Some(12);
    assert_eq!(o.chunk_profile(&PROFILE).first_chunk_ceiling, 12);
}
