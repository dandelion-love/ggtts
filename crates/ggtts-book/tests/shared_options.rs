//! A book takes the shared options (`ggtts_core::options`) through `ggtts-book render`'s parser: the style
//! instruction, the steering and the trace reach every chunk the way they reach a story's, and a chapter's manifest
//! records the instruction and steering so a resume under different ones starts the chapter again, naming the
//! difference.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::nested;
use ggtts_book::render::{render_command_options, LoadedEngine};
use ggtts_core::engine::{ChunkRequest, Engine, EngineError, EngineInfo, Generated, Pcm};
use ggtts_core::profile::Profile;
use ggtts_fake::FakeEngine;
use serde_json::Value;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ggtts-book-options-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// What one request carried: its chunk, instruction and steering record.
type Seen = (u32, Option<String>, Option<Value>);

/// The fake engine, recording every request's instruction and steering, then rendering it without them (the fake
/// engine refuses both, as an engine without them must).
struct Recording {
    inner: FakeEngine,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Engine for Recording {
    fn info(&self) -> &EngineInfo {
        self.inner.info()
    }
    fn profile(&self) -> &Profile {
        self.inner.profile()
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.seen.lock().unwrap().push((
            req.chunk,
            req.instruction().map(str::to_string),
            req.steer.map(|s| s.record()),
        ));
        let plain = ChunkRequest {
            text: req.text,
            seed: req.seed,
            chunk: req.chunk,
            draw: req.draw,
            instruction: None,
            steer: None,
            reference: None,
        };
        self.inner.generate(&plain)
    }
    fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        self.inner.decode(req)
    }
}

/// `ggtts-book render BOOK <args>` through the command line's parser and `render_command_options`, on an engine that
/// records what each request carried. The report and the requests.
fn render(book: &Path, args: &[&str]) -> Result<(Value, Vec<Seen>), String> {
    let mut all = vec![book.to_string_lossy().into_owned()];
    all.extend(args.iter().map(|s| s.to_string()));
    let (path, options) = ggtts_book::options::parse("render", &all, &|_| None)?;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let engine = Recording {
        inner: FakeEngine::default(),
        seen: seen.clone(),
    };
    let report = render_command_options(&path, &options, || {
        Ok(LoadedEngine {
            engine: Box::new(engine),
            files: Vec::new(),
            speaker: None,
        })
    })?;
    let seen = seen.lock().unwrap().clone();
    Ok((report, seen))
}

fn steering_file(d: &Path, name: &str, value: f32) -> String {
    let path = d.join(name);
    let v = [value; 8];
    std::fs::write(
        &path,
        ggtts_core::steer::write_safetensors(&[("talker.layer.0", &v), ("talker.layer.1", &v)]),
    )
    .unwrap();
    path.to_string_lossy().into_owned()
}

/// Each written chapter's (id, chunks rendered in this run, why its manifest was refused).
fn chapters(report: &Value) -> Vec<(String, u64, Option<String>)> {
    report["chapters"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["state"] == "written")
        .map(|c| {
            (
                c["id"].as_str().unwrap().to_string(),
                c["rendered"].as_u64().unwrap(),
                c["refused_manifest"].as_str().map(String::from),
            )
        })
        .collect()
}

/// AC2: `--instruction`, `--steer`, `--steer-scale` and `--steer-layers` reach every chunk's request, as they reach a
/// story's: the same instruction, and the steering record of the file with its scale and chosen layers.
#[test]
fn the_instruction_and_steering_reach_every_chunk_request() {
    let d = dir("requests");
    let book = nested().write_temp("options-requests");
    let steer = steering_file(&d, "s.safetensors", 0.25);
    let out = d.join("out");
    let (report, seen) = render(
        &book,
        &[
            "--out",
            out.to_str().unwrap(),
            "--engine",
            "fake",
            "--instruction",
            "slowly",
            "--steer",
            &steer,
            "--steer-scale",
            "0.5",
            "--steer-layers",
            "1",
        ],
    )
    .unwrap();
    let rendered: u64 = chapters(&report).iter().map(|c| c.1).sum();
    assert!(rendered > 3, "the fixture book renders chunks");
    assert_eq!(seen.len() as u64, rendered, "one request per chunk at redraw 0");
    for (chunk, instruction, steer) in &seen {
        assert_eq!(instruction.as_deref(), Some("slowly"), "chunk {chunk}");
        let steer = steer
            .as_ref()
            .unwrap_or_else(|| panic!("chunk {chunk} was not steered"));
        assert_eq!(steer["scale"], 0.5, "chunk {chunk}");
        assert_eq!(steer["layers"], serde_json::json!([1]), "chunk {chunk}");
    }
    // The report and every manifest record them.
    assert_eq!(report["render"]["instruction"], "slowly");
    assert_eq!(report["render"]["steer"], seen[0].2.clone().unwrap());
    std::fs::remove_dir_all(&d).ok();
    std::fs::remove_dir_all(book.parent().unwrap()).ok();
}

