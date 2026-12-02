//! `split_at_sentence_end` (#618 AC3): with it, no chunk holds a sentence end followed by more text, no character is
//! added or lost, and a full stop inside a number does not split. Without it, the chunker is unchanged.

use ggtts_core::options::Options;
use ggtts_core::profile::Profile;
use ggtts_core::text::{chunk, ends_sentence, plan};
use ggtts_qwen3_tts::{PROFILE, PROFILE_0B6};

const PARAGRAPHS: &[&str] = &[
    "今日好熱。我哋去游水！你嚟唔嚟？",
    "佢話三點五分到，結果遲咗。我等咗好耐，好嬲。",
    "價錢係3.5蚊。好平！",
    "「真係？」佢問。我話係。",
    "一。二。三。四。五。六。七。八。九。十。",
    "冇句號嘅一段字，淨係有逗號，一直講落去，講到好長好長都未停，仲講緊。",
];

fn split() -> Profile {
    Profile {
        split_at_sentence_end: true,
        ..PROFILE
    }
}

/// What a listener hears: every chunk's text and mark, joined, with the joiner the merge inserted in place of a
/// mark. A merge keeps the first clause's own mark, so the characters of the input, less whitespace at clause
/// edges, come back in order.
fn rejoined(chunks: &[(String, String)]) -> String {
    chunks.iter().map(|(b, m)| format!("{b}{m}")).collect()
}

