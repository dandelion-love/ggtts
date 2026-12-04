//! #595 AC3: `render.scheduler` `overlapped` is exact. On every CPU golden fixture's text, as a one-chunk and a
//! multi-chunk story, at redraw 0 and redraw 2, at two thread counts, `sequential` and `overlapped` give:
//!
//! * the same tokens (the codes observer, per kept chunk) and the same samples, bit for bit, and so the same FLAC;
//! * the same trace once its events are grouped by (chunk, draw) and their timing values masked;
//! * the same reading from every event instrument in the catalogue (the ASR ones, which need models, and
//!   `render-timing`, whose reading is wall time, excepted).
//!
//! The planted `plant-overlap-next-pcm` (`overlapped` judging and keeping chunk k on chunk k+1's samples) must differ
//! on every multi-chunk story, so the check is shown to see the fault it rules out.
//!
//! Redraw 2 runs with a judge that rejects a draw by its samples' hash (about half of them), so redraws happen, the
//! judge's verdicts and readings depend only on the samples, and both schedulers meet the same ones.
//!
//! Needs a Qwen3-TTS talker and codec on the CPU: `GGTTS_TALKER=<talker.gguf> GGTTS_CODEC=<codec.gguf> cargo test
//! --release -p ggtts-cli --features ggml --test scheduler_identity -- --ignored --nocapture`. Any talker serves: the
//! comparison is between the two schedulers, not against the fixtures' tokens. `GGTTS_ONLY=<name>` runs one fixture;
//! `GGTTS_THREADS=a,b` sets the two thread counts (default 4,8); `GGTTS_MAX_FRAMES` caps each draw (default 240).
#![cfg(feature = "ggml")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ggtts_core::audio::{Judgement, Verdict};
use ggtts_core::engine::{Codes, Engine};
use ggtts_core::flac::write_flac;
use ggtts_core::hooks::Hooks;
use ggtts_core::pipeline::{
    plan_story, render_plan, DrawRecord, DurationJudge, Judge, Observers, Output, RenderOptions, StorySeeds,
};
use ggtts_core::profile::Profile;
use ggtts_core::seed::sha256;
use ggtts_core::trace::{emit_header, Header, Recorder};
use ggtts_instruments::{catalogue::CATALOGUE, Config, Inputs};
use ggtts_qwen3_tts::engine::{Qwen3Tts, Voice};
use ggtts_qwen3_tts::fixtures::Golden;
use serde_json::{Map, Value};

fn env_path(var: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).unwrap_or_else(|| panic!("{var} is not set; this check needs it")))
}

/// Rejects a draw when its samples' sha256 starts with an even byte, keeps it otherwise; reads that byte. Its verdict
/// depends on the samples alone, so it redraws about half the draws, the same ones under any scheduler.
struct PickyJudge;

impl Judge for PickyJudge {
    fn judge(&mut self, profile: &Profile, samples: &[f32], sample_rate: u32, text: &str) -> Judgement {
        let mut j = DurationJudge.judge(profile, samples, sample_rate, text);
        if j.verdict.is_none() && hash_byte(samples) % 2 == 0 {
            j.verdict = Some(Verdict::Runaway);
        }
        j
    }
    fn take_reading(&mut self) -> Option<Value> {
        None
    }
}

/// [`PickyJudge`] with a reading: the byte it decided on, so the trace's `read` events are compared too.
struct ReadingJudge {
    last: Option<u8>,
}

impl Judge for ReadingJudge {
    fn judge(&mut self, profile: &Profile, samples: &[f32], sample_rate: u32, text: &str) -> Judgement {
        self.last = Some(hash_byte(samples));
        PickyJudge.judge(profile, samples, sample_rate, text)
    }
    fn take_reading(&mut self) -> Option<Value> {
        self.last.take().map(|b| serde_json::json!({ "byte": b }))
    }
}

fn hash_byte(samples: &[f32]) -> u8 {
    let bytes: Vec<u8> = samples.iter().flat_map(|x| x.to_bits().to_le_bytes()).collect();
    sha256(&bytes)[0]
}