/// AC2: an unsteered book with no instruction sends none: no field is invented.
#[test]
fn without_the_options_no_request_carries_them() {
    let d = dir("plain");
    let book = nested().write_temp("options-plain");
    let out = d.join("out");
    let (report, seen) = render(&book, &["--out", out.to_str().unwrap(), "--engine", "fake"]).unwrap();
    assert!(!seen.is_empty());
    assert!(seen.iter().all(|(_, i, s)| i.is_none() && s.is_none()));
    assert!(report.get("render").is_none(), "a render with neither records neither");
    std::fs::remove_dir_all(&d).ok();
    std::fs::remove_dir_all(book.parent().unwrap()).ok();
}

/// AC2: `--trace` writes one ggtts-trace/3 stream for the chunks the run renders: a header naming the engine, the
/// instruction and the steering, one `chunk_begin` per rendered chunk, and a trace that replays on the same engine.
#[test]
fn the_trace_is_written_and_replays() {
    let d = dir("trace");
    let book = nested().write_temp("options-trace");
    let out = d.join("out");
    let trace = d.join("book.jsonl");
    let (path, options) = ggtts_book::options::parse(
        "render",
        &[
            book.to_string_lossy().into_owned(),
            "--out".into(),
            out.to_string_lossy().into_owned(),
            "--engine".into(),
            "fake".into(),
            "--trace".into(),
            trace.to_string_lossy().into_owned(),
            "--trace-level".into(),
            "2".into(),
        ],
        &|_| None,
    )
    .unwrap();
    let report = render_command_options(&path, &options, || {
        Ok(LoadedEngine {
            engine: Box::new(FakeEngine::default()),
            files: Vec::new(),
            speaker: None,
        })
    })
    .unwrap();
    let rendered: u64 = chapters(&report).iter().map(|c| c.1).sum();
    let lines = ggtts_core::trace::parse(&std::fs::read_to_string(&trace).unwrap()).unwrap();
    assert_eq!(lines[0]["ev"], "trace");
    assert_eq!(lines[0]["engine"], "fake");
    assert_eq!(lines[0]["trace_level"], 2);
    let begins = lines.iter().filter(|l| l["ev"] == "chunk_begin").count() as u64;
    assert_eq!(begins, rendered, "one chunk_begin per rendered chunk");
    let replay = ggtts_core::trace::replay(&mut FakeEngine::default(), &lines).unwrap();
    assert_eq!(replay.mismatch, None, "the book's trace replays");
    assert_eq!(replay.draws as u64, rendered);
    std::fs::remove_dir_all(&d).ok();
    std::fs::remove_dir_all(book.parent().unwrap()).ok();
}

/// #333: a render refused because its --out holds another book leaves an existing trace file as it was: the output
/// is claimed before the trace is created.
#[test]
fn a_render_refused_for_another_books_out_leaves_the_trace_file_intact() {
    let d = dir("trace-refused");
    let book = nested().write_temp("options-trace-refused");
    let out = d.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        out.join(ggtts_book::render::BOOK_MARKER),
        r#"{"book_id": "urn:uuid:00000000-0000-0000-0000-000000000000"}"#,
    )
    .unwrap();
    let trace = d.join("kept.jsonl");
    std::fs::write(&trace, "an earlier trace\n").unwrap();
    let args = [
        "--out",
        out.to_str().unwrap(),
        "--engine",
        "fake",
        "--trace",
        trace.to_str().unwrap(),
    ];
    let err = render(&book, &args).unwrap_err();
    assert!(err.contains("holds another book"), "{err}");
    assert_eq!(std::fs::read_to_string(&trace).unwrap(), "an earlier trace\n");
    std::fs::remove_dir_all(&d).ok();
    std::fs::remove_dir_all(book.parent().unwrap()).ok();
}

