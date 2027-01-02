use ggtts_core::planning::ParagraphPlanner;
use ggtts_core::text::{plan, PlannedChunk};
use ggtts_qwen3_tts::PROFILE;

#[test]
fn incremental_paragraphs_preserve_positions_after_a_rejected_input() {
    let mut planner = ParagraphPlanner::new(PROFILE, 45);
    let first = planner.plan_next("你好。").unwrap();
    assert_eq!(
        first,
        vec![PlannedChunk {
            para: 0,
            text: "你好。".into(),
            punct: "。".into(),
            last_in_para: true
        }]
    );
    assert!(planner.plan_next("。！？").is_err());
    let second = planner.plan_next("世界！").unwrap();
    assert_eq!(
        second,
        vec![PlannedChunk {
            para: 1,
            text: "世界！".into(),
            punct: "！".into(),
            last_in_para: true
        }]
    );
    assert_eq!(
        [first, second].concat(),
        plan(&PROFILE, &["你好。".into(), "世界！".into()], 45).unwrap()
    );
    assert!(plan(&PROFILE, &[], 0).unwrap().is_empty());
    assert!(plan(&PROFILE, &["!!!".into()], 0).is_err());
}

#[test]
fn ceiling_can_change_between_paragraphs_without_changing_existing_chunks() {
    let mut planner = ParagraphPlanner::new(PROFILE, 45);
    let first = planner
        .plan_next_with_ceiling("Hello, this is the first paragraph.", 12)
        .unwrap();
    let snapshot = first.clone();
    assert!(planner.plan_next_with_ceiling("Second paragraph.", 0).is_err());
    let second = planner
        .plan_next_with_ceiling("Second paragraph, with another clause.", 45)
        .unwrap();
    assert_eq!(first, snapshot);
    assert!(first.iter().all(|chunk| chunk.para == 0));
    assert!(second.iter().all(|chunk| chunk.para == 1));
    assert!(second.last().unwrap().last_in_para);
    // 32 English characters take about as long to say as 12 Chinese ones.
    assert!(first.iter().all(|chunk| chunk.text.chars().count() <= 32));
    assert!(second.iter().any(|chunk| chunk.text.chars().count() > 32));
}

#[test]
fn story_planner_is_lazy_preserves_errors_and_skips_blank_lines() {
    use ggtts_core::planning::StoryPlanner;
    let mut planner = StoryPlanner::new(PROFILE, "  First sentence.  \n\n   !!!  \nThird sentence.");
    let first = planner.next_paragraph(45).unwrap().unwrap();
    assert_eq!(first[0].para, 0);
    assert!(planner.next_paragraph(0).is_err());
    assert!(planner.next_paragraph(45).is_err());
    // A rejected paragraph is not skipped on retry.
    assert!(planner.next_paragraph(45).is_err());
}

#[test]
fn story_planner_matches_complete_plan_without_dynamic_changes() {
    use ggtts_core::planning::StoryPlanner;
    let text = "One, two.\n\n Three, four!";
    let mut planner = StoryPlanner::new(PROFILE, text);
    let mut actual = Vec::new();
    while let Some(chunks) = planner.next_paragraph(45).unwrap() {
        actual.extend(chunks);
    }
    assert_eq!(
        actual,
        plan(&PROFILE, &["One, two.".into(), "Three, four!".into()], 45).unwrap()
    );
    assert!(planner.next_paragraph(45).unwrap().is_none());
}

#[test]
fn story_planner_uses_current_ceiling_and_retries_same_paragraph() {
    use ggtts_core::planning::StoryPlanner;
    let mut planner = StoryPlanner::new(PROFILE, "Short opening.\nOne, two, three, four.");
    let first = planner.next_paragraph(45).unwrap().unwrap();
    assert_eq!(first[0].para, 0);
    assert!(planner.next_paragraph(0).is_err());
    let second = planner.next_paragraph(8).unwrap().unwrap();
    assert!(second.len() > 1);
    assert!(second.iter().all(|chunk| chunk.para == 1));
    assert!(second.last().unwrap().last_in_para);
    assert!(planner.next_paragraph(45).unwrap().is_none());
}

#[test]
fn short_opening_never_forces_a_hard_clause_cut() {
    let mut planner = ParagraphPlanner::new(PROFILE, 45);
    let paragraph = "A very long opening clause without punctuation, followed by the rest.";
    let actual = planner.plan_next_with_opening(paragraph, 45, 8).unwrap();
    let expected = ggtts_core::text::plan(&PROFILE, &[paragraph.into()], 45).unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn short_opening_can_be_selected_after_the_first_paragraph() {
    let mut profile = PROFILE;
    profile.split_at_sentence_end = true;
    let mut planner = ParagraphPlanner::new(profile, 45);
    planner.plan_next("Opening.").unwrap();
    let chunks = planner
        .plan_next_with_opening("Short， then this is a longer sentence。 And another sentence。", 45, 8)
        .unwrap();
    assert_eq!(chunks[0].text, "Short，");
    assert!(chunks.iter().all(|chunk| chunk.para == 1));
}

#[test]
fn playback_reserve_selects_a_natural_opening_but_offline_keeps_context() {
    use ggtts_core::planning::{AdaptivePlanning, PlanningMode, PlaybackReserve};
    let policy = AdaptivePlanning::new(45, 12).unwrap();
    assert!(AdaptivePlanning::new(45, 45).is_err());
    assert_eq!(
        policy.choose(PlanningMode::Playback, true, None).opening_ceiling,
        Some(12)
    );
    assert_eq!(policy.choose(PlanningMode::Playback, false, None).opening_ceiling, None);
    let low = Some(PlaybackReserve {
        available: 9,
        target: 10,
    });
    let enough = Some(PlaybackReserve {
        available: 10,
        target: 10,
    });
    assert_eq!(
        policy.choose(PlanningMode::Playback, false, low).opening_ceiling,
        Some(12)
    );
    assert_eq!(
        policy.choose(PlanningMode::Playback, false, enough).opening_ceiling,
        None
    );
    assert_eq!(policy.choose(PlanningMode::Offline, true, low).opening_ceiling, None);
}

#[test]
fn shared_playback_default_scales_to_the_configured_ceiling() {
    use ggtts_core::planning::{AdaptivePlanning, PlanningMode};
    for (ceiling, opening) in [(45, Some(12)), (80, Some(20)), (2, Some(1)), (1, None)] {
        let policy = AdaptivePlanning::default_for(ceiling).unwrap();
        assert_eq!(
            policy.choose(PlanningMode::Playback, true, None).opening_ceiling,
            opening
        );
        assert_eq!(policy.choose(PlanningMode::Offline, true, None).opening_ceiling, None);
    }
    assert!(AdaptivePlanning::default_for(0).is_err());
}
