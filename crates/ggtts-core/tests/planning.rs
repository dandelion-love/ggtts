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
