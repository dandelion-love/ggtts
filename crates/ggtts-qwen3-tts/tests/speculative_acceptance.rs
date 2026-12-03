//! #627 AC1: how often the head drafter's codes are accepted, per depth, at K = 2, 4 and 8, on the 1.7B talker over
//! 21 lines, with the code predictor's time against the default predictor's (K = 1 is the default bit for bit).
//!
//! A measurement, not a check: it prints a table and fails only when a render fails or nothing is proposed. Ignored by
//! default; it needs the published talker. `GGTTS_DRAFT_OFFSETS` names trained drafter offsets (#685) to draft with;
//! `GGTTS_LINES` a file of one text a line to render in place of the fixtures:
//!
//! ```text
//! GGTTS_TALKER=<qwen-talker-1.7b q8_0 gguf> cargo test --release -p ggtts-qwen3-tts --features ggml \
//!     --test speculative_acceptance -- --ignored --nocapture
//! ```
#![cfg(feature = "ggml")]

use std::path::PathBuf;

use ggtts_qwen3_tts::talker::{
    language_id, GraphCodePredictor, HeadDrafter, Sampling, SpeculativeCodePredictor, SpeculativeStats, Talker,
};

const SEED: u64 = 20260905;
const CAP: i32 = 600;

/// The CPU fixtures' texts, the instruct fixtures' texts and the story fixture's sentences: 21 lines.
fn lines() -> Vec<String> {
    if let Ok(p) = std::env::var("GGTTS_LINES") {
        return std::fs::read_to_string(p)
            .unwrap()
            .lines()
            .map(|l| l.rsplit('\t').next().unwrap().trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
    }
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    let tsv = |p: &str| -> Vec<String> {
        std::fs::read_to_string(here.join(p))
            .unwrap()
            .lines()
            .filter_map(|l| l.split('\t').nth(1).map(str::to_string))
            .collect()
    };
    let mut out = tsv("cpu/texts.tsv");
    out.extend(tsv("instruct/texts.tsv"));
    let story = std::fs::read_to_string(here.join("story/outing.txt")).unwrap();
    out.extend(
        story
            .split(['。', '！', '？', '\n'])
            .map(str::trim)
            .filter(|s| s.chars().count() > 3)
            .map(|s| format!("{s}。")),
    );
    out
}

#[test]
#[ignore = "needs GGTTS_TALKER, the published 1.7B talker"]
fn head_drafter_acceptance_per_depth_on_the_1_7b() {
    let path = PathBuf::from(std::env::var("GGTTS_TALKER").expect("set GGTTS_TALKER"));
    let threads: i32 = std::env::var("GGTTS_THREADS")
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(4);
    let mut talker = Talker::load(&path, threads).unwrap();
    let speaker = talker.default_speaker().expect("the talker names a default speaker");
    let offsets = std::env::var("GGTTS_DRAFT_OFFSETS")
        .ok()
        .map(|p| std::rc::Rc::new(talker.load_draft_offsets(std::path::Path::new(&p)).unwrap()));
    let lines = lines();
    assert!(lines.len() >= 20, "{} lines", lines.len());
    println!(
        "{} lines, speaker {speaker}, {threads} threads, seed {SEED}, drafter offsets {}",
        lines.len(),
        offsets.as_ref().map_or("none".into(), |o| format!("{} pairs", o.len()))
    );
    let render = |talker: &mut Talker| -> (u64, f64, f64) {
        talker.take_component_times();
        let (mut frames, start) = (0u64, std::time::Instant::now());
        for text in &lines {
            let g = talker
                .generate_streamed(
                    text,
                    None,
                    &speaker,
                    language_id("zh").unwrap(),
                    SEED,
                    CAP,
                    Sampling::default(),
                    None,
                    None,
                )
                .unwrap();
            frames += (g.codes.len() / 16) as u64;
        }
        let wall = start.elapsed().as_secs_f64();
        let predictor = talker
            .take_component_times()
            .map_or(f64::NAN, |t| t.code_predictor_ns as f64 / 1e9);
        (frames, wall, predictor)
    };
    let (f0, wall0, cp0) = render(&mut talker);
    println!(
        "default: {f0} frames, {wall0:.1} s, code predictor {cp0:.1} s ({:.1} ms a frame)",
        cp0 * 1e3 / f0 as f64
    );
    println!("\n| K | codes per pass | code predictor ms a frame | vs default | frames | per-depth acceptance (codebook 2 to 15) |");
    println!("|---|---:|---:|---:|---:|---|");
    for k in [2usize, 4, 8] {
        let drafter = HeadDrafter {
            offsets: offsets.clone(),
            ..Default::default()
        };
        let spec = SpeculativeCodePredictor::new(k, Box::new(drafter));
        let stats = spec.stats.clone();
        talker.set_code_predictor(Box::new(spec));
        let (f, _wall, cp) = render(&mut talker);
        talker.set_code_predictor(Box::new(GraphCodePredictor));
        let s: SpeculativeStats = stats.borrow().clone();
        assert!(s.proposed.iter().sum::<u64>() > 0, "K = {k}: nothing was proposed");
        let per_depth: Vec<String> = (1..15)
            .map(|i| s.rate(i).map_or("-".into(), |r| format!("{r:.2}")))
            .collect();
        println!(
            "| {k} | {:.2} | {:.1} | {:.2}x | {f} | {} |",
            s.codes_per_pass().unwrap_or(f64::NAN),
            cp * 1e3 / f as f64,
            (cp0 / f0 as f64) / (cp / f as f64),
            per_depth.join(" ")
        );
    }
}

/// #724: tree verify passes on the 1.7B, one tree file per run of the 21 lines (`GGTTS_DRAFT_TREE`, comma-separated,
/// as `draft_tree measure` writes them), with `GGTTS_DRAFT_OFFSETS` if given. The codes must be the default
/// predictor's, line for line: a tree changes how many codes a pass yields, never which. Prints codes per pass, the
/// figure `draft_tree measure` predicts for the same tree offline.
#[test]
#[ignore = "needs GGTTS_TALKER and GGTTS_DRAFT_TREE"]
fn tree_verify_draws_the_default_codes_on_the_1_7b() {
    use ggtts_qwen3_tts::talker::TreeShape;
    let path = PathBuf::from(std::env::var("GGTTS_TALKER").expect("set GGTTS_TALKER"));
    let trees: Vec<PathBuf> = std::env::var("GGTTS_DRAFT_TREE")
        .expect("set GGTTS_DRAFT_TREE")
        .split(',')
        .map(PathBuf::from)
        .collect();
    let mut talker = Talker::load(&path, 4).unwrap();
    let speaker = talker.default_speaker().expect("the talker names a default speaker");
    let offsets = std::env::var("GGTTS_DRAFT_OFFSETS")
        .ok()
        .map(|p| std::rc::Rc::new(talker.load_draft_offsets(std::path::Path::new(&p)).unwrap()));
    let lines = lines();
    let render = |talker: &mut Talker| -> Vec<Vec<i32>> {
        lines
            .iter()
            .map(|text| {
                talker
                    .generate_streamed(
                        text,
                        None,
                        &speaker,
                        language_id("zh").unwrap(),
                        SEED,
                        CAP,
                        Sampling::default(),
                        None,
                        None,
                    )
                    .unwrap()
                    .codes
            })
            .collect()
    };
    let default = render(&mut talker);
    for file in &trees {
        let shape = std::rc::Rc::new(TreeShape::load(file).unwrap());
        let mut spec = SpeculativeCodePredictor::new(
            2,
            Box::new(HeadDrafter {
                offsets: offsets.clone(),
                ..Default::default()
            }),
        );
        spec.tree = Some(shape.clone());
        let stats = spec.stats.clone();
        talker.set_code_predictor(Box::new(spec));
        let codes = render(&mut talker);
        talker.set_code_predictor(Box::new(GraphCodePredictor));
        let same = codes.iter().zip(&default).filter(|(a, b)| a == b).count();
        let s: SpeculativeStats = stats.borrow().clone();
        println!(
            "{}: {} nodes, depth {}: {:.3} codes per pass over {} frames; {same} of {} lines identical to the default",
            file.display(),
            if shape.is_sampled() {
                format!("sampled {:?}", shape.branching())
            } else {
                shape.nodes().len().to_string()
            },
            shape.depth(),
            s.codes_per_pass().unwrap_or(f64::NAN),
            s.frames,
            lines.len()
        );
        // A tree of ranked candidates draws the default's codes; one of sampled drafts draws from its distribution.
        if !shape.is_sampled() {
            assert_eq!(
                same,
                lines.len(),
                "{}: a tree drew other codes than the default",
                file.display()
            );
        }
    }
}