fn no_space(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

#[test]
fn every_sentence_end_closes_its_chunk_and_no_character_is_added_or_lost() {
    let p = split();
    for text in PARAGRAPHS {
        let got = chunk(&p, text, p.story_ceiling).unwrap();
        assert_eq!(no_space(&rejoined(&got)), no_space(text), "{text}");
        for (body, mark) in &got {
            // No sentence end inside a chunk's body: a body never carries one of the marks.
            assert!(
                !body.chars().any(|c| p.sentence_end_marks.contains(&c)),
                "{text}: chunk {body:?}{mark:?} holds a sentence end followed by more text"
            );
            assert!(body.chars().count() <= p.story_ceiling);
        }
    }
}

#[test]
fn a_planted_merge_is_caught() {
    // Without the rule, the 1.7B profile merges whole sentences: the same check must fail on it, or it proves nothing.
    let merged = chunk(&PROFILE, PARAGRAPHS[0], PROFILE.story_ceiling).unwrap();
    assert!(
        merged
            .iter()
            .any(|(body, _)| body.chars().any(|c| PROFILE.sentence_end_marks.contains(&c))),
        "the 1.7B profile should merge sentences: {merged:?}"
    );
    let split = chunk(&split(), PARAGRAPHS[0], PROFILE.story_ceiling).unwrap();
    assert_eq!(
        split,
        vec![
            ("今日好熱".to_string(), "。".to_string()),
            ("我哋去游水".to_string(), "！".to_string()),
            ("你嚟唔嚟".to_string(), "？".to_string()),
        ]
    );
}

#[test]
fn clauses_within_a_sentence_still_merge() {
    let got = chunk(&split(), PARAGRAPHS[1], PROFILE.story_ceiling).unwrap();
    assert_eq!(
        got,
        vec![
            ("佢話三點五分到，結果遲咗".to_string(), "。".to_string()),
            ("我等咗好耐，好嬲".to_string(), "。".to_string()),
        ]
    );
}

#[test]
fn a_full_stop_inside_a_number_does_not_split() {
    let got = chunk(&split(), PARAGRAPHS[2], PROFILE.story_ceiling).unwrap();
    assert_eq!(
        got,
        vec![
            ("價錢係3.5蚊".to_string(), "。".to_string()),
            ("好平".to_string(), "！".to_string()),
        ]
    );
    assert!(!PROFILE.split_marks.contains(&'.') && !ends_sentence(&PROFILE, "."));
}

#[test]
fn the_rule_off_leaves_the_chunker_unchanged() {
    // The 1.7B's profile and an explicit `false` plan identically, chunk for chunk.
    let off = Profile {
        split_at_sentence_end: false,
        ..PROFILE_0B6
    };
    let paragraphs: Vec<String> = PARAGRAPHS.iter().map(|s| s.to_string()).collect();
    assert_eq!(
        plan(&off, &paragraphs, off.story_ceiling).unwrap(),
        plan(&PROFILE, &paragraphs, PROFILE.story_ceiling).unwrap()
    );
}

#[test]
fn the_options_override_the_model_profile() {
    let unset = Options::from_json("{}").unwrap();
    assert_eq!(unset.chunk_profile(&PROFILE_0B6), PROFILE_0B6);
    let set = Options::from_json(r#"{"render": {"chunk_ceiling": 12, "split_at_sentence_end": false}}"#).unwrap();
    let p = set.chunk_profile(&PROFILE_0B6);
    assert_eq!((p.story_ceiling, p.split_at_sentence_end), (12, false));
    let on = Options::from_json(r#"{"render": {"split_at_sentence_end": true}}"#).unwrap();
    assert!(on.chunk_profile(&PROFILE).split_at_sentence_end);
}

#[test]
fn the_flags_set_the_rule_either_way() {
    let args = |a: &[&str]| Options::from_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
    assert_eq!(
        args(&["--split-at-sentence-end"]).render.split_at_sentence_end,
        Some(true)
    );
    assert_eq!(
        args(&["--no-split-at-sentence-end"]).render.split_at_sentence_end,
        Some(false)
    );
    assert_eq!(args(&[]).render.split_at_sentence_end, None);
    // The merged arm on a model whose profile splits: --no-split-at-sentence-end turns the rule off.
    let off = args(&["--no-split-at-sentence-end"]).chunk_profile(&PROFILE_0B6);
    assert!(!off.split_at_sentence_end);
    // Only a three-state boolean has a negative spelling.
    assert!(Options::from_args(&["--no-offline".to_string()]).is_err());
}

#[test]
fn a_ceiling_below_one_is_refused_by_name() {
    for bad in ["0", "-3"] {
        let e = Options::from_json(&format!(r#"{{"render": {{"chunk_ceiling": {bad}}}}}"#))
            .unwrap_err()
            .to_string();
        assert!(e.contains("render.chunk_ceiling"), "{bad}: {e}");
    }
    let e = Options::from_args(&["--chunk-ceiling".into(), "0".into()])
        .unwrap_err()
        .to_string();
    assert!(e.contains("chunk_ceiling") || e.contains("--chunk-ceiling"), "{e}");
}

#[test]
fn planned_boundary_distinguishes_sentence_paragraph_and_ambiguous_cuts() {
    let p = split();
    let paragraphs = vec!["甲乙丙丁戊己庚辛。短句！".to_string(), "無標點".to_string()];
    let chunks = plan(&p, &paragraphs, 4).unwrap();
    let flags: Vec<_> = chunks.iter().map(|c| c.boundary(&p)).collect();
    assert_eq!(
        flags
            .iter()
            .map(|b| (b.sentence_end, b.paragraph_end))
            .collect::<Vec<_>>(),
        vec![(false, false), (true, false), (true, true), (false, true)]
    );
    assert!(!ends_sentence(&p, "."));
}

#[test]
fn exact_seed_plan_does_not_claim_a_sentence_boundary() {
    let chunks = ggtts_core::pipeline::exact::chunks("句子。").unwrap();
    let boundary = chunks[0].boundary(&PROFILE);
    assert!(!boundary.sentence_end);
    assert!(boundary.paragraph_end);
}

#[test]
fn qwen_default_and_override_produce_different_actual_planned_boundaries() {
    let text = vec!["今日好熱。我哋去游水！你嚟唔嚟？".to_string()];
    let default = plan(&PROFILE, &text, PROFILE.story_ceiling).unwrap();
    assert_eq!(default.len(), 1, "default 1.7B profile merges these sentences");
    assert!(default[0].boundary(&PROFILE).sentence_end);
    let options = Options::from_json(r#"{"render":{"split_at_sentence_end":true}}"#).unwrap();
    let enabled = options.chunk_profile(&PROFILE);
    let split = plan(&enabled, &text, enabled.story_ceiling).unwrap();
    assert_eq!(split.len(), 3);
    assert!(split.iter().all(|c| c.boundary(&enabled).sentence_end));
    assert_eq!(
        split
            .iter()
            .map(|c| c.boundary(&enabled).paragraph_end)
            .collect::<Vec<_>>(),
        vec![false, false, true]
    );
}
