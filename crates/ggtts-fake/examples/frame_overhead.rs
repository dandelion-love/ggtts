//! What the pipeline costs per generated frame, on the fake engine, where the engine itself costs almost nothing:
//! `cargo run --release -p ggtts-fake --example frame_overhead [rounds]`.
//!
//! It renders one long story `rounds` times (default 200) through the default scheduler and prints the median and
//! the fastest round, in nanoseconds per generated frame. Run it before and after a change to what passes between
//! an engine's halves: the two numbers should not move.

use std::time::Instant;

use ggtts_core::engine::Engine;
use ggtts_core::pipeline::{plan_story, render_story, RenderOptions};
use ggtts_fake::FakeEngine;

fn main() {
    let rounds: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(200);
    let paragraphs: Vec<String> = (0..40)
        .map(|i| {
            format!("今日天氣好好，我哋一齊去公園散步啦，第{i}段。公園入面有好多人，有啲喺度跑步，有啲喺度打太極。")
        })
        .collect();
    let mut engine = FakeEngine::default();
    let chunks = plan_story(engine.profile(), &paragraphs).expect("the story plans");
    let opts = RenderOptions::for_profile(engine.profile());
    let mut per_frame = Vec::with_capacity(rounds);
    let (mut frames, mut samples) = (0, 0);
    for _ in 0..rounds {
        let start = Instant::now();
        let read = render_story(&mut engine, "overhead", &chunks, &opts).expect("the story renders");
        let ns = start.elapsed().as_nanos() as f64;
        frames = read.frames_generated;
        samples = read.samples.len();
        per_frame.push(ns / frames as f64);
    }
    per_frame.sort_by(f64::total_cmp);
    println!(
        "{} chunks, {frames} frames, {samples} samples, {rounds} rounds: median {:.0} ns/frame, fastest {:.0} ns/frame",
        chunks.len(),
        per_frame[rounds / 2],
        per_frame[0]
    );
}
