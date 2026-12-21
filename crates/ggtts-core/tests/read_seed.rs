//! The read's seed (#1307): `render.seed_salt` is one option for the whole plan, and every chunk's seed is derived
//! from it deterministically. The reader writes a read seed N as the salt `"N"`.

use ggtts_core::options::Options;
use ggtts_core::pipeline::{plan_story, SeedSource, StorySeeds};
use ggtts_core::seed::seed_of;

fn paragraphs() -> Vec<String> {
    vec![
        "今日天氣好好，我哋一齊去公園散步。".to_string(),
        "行到湖邊，見到好多雀仔喺度飛來飛去，好熱鬧。".to_string(),
        "夜晚返到屋企，大家都好攰，但係好開心。".to_string(),
    ]
}

/// Every chunk's first-draw seed for a read whose render document is `doc`.
fn chunk_seeds(doc: &str) -> Vec<u64> {
    let profile = &ggtts_qwen3_tts::PROFILE;
    let options = Options::from_render_json(doc).unwrap();
    let render = options.render_options(profile).unwrap();
    let plan = plan_story(profile, &paragraphs()).unwrap();
    let seeds = StorySeeds {
        story_id: "read",
        salt: &render.seed_salt,
    };
    plan.iter()
        .enumerate()
        .map(|(i, c)| seeds.seed(i, &c.text, 0))
        .collect()
}

#[test]
fn the_same_read_seed_gives_the_same_chunk_seeds() {
    let a = chunk_seeds(r#"{"render": {"seed_salt": "51"}}"#);
    assert!(a.len() > 1, "the plan should have several chunks, got {}", a.len());
    assert_eq!(a, chunk_seeds(r#"{"render": {"seed_salt": "51"}}"#));
}

#[test]
fn another_read_seed_changes_every_chunk_seed() {
    let a = chunk_seeds(r#"{"render": {"seed_salt": "51"}}"#);
    let b = chunk_seeds(r#"{"render": {"seed_salt": "908"}}"#);
    assert_eq!(a.len(), b.len());
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        assert_ne!(x, y, "chunk {i} kept its seed across read seeds");
    }
}

#[test]
fn no_read_seed_keeps_the_seeds_every_earlier_read_used() {
    let plan = plan_story(&ggtts_qwen3_tts::PROFILE, &paragraphs()).unwrap();
    let earlier: Vec<u64> = plan
        .iter()
        .enumerate()
        .map(|(i, c)| u64::from(seed_of("read", i, &c.text, 0, "")))
        .collect();
    assert_eq!(chunk_seeds(r#"{"render": {}}"#), earlier);
    assert_ne!(chunk_seeds(r#"{"render": {"seed_salt": "51"}}"#), earlier);
}