/// One render's evidence.
struct Rendered {
    codes: Vec<(usize, u32, Codes)>,
    samples: Vec<f32>,
    rate: u32,
    trace: Vec<Map<String, Value>>,
    draws: usize,
}

fn render(engine: &mut Qwen3Tts, paragraphs: &[String], scheduler: &str, redraw: u32) -> Rendered {
    let profile = *engine.profile();
    let chunks = plan_story(&profile, paragraphs).unwrap();
    let mut opts = RenderOptions::for_profile(&profile);
    opts.redraw = redraw;
    opts.scheduler = scheduler.to_string();
    let mut codes = Vec::new();
    let mut keep = |i: usize, d: &DrawRecord, c: &Codes| codes.push((i, d.draw, c.clone()));
    let mut trace = Recorder::new(1);
    emit_header(&mut trace, &Header::for_engine(engine, 1));
    let mut hooks = Hooks::new();
    let read = {
        let mut obs = Observers::new(&mut trace, &mut hooks).with_codes(&mut keep);
        let seeds = StorySeeds {
            story_id: "scheduler-identity",
            salt: "",
        };
        let mut picky = ReadingJudge { last: None };
        let judge: &mut dyn Judge = if redraw == 0 { &mut DurationJudge } else { &mut picky };
        render_plan(engine, &chunks, &seeds, judge, &opts, &mut obs, Output::Whole).unwrap()
    };
    let draws = read.chunks.iter().map(|c| c.redraws as usize + 1).sum();
    Rendered {
        codes,
        samples: read.samples,
        rate: read.sample_rate,
        trace: trace.lines,
        draws,
    }
}

/// The keys whose values are wall time, masked before traces are compared.
const TIMING_KEYS: &[&str] = &["t_ms", "ms"];

/// The trace's events grouped by (chunk, draw), in their order within each group, timing values masked. The header and
/// events with neither (the join and the end) form their own groups.
fn grouped(trace: &[Map<String, Value>]) -> BTreeMap<(i64, i64), Vec<Value>> {
    let mut out: BTreeMap<(i64, i64), Vec<Value>> = BTreeMap::new();
    for line in trace {
        let mut m = line.clone();
        for k in TIMING_KEYS {
            if m.contains_key(*k) {
                m.insert((*k).into(), Value::Null);
            }
        }
        // The header's own timing fields (build and start time) are the run's, not the render's.
        if m.get("ev").and_then(Value::as_str) == Some("header") {
            m.retain(|k, _| k == "ev" || k == "flags");
        }
        let chunk = m.get("chunk").and_then(Value::as_i64).unwrap_or(-1);
        let draw = m.get("draw").and_then(Value::as_i64).unwrap_or(-1);
        out.entry((chunk, draw)).or_default().push(Value::Object(m));
    }
    out
}

