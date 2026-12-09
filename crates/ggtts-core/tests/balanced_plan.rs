//! #971: a read planned for the batch ([`Profile::balance_rows`]). One row of generation is slower than real time on a
//! phone, so a read the batched scheduler draws is chunked toward one pass of its rows, with a short opener, instead of
//! at the story ceiling alone.

use ggtts_core::options::Options;
use ggtts_core::planning::{balanced_ceiling, StoryPlanner, BALANCE_FLOOR};
use ggtts_core::profile::Profile;
use ggtts_core::text::{plan, PlannedChunk};
use ggtts_qwen3_tts::PROFILE;

/// The profile a batching engine plans with: four rows, a twelve-character opener.
const BATCHING: Profile = Profile {
    balance_rows: 4,
    balance_opening: 12,
    ..PROFILE
};

/// The public story fixture: its title, then five paragraphs.
fn story() -> Vec<String> {
    include_str!("../../ggtts-qwen3-tts/fixtures/story/outing.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

const LINE: &str = "今日天氣幾好，我哋出去行下啦。";

fn texts(chunks: &[PlannedChunk]) -> Vec<&str> {
    chunks.iter().map(|c| c.text.as_str()).collect()
}

fn plan_of(profile: &Profile, paragraphs: &[String]) -> Vec<PlannedChunk> {
    plan(profile, paragraphs, profile.story_ceiling).unwrap()
}

/// The story planner every binding uses gives the same plan as `text::plan` on the same paragraphs.
fn story_planner(profile: Profile, text: &str) -> Vec<PlannedChunk> {
    let mut planner = StoryPlanner::new(profile, text);
    let mut out = Vec::new();
    while let Some(p) = planner.next_paragraph(profile.story_ceiling).unwrap() {
        out.extend(p);
    }
    out
}

#[test]
fn a_profile_that_does_not_balance_plans_as_before() {
    let paragraphs = story();
    let off = Profile {
        balance_rows: 1,
        balance_opening: 12,
        ..PROFILE
    };
    assert_eq!(plan_of(&off, &paragraphs), plan_of(&PROFILE, &paragraphs));
    assert_eq!(
        plan_of(&PROFILE, &[LINE.into()]).len(),
        1,
        "the line is one chunk unbalanced"
    );
}

/// The 15-character line splits at its comma, so one pass draws both clauses together.
#[test]
fn a_short_line_splits_at_its_clause_mark() {
    let got = plan_of(&BATCHING, &[LINE.into()]);
    assert_eq!(texts(&got), ["今日天氣幾好，", "我哋出去行下啦。"]);
    assert_eq!(story_planner(BATCHING, LINE), got);
}

/// The 154-character opening: a short opener, then chunks no longer than one pass needs, every one ending at a mark.
#[test]
fn the_story_start_opens_short_and_is_balanced_without_a_hard_cut() {
    let paragraphs: Vec<String> = story()[1..4].to_vec();
    let before = plan_of(&PROFILE, &paragraphs);
    let got = plan_of(&BATCHING, &paragraphs);
    assert_eq!(texts(&got).concat(), texts(&before).concat(), "the same text, in order");
    assert!(got[0].text.chars().count() <= 13, "a short opener: {:?}", got[0].text);
    assert!(got.len() > 4, "more than one pass: {:?}", texts(&got));
    for c in &got {
        assert!(!c.punct.is_empty(), "no hard cut: {:?}", c.text);
        assert!(c.text.chars().count() <= PROFILE.story_ceiling + 1, "{:?}", c.text);
    }
    assert_eq!(story_planner(BATCHING, &paragraphs.join("\n")), got);
}

/// A long read already fills the rows at the story ceiling: its plan is the one it had (the title is its opener).
#[test]
fn the_whole_story_keeps_its_plan() {
    let paragraphs = story();
    assert_eq!(plan_of(&BATCHING, &paragraphs), plan_of(&PROFILE, &paragraphs));
}

/// A clause longer than the balanced target is kept whole, and the ceiling never falls under the floor.
#[test]
fn the_balanced_ceiling_keeps_clauses_whole_and_respects_the_floor() {
    let text = "從前有一隻好細好細嘅小狐狸仔，佢好鍾意散步。";
    assert_eq!(balanced_ceiling(&PROFILE, text, 45, 4), 14);
    assert_eq!(balanced_ceiling(&PROFILE, "好，好。", 45, 1), BALANCE_FLOOR);
    assert_eq!(
        balanced_ceiling(&PROFILE, text, 10, 4),
        10,
        "never above the ceiling given"
    );
}

/// The options that run a read one chunk at a time turn the balance off; `auto` and `batched` keep it.
#[test]
fn chunk_profile_keeps_the_balance_only_where_the_read_can_batch() {
    let with = |f: &dyn Fn(&mut Options)| {
        let mut o = Options::default();
        f(&mut o);
        o.chunk_profile(&BATCHING).balance_rows
    };
    assert_eq!(with(&|_| {}), 4, "auto");
    assert_eq!(with(&|o| o.render.scheduler = "batched".into()), 4);
    assert_eq!(with(&|o| o.render.scheduler = "overlapped".into()), 0);
    assert_eq!(with(&|o| o.render.scheduler = "sequential".into()), 0);
    assert_eq!(
        with(&|o| o.render.chunk_ceiling = Some(45)),
        0,
        "an explicit ceiling wins"
    );
    assert_eq!(with(&|o| o.render.stream_unit = "frame_all".into()), 0);
}