/// AC4: a chapter resumed under another instruction, or with an instruction where there was none, starts again, its
/// manifest refused naming the instruction; the same render options resume.
#[test]
fn a_resume_under_another_instruction_starts_again_naming_it() {
    let d = dir("resume-instruction");
    let book = nested().write_temp("options-resume-instruction");
    let out = d.join("out");
    let o = out.to_str().unwrap();
    let (first, _) = render(&book, &["--out", o, "--engine", "fake", "--instruction", "calm"]).unwrap();
    let total: u64 = chapters(&first).iter().map(|c| c.1).sum();
    let (same, seen) = render(&book, &["--out", o, "--engine", "fake", "--instruction", "calm"]).unwrap();
    assert!(seen.is_empty(), "the same options resume everything");
    assert!(chapters(&same).iter().all(|c| c.1 == 0 && c.2.is_none()));
    for (args, manifest, plan) in [
        (vec!["--instruction", "brisk"], "calm", "brisk"),
        (vec![], "brisk", "none"),
        (vec!["--instruction", "calm"], "none", "calm"),
    ] {
        let mut all = vec!["--out", o, "--engine", "fake"];
        all.extend(args);
        let (report, _) = render(&book, &all).unwrap();
        let cs = chapters(&report);
        assert_eq!(cs.iter().map(|c| c.1).sum::<u64>(), total, "{plan}: every chunk again");
        for (id, _, refused) in cs {
            let refused = refused.unwrap_or_else(|| panic!("{id}: the manifest was trusted under {plan}"));
            assert!(
                refused.contains("instruction") && refused.contains(manifest) && refused.contains(plan),
                "{id}: {refused}"
            );
        }
    }
    std::fs::remove_dir_all(&d).ok();
    std::fs::remove_dir_all(book.parent().unwrap()).ok();
}

/// #1391: a chapter resumed under another language, or none where there was one, starts again, its manifest refused
/// naming both; the same language resumes. The name asked is what is recorded, so `yue` and `zh` differ here even on a
/// model that reads both alike.
#[test]
fn a_resume_under_another_language_starts_again() {
    let d = dir("resume-language");
    let book = nested().write_temp("options-resume-language");
    let out = d.join("out");
    let run = |language: &[&str]| {
        let start = [
            book.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
            "--engine",
            "fake-latent",
        ];
        let args: Vec<String> = start.iter().chain(language).map(|s| s.to_string()).collect();
        let (path, options) = ggtts_book::options::parse("render", &args, &|_| None).unwrap();
        let settings = ggtts_fake::Settings::of(&options.load);
        let report = render_command_options(&path, &options, || {
            Ok(LoadedEngine {
                engine: ggtts_fake::scripted_with("fake-latent", &settings).unwrap(),
                files: Vec::new(),
                speaker: None,
            })
        });
        let read = chapters(&report.unwrap());
        let rendered: u64 = read.iter().map(|c| c.1).sum();
        (read, rendered)
    };
    let (_, total) = run(&["--language", "yue"]);
    assert!(total > 3, "the fixture book renders chunks");
    let (same, again) = run(&["--language", "yue"]);
    assert_eq!(again, 0, "the same language resumes everything");
    assert!(same.iter().all(|c| c.2.is_none()));
    for (args, manifest, plan) in [
        (vec!["--language", "cmn"], "yue", "cmn"),
        (vec!["--language", "zh"], "cmn", "zh"),
        (vec![], "zh", "none"),
    ] {
        let (read, again) = run(&args);
        assert_eq!(again, total, "{plan}: every chunk again");
        for (id, _, refused) in read {
            let refused = refused.unwrap_or_else(|| panic!("{id}: the manifest was trusted under {plan}"));
            assert!(refused.contains(manifest) && refused.contains(plan), "{id}: {refused}");
        }
    }
    std::fs::remove_dir_all(&d).ok();
    std::fs::remove_dir_all(book.parent().unwrap()).ok();
}