/// `body` with the events file's sha256 in a report's provenance replaced by `<events>`. The trace is fed to the
/// instruments in the order each scheduler wrote it, so its bytes, and their hash, differ between the schedulers;
/// what the instruments read from it (every metric, every other input's hash) must not.
fn mask_events_hash(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = rest.find("events.jsonl\"") {
        let (head, tail) = rest.split_at(at);
        out.push_str(head);
        let object_end = tail.find('}').unwrap_or(tail.len());
        let hex = tail[..object_end]
            .find("\"sha256\"")
            .and_then(|k| tail[k + 8..object_end].find('"').map(|q| k + 8 + q + 1))
            .filter(|&h| tail.len() >= h + 64 && tail[h..h + 64].bytes().all(|b| b.is_ascii_hexdigit()));
        match hex {
            Some(h) => {
                out.push_str(&tail[..h]);
                out.push_str("<events>");
                rest = &tail[h + 64..];
            }
            None => {
                out.push_str(&tail[..13]);
                rest = &tail[13..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Each event instrument's report for one render, by instrument, with run-specific paths removed.
fn instrument_readings(r: &Rendered, root: &Path) -> BTreeMap<String, String> {
    std::fs::create_dir_all(root).unwrap();
    let events = root.join("events.jsonl");
    // The instruments read the trace in the order the scheduler wrote it: under overlap the next chunk's generation
    // events arrive between this chunk's begin and end, and an instrument that pairs events by position rather than
    // by (chunk, draw) reads a different answer here. Only wall-time values are zeroed, because the reports hash
    // their inputs and the scheduler is meant to change those.
    let lines: Vec<String> = r
        .trace
        .iter()
        .map(|l| {
            let mut m = l.clone();
            for k in TIMING_KEYS {
                if m.contains_key(*k) {
                    m.insert((*k).into(), Value::from(0));
                }
            }
            Value::Object(m).to_string()
        })
        .collect();
    std::fs::write(&events, lines.join("\n") + "\n").unwrap();
    let audio = write_flac(&root.join("audio"), &r.samples, r.rate).unwrap();
    let mut out = BTreeMap::new();
    for item in CATALOGUE {
        // The ASR instruments need models this check does not have; render-timing reads wall time, which the
        // scheduler is meant to change.
        if matches!(item.name, "asr-sensevoice" | "asr-qwen" | "render-timing") {
            continue;
        }
        let mut config = Config::default();
        config.apply_instrument_flag(item.name).unwrap();
        config.require.push(item.name.to_string());
        let dir = root.join(item.name);
        let inputs = Inputs {
            run: "scheduler-identity".into(),
            render: "fixture".into(),
            report_dir: dir.clone(),
            audio: audio.clone(),
            audio_state: ggtts_core::report::AudioState::Trimmed,
            audio_seconds: Some(r.samples.len() as f64 / f64::from(r.rate)),
            events: Some(events.clone()),
            bin_dir: Path::new(env!("CARGO_BIN_EXE_ggtts-render"))
                .parent()
                .map(Path::to_path_buf),
            instruments_dir: Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../instruments")),
            models: None,
            instruction: None,
            steer: None,
        };
        let summary = ggtts_instruments::run(&config, &inputs).unwrap();
        assert!(summary.complete(), "{}: {:?}", item.name, summary.incomplete);
        let mut text = String::new();
        let mut files: Vec<PathBuf> = walk(&dir);
        files.sort();
        for f in files {
            let body = std::fs::read_to_string(&f).unwrap_or_default();
            let body = body
                .replace(&root.display().to_string(), "<root>")
                .replace(&root.display().to_string().replace('\\', "/"), "<root>");
            text.push_str(&format!(
                "== {}\n{}\n",
                f.strip_prefix(&dir).unwrap().display(),
                mask_times(&mask_events_hash(&body))
            ));
        }
        out.insert(item.name.to_string(), text);
    }
    out
}

/// A report's wall-clock fields masked: any JSON key ending in `_ms`, `_ns`, `_s_wall` or named like a timestamp.
fn mask_times(body: &str) -> String {
    match serde_json::from_str::<Value>(body) {
        Ok(mut v) => {
            mask_value(&mut v);
            v.to_string()
        }
        Err(_) => body
            .lines()
            .map(|l| match serde_json::from_str::<Value>(l) {
                Ok(mut v) => {
                    mask_value(&mut v);
                    v.to_string()
                }
                Err(_) => mask_run_ms(l),
            })
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// A run log's line with the instrument's own wall time masked: `... ok (exited with code 0, 599 ms)` ends
/// `... ok (exited with code 0, <ms>)`, since how long the instrument took is not what it read. A report's
/// `overhead:` line states only what the instruments cost (their phase time, the RTF they add), so every number in
/// it is masked; any other line keeps its numbers, since those are readings of the audio.
fn mask_run_ms(line: &str) -> String {
    if line.trim_start().starts_with("overhead:") {
        let mut out = String::with_capacity(line.len());
        let mut in_number = false;
        for c in line.chars() {
            let digit = c.is_ascii_digit() || (in_number && c == '.');
            if digit {
                if !in_number {
                    out.push_str("<n>");
                    in_number = true;
                }
            } else {
                in_number = false;
                out.push(c);
            }
        }
        return out;
    }
    if let Some(body) = line.strip_suffix(" ms)") {
        if let Some((head, n)) = body.rsplit_once(", ") {
            if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
                return format!("{head}, <ms>)");
            }
        }
    }
    line.to_string()
}

#[test]
fn the_events_hash_is_masked_and_every_other_hash_is_kept() {
    let a = format!(
        r#"{{"path":"events.jsonl","sha256":"{}"}},{{"path":"<root>/audio.flac","sha256":"{}"}}"#,
        "a".repeat(64),
        "b".repeat(64)
    );
    let masked = mask_events_hash(&a);
    assert_eq!(
        masked,
        format!(
            r#"{{"path":"events.jsonl","sha256":"<events>"}},{{"path":"<root>/audio.flac","sha256":"{}"}}"#,
            "b".repeat(64)
        )
    );
    let pretty = format!(
        "{{\n  \"path\": \"<root>/events.jsonl\",\n  \"sha256\": \"{}\"\n}}",
        "c".repeat(64)
    );
    assert!(mask_events_hash(&pretty).contains("\"sha256\": \"<events>\""));
    // Two traces that differ only in order give reports that mask to the same text.
    let other = a.replace(&"a".repeat(64), &"d".repeat(64));
    assert_eq!(mask_events_hash(&other), masked);
}

#[test]
fn masking_hides_the_instruments_own_time_and_keeps_what_they_read() {
    let a = "overhead: time to first audio +0 ms (instruments start after the audio is written); instrument phase 201 ms = instruments 198 ms + runner 3 ms (budget 150 ms: within)";
    let b = "overhead: time to first audio +0 ms (instruments start after the audio is written); instrument phase 267 ms = instruments 264 ms + runner 3 ms (budget 150 ms: within)";
    assert_eq!(mask_run_ms(a), mask_run_ms(b));
    assert!(mask_run_ms(a).contains("instrument phase <n> ms"));
    let c = "overhead: RTF added 0.0626 over 4.31 s of audio, runner's own share 0.0002 (budget 0.01 on 30 s or more: not judged, under 30 s)";
    let d = "overhead: RTF added 0.0791 over 4.31 s of audio, runner's own share 0.0002 (budget 0.01 on 30 s or more: not judged, under 30 s)";
    assert_eq!(mask_run_ms(c), mask_run_ms(d));
    assert!(mask_run_ms(c).starts_with("overhead: RTF added <n> over <n> s"));
    assert_eq!(
        mask_run_ms("render-totals ... ok (exited with code 0, 599 ms)"),
        "render-totals ... ok (exited with code 0, <ms>)"
    );
    // A reading of the audio keeps its number, so a difference there still reads red.
    assert_ne!(mask_run_ms("chunk gap 120 ms"), mask_run_ms("chunk gap 140 ms"));
}

fn mask_value(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                let timing = k.ends_with("_ms")
                    || k.ends_with("_ns")
                    || k == "ms"
                    || k.contains("wall")
                    || k.contains("elapsed")
                    || k == "created"
                    || k.ends_with("_at")
                    || k == "time";
                if timing {
                    *x = Value::Null;
                } else {
                    mask_value(x);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(mask_value),
        _ => {}
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

fn same_bits(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// What differs between two renders, if anything: the first of tokens, samples, trace groups.
fn differences(a: &Rendered, b: &Rendered) -> Vec<String> {
    let mut d = Vec::new();
    if a.codes != b.codes {
        d.push("tokens".into());
    }
    if a.rate != b.rate || !same_bits(&a.samples, &b.samples) {
        d.push("samples".into());
    }
    let (ga, gb) = (grouped(&a.trace), grouped(&b.trace));
    if ga != gb {
        let first = ga
            .keys()
            .chain(gb.keys())
            .find(|k| ga.get(k) != gb.get(k))
            .copied()
            .unwrap();
        d.push(format!("trace group (chunk, draw) {first:?}"));
    }
    d
}

#[test]
#[ignore = "needs GGTTS_TALKER and GGTTS_CODEC (a Qwen3-TTS talker and codec, CPU)"]
fn overlapped_is_exact_against_sequential_and_a_planted_overlap_is_red() {
    let (talker, codec) = (env_path("GGTTS_TALKER"), env_path("GGTTS_CODEC"));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ggtts-qwen3-tts/fixtures/cpu");
    let only = std::env::var("GGTTS_ONLY").ok();
    let goldens: Vec<Golden> = Golden::load_all(&dir)
        .unwrap()
        .into_iter()
        .filter(|g| only.as_deref().is_none_or(|o| o == g.name))
        .collect();
    assert!(!goldens.is_empty(), "no fixtures in {}", dir.display());
    let threads: Vec<i32> = std::env::var("GGTTS_THREADS")
        .unwrap_or_else(|_| "4,8".into())
        .split(',')
        .map(|t| {
            t.trim()
                .parse()
                .expect("GGTTS_THREADS is a comma-separated list of counts")
        })
        .collect();
    let max_frames: i32 = std::env::var("GGTTS_MAX_FRAMES").map_or(240, |v| v.parse().unwrap());
    let scratch = std::env::temp_dir().join(format!("ggtts-scheduler-identity-{}", std::process::id()));
    let mut failures = Vec::new();
    let mut planted_blind = Vec::new();
    let mut instruments_checked = 0;
    for &t in &threads {
        let mut engine = Qwen3Tts::load(
            &talker,
            &codec,
            t,
            Voice {
                max_frames,
                ..Voice::default()
            },
        )
        .unwrap();
        for (gi, g) in goldens.iter().enumerate() {
            // The fixture alone, and the fixture followed by the next two fixtures' texts as paragraphs.
            let one = vec![g.text.clone()];
            let mut many = one.clone();
            many.extend((1..=2).map(|o| goldens[(gi + o) % goldens.len()].text.clone()));
            for (story, paragraphs) in [("one", &one), ("multi", &many)] {
                for redraw in [0, 2] {
                    let case = format!("threads {t} {} {story} redraw {redraw}", g.name);
                    let seq = render(&mut engine, paragraphs, "sequential", redraw);
                    let ovl = render(&mut engine, paragraphs, "overlapped", redraw);
                    let chunks = seq.codes.len();
                    let diff = differences(&seq, &ovl);
                    println!(
                        "{case}: {chunks} chunks, {} draws, overlapped {}",
                        seq.draws,
                        if diff.is_empty() {
                            "identical".to_string()
                        } else {
                            format!("DIFFERS in {diff:?}")
                        }
                    );
                    if !diff.is_empty() {
                        failures.push(format!("{case}: {diff:?}"));
                    }
                    // The instruments on the first thread count's renders, where the trace and audio are the same
                    // inputs a second time at the other count.
                    if t == threads[0] && diff.is_empty() {
                        let root = scratch.join(format!("{}-{story}-{redraw}", g.name));
                        let a = instrument_readings(&seq, &root.join("sequential"));
                        let b = instrument_readings(&ovl, &root.join("overlapped"));
                        for (name, reading) in &a {
                            instruments_checked += 1;
                            if b.get(name) != Some(reading) {
                                let other = b.get(name).map(String::as_str).unwrap_or("");
                                let first = reading.lines().zip(other.lines()).find(|(x, y)| x != y);
                                println!("{case}: instrument {name} first difference: {first:?}");
                                failures.push(format!("{case}: instrument {name} reads differently"));
                            }
                        }
                    }
                    if chunks > 1 {
                        let planted = render(&mut engine, paragraphs, "plant-overlap-next-pcm", redraw);
                        let seen = differences(&seq, &planted);
                        println!(
                            "{case}: planted overlap {}",
                            if seen.is_empty() {
                                "BLIND".to_string()
                            } else {
                                format!("red in {seen:?}")
                            }
                        );
                        if seen.is_empty() {
                            planted_blind.push(case);
                        }
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    println!("instrument readings compared: {instruments_checked}");
    assert!(instruments_checked > 0, "no instrument reading was compared");
    assert!(failures.is_empty(), "overlapped differs from sequential: {failures:#?}");
    assert!(
        planted_blind.is_empty(),
        "the planted overlap was not seen: {planted_blind:#?}"
    );
}