/// #283: `--edge-s` reaches every chunk (a longer edge keeps more audio in the chapter), and a chapter resumed under
/// another edge starts again, its manifest refused naming the edge; the same edge resumes.
#[test]
fn the_edge_reaches_every_chapter_and_a_resume_under_another_starts_again() {
    let d = dir("resume-edge");
    let book = nested().write_temp("options-resume-edge");
    let flac_bytes = |out: &Path| -> u64 {
        std::fs::read_dir(out)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "flac"))
            .map(|e| e.metadata().unwrap().len())
            .sum()
    };
    let (narrow, wide) = (d.join("narrow"), d.join("wide"));
    render(
        &book,
        &["--out", narrow.to_str().unwrap(), "--engine", "fake", "--edge-s", "0"],
    )
    .unwrap();
    render(
        &book,
        &["--out", wide.to_str().unwrap(), "--engine", "fake", "--edge-s", "1.5"],
    )
    .unwrap();
    assert!(
        flac_bytes(&wide) > flac_bytes(&narrow),
        "a longer edge keeps more audio: {} against {}",
        flac_bytes(&wide),
        flac_bytes(&narrow)
    );
    let o = narrow.to_str().unwrap();
    let (first, _) = render(&book, &["--out", o, "--engine", "fake", "--edge-s", "0"]).unwrap();
    assert!(
        chapters(&first).iter().all(|c| c.1 == 0 && c.2.is_none()),
        "the same edge resumes"
    );
    let total: u64 = chapters(&first).len() as u64;
    assert!(total > 0);
    for (args, manifest, plan) in [(vec!["--edge-s", "1.5"], "0.0", "1.5"), (vec![], "1.5", "none")] {
        let mut all = vec!["--out", o, "--engine", "fake"];
        all.extend(args);
        let (report, _) = render(&book, &all).unwrap();
        for (id, rendered, refused) in chapters(&report) {
            assert!(rendered > 0, "{id}: rendered again under {plan}");
            let refused = refused.unwrap_or_else(|| panic!("{id}: the manifest was trusted under {plan}"));
            assert!(
                refused.contains("edge") && refused.contains(manifest) && refused.contains(plan),
                "{id}: {refused}"
            );
        }
    }
    std::fs::remove_dir_all(&d).ok();
    std::fs::remove_dir_all(book.parent().unwrap()).ok();
}

/// AC4: a chapter resumed with another steering file starts again, its manifest refused naming the steering; the
/// same file at the same scale resumes.
#[test]
fn a_resume_with_another_steering_file_starts_again_naming_it() {
    let d = dir("resume-steer");
    let book = nested().write_temp("options-resume-steer");
    let (a, b) = (
        steering_file(&d, "a.safetensors", 0.25),
        steering_file(&d, "b.safetensors", 0.75),
    );
    let out = d.join("out");
    let o = out.to_str().unwrap();
    render(&book, &["--out", o, "--engine", "fake", "--steer", &a]).unwrap();
    let (same, seen) = render(&book, &["--out", o, "--engine", "fake", "--steer", &a]).unwrap();
    assert!(seen.is_empty(), "the same steering resumes everything");
    assert!(chapters(&same).iter().all(|c| c.2.is_none()));
    for args in [vec!["--steer", &b], vec!["--steer", &b, "--steer-scale", "2"], vec![]] {
        let mut all = vec!["--out", o, "--engine", "fake"];
        all.extend(args.iter().copied());
        let (report, _) = render(&book, &all).unwrap();
        for (id, rendered, refused) in chapters(&report) {
            let refused = refused.unwrap_or_else(|| panic!("{id}: trusted under {args:?}"));
            assert!(refused.contains("steering"), "{id}: {refused}");
            assert!(rendered > 0);
        }
    }
    std::fs::remove_dir_all(&d).ok();
    std::fs::remove_dir_all(book.parent().unwrap()).ok();
}

/// AC4: a manifest written before the book took render options (no `render` field; committed from a render by the
/// book before this change) is a render with no instruction and no steering: trusted when the run has neither, and
/// refused naming the difference when it has either.
#[test]
fn a_manifest_written_before_render_options_resumes_as_none() {
    use ggtts_book::manifest::{Manifest, ManifestError};
    use ggtts_book::plan::plan_book;
    let text = include_str!("fixtures/manifest-before-render-options.json");
    let body: Value = serde_json::from_str::<Value>(text).unwrap()["manifest"].clone();
    assert!(body.get("render").is_none(), "the fixture predates the field");
    let book = ggtts_book::Book::read(nested().bytes()).unwrap();
    let plans = plan_book(&ggtts_qwen3_tts::PROFILE, &book, body["seed_root"].as_str().unwrap()).unwrap();
    let mut plan = plans
        .into_iter()
        .find(|p| p.chapter_id == body["chapter_id"])
        .expect("the fixture's chapter is in the fixture book");
    plan.engine = body["engine"].clone();
    // The book cut this English chapter inside "yesterday" then. Words are whole now (#1390), so such a chapter is
    // planned anew and rendered again.
    assert!(matches!(
        Manifest::parse(text, &plan),
        Err(ManifestError::PlanChanged { index: 2 })
    ));
    // The rest is about the options, on the plan of then.
    let cut = plan.chunks.pop().expect("the last paragraph");
    for chunk in &body["chunks"].as_array().unwrap()[2..] {
        let mut old = cut.clone();
        old.index = chunk["index"].as_u64().unwrap() as usize;
        old.chunk = chunk["chunk"].as_u64().unwrap() as usize;
        old.text = chunk["text"].as_str().unwrap().into();
        old.text_sha256 = chunk["text_sha256"].as_str().unwrap().into();
        old.seed = chunk["seed"].as_u64().unwrap() as u32;
        plan.chunks.push(old);
    }
    let m = Manifest::parse(text, &plan).expect("no instruction and no steering resumes");
    assert!(m.done.iter().all(Option::is_some));
    let refused = |render: Value| {
        let mut p = plan.clone();
        p.render = render;
        match Manifest::parse(text, &p) {
            Err(ManifestError::Mismatch { field, manifest, plan }) => (field, manifest, plan),
            other => panic!("expected a mismatch, got {other:?}"),
        }
    };
    assert_eq!(
        refused(serde_json::json!({"instruction": "calm"})),
        ("instruction", "none".to_string(), "calm".to_string())
    );
    let steer = serde_json::json!({"sha256": "ab", "layers": [0], "scale": 1.0});
    let (field, manifest, _) = refused(serde_json::json!({ "steer": steer }));
    assert_eq!((field, manifest.as_str()), ("steering", "none"));
}

#[test]
fn book_render_refuses_adaptive_playback_before_opening_or_loading() {
    let mut options = ggtts_core::options::Options::default();
    options.output.adaptive_buffer_ms = Some(5000);
    let error =
        render_command_options(Path::new("missing.epub"), &options, || panic!("loader must not run")).unwrap_err();
    assert!(error.contains("output.adaptive_buffer_ms"), "{error}");
}

/// A book renders on an engine whose units are latent frames, at that engine's own sample rate: the chapter files
/// carry the rate the engine decoded at, not the codec engines'.
#[test]
fn a_book_renders_on_the_latent_engine_at_its_own_rate() {
    use ggtts_fake::latent::{FAMILY, SAMPLE_RATE};
    let d = dir("latent");
    let book = nested().write_temp("options-latent");
    let out = d.join("out");
    let args = [
        book.to_string_lossy().into_owned(),
        "--out".into(),
        out.to_string_lossy().into_owned(),
        "--engine".into(),
        FAMILY.into(),
    ];
    let (path, options) = ggtts_book::options::parse("render", &args, &|_| None).unwrap();
    let report = render_command_options(&path, &options, || {
        Ok(LoadedEngine {
            engine: ggtts_fake::scripted(FAMILY).unwrap(),
            files: Vec::new(),
            speaker: None,
        })
    })
    .unwrap();
    let rendered: u64 = chapters(&report).iter().map(|c| c.1).sum();
    assert!(rendered > 3, "the fixture book renders chunks");
    let mut files = 0;
    let mut stack = vec![out.clone()];
    while let Some(folder) = stack.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|e| e == "flac") {
                let f = std::fs::read(&p).unwrap();
                assert_eq!(&f[..4], b"fLaC");
                let rate = (u32::from(f[18]) << 12) | (u32::from(f[19]) << 4) | (u32::from(f[20]) >> 4);
                assert_eq!(rate, SAMPLE_RATE, "{}", p.display());
                files += 1;
            }
        }
    }
    assert!(files > 0, "the book wrote no chapter audio");
    std::fs::remove_dir_all(&d).ok();
    std::fs::remove_dir_all(book.parent().unwrap()).ok();
}
