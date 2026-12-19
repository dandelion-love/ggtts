//! The timing report's two versions and the units file, through `ggtts-render`: an engine whose parts are a talker
//! and a code predictor writes `ggtts-timing/2` unless `/3` is asked for; an engine with other parts writes `/3`,
//! and its kept draws go to the codes file as `ggtts-units/1` lines.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ggtts-timing-versions-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn render(dir: &Path, engine: &str, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
        .current_dir(dir)
        .args([
            "--engine",
            engine,
            "--text",
            "今日天氣好好，我哋一齊去公園散步啦。",
            "--out",
            "o.flac",
        ])
        .args(extra)
        .output()
        .unwrap()
}

fn json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn validate(schema: &str, doc: &Value) {
    let schema = json(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas").join(schema));
    let validator = jsonschema::validator_for(&schema).expect("the schema compiles");
    let errors: Vec<String> = validator.iter_errors(doc).map(|e| e.to_string()).collect();
    assert!(errors.is_empty(), "{errors:?}\n{doc}");
}

#[test]
fn an_engine_of_other_parts_writes_version_3_with_its_own_components() {
    let dir = Dir::new("latent");
    let run = render(
        &dir.0,
        "fake-latent",
        &["--timing-report", "t.json", "--trace", "t.jsonl"],
    );
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let timing = json(&dir.0.join("t.json"));
    assert_eq!(timing["format"], "ggtts-timing/3");
    validate("ggtts-timing-3.schema.json", &timing);
    let components = timing["components"].as_array().unwrap();
    let names: Vec<&str> = components.iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["lm_step", "flow_solve"]);
    let steps = components[0]["calls"].as_u64().unwrap();
    assert!(steps > 0);
    // Ten solver steps a generation step, doubled by guidance: the model's own flow.
    assert_eq!(components[1]["calls"].as_u64().unwrap(), steps * 20);
    assert!(timing["component_batches"].is_null());
    // The unit of the frame count: latent frames of 40 ms, two a generation step.
    assert_eq!(timing["units"]["kind"], "latents");
    assert_eq!(timing["units"]["frames_per_step"], 2);
    assert_eq!(timing["frames_generated"].as_u64().unwrap(), steps * 2);
    let seconds = timing["frames_generated"].as_f64().unwrap() * timing["units"]["frame_s"].as_f64().unwrap();
    assert!(seconds > 0.5, "{seconds}");

    // The trace's header carries the same units, and its steps a norm and no token.
    let trace = std::fs::read_to_string(dir.0.join("t.jsonl")).unwrap();
    let lines: Vec<Value> = trace.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines[0]["units"], timing["units"]);
    let trace_schema = json(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/ggtts-trace-3.schema.json"));
    let validator = jsonschema::validator_for(&trace_schema).unwrap();
    for line in &lines {
        let errors: Vec<String> = validator.iter_errors(line).map(|e| e.to_string()).collect();
        assert!(errors.is_empty(), "{errors:?}\n{line}");
    }
    let step = lines.iter().find(|l| l["ev"] == "step").expect("a step line");
    assert!(step.get("token").is_none() && step["norm"].is_number() && step["p_stop"].is_number());

    // The previous version has no field for these parts: asking for it is refused before the render.
    let dir = Dir::new("latent-v2");
    let run = render(
        &dir.0,
        "fake-latent",
        &["--timing-report", "t.json", "--timing-version", "2"],
    );
    assert!(!run.status.success());
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        stderr.contains("observe.timing_version: ggtts-timing/2 has no field for the fake-latent engine's components (lm_step, flow_solve)"),
        "{stderr}"
    );
    assert!(!dir.0.join("o.flac").exists() && !dir.0.join("t.json").exists());
}

#[test]
fn an_engine_the_previous_version_can_hold_writes_it_unless_version_3_is_asked_for() {
    let dir = Dir::new("token");
    let run = render(&dir.0, "fake", &["--timing-report", "t2.json"]);
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let v2 = json(&dir.0.join("t2.json"));
    assert_eq!(v2["format"], "ggtts-timing/2");
    validate("ggtts-timing-2.schema.json", &v2);
    assert!(v2["components"].is_object() && v2.get("component_batches").is_none());
    assert_eq!(v2["units"]["kind"], "codes");

    let dir3 = Dir::new("token-v3");
    let run = render(
        &dir3.0,
        "fake",
        &["--timing-report", "t3.json", "--timing-version", "3"],
    );
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let v3 = json(&dir3.0.join("t3.json"));
    assert_eq!(v3["format"], "ggtts-timing/3");
    validate("ggtts-timing-3.schema.json", &v3);
    // The token test engine times no part of its generation: an empty list, where version 2 writes nulls.
    assert_eq!(v3["components"], serde_json::json!([]));
    // Everything else is the same record.
    for key in [
        "engine",
        "backend",
        "parity",
        "frames_generated",
        "scheduler",
        "units",
        "audio_seconds",
    ] {
        assert_eq!(v2[key], v3[key], "{key}");
    }

    // The version is an option of the timing report: without one it is refused.
    let run = render(&dir3.0, "fake", &["--timing-version", "3"]);
    assert!(!run.status.success());
    assert!(String::from_utf8_lossy(&run.stderr).contains("--timing-version needs --timing-report"));
}

#[test]
fn the_codes_file_of_an_engine_of_latent_frames_holds_units_lines() {
    let dir = Dir::new("units");
    let plain = render(&dir.0, "fake-latent", &[]);
    assert!(plain.status.success(), "{}", String::from_utf8_lossy(&plain.stderr));
    let without = std::fs::read(dir.0.join("o.flac")).unwrap();
    std::fs::remove_file(dir.0.join("o.flac")).unwrap();
    let run = render(&dir.0, "fake-latent", &["--codes", "c.jsonl"]);
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    // Writing the file changes no sample.
    assert_eq!(std::fs::read(dir.0.join("o.flac")).unwrap(), without);
    let text = std::fs::read_to_string(dir.0.join("c.jsonl")).unwrap();
    let lines = ggtts_core::units_file::parse(&text).unwrap();
    assert!(!lines.is_empty());
    for (i, (line, raw)) in lines.iter().zip(text.lines()).enumerate() {
        let doc: Value = serde_json::from_str(raw).unwrap();
        validate("ggtts-units-1.schema.json", &doc);
        assert_eq!(doc["format"], "ggtts-units/1");
        assert_eq!((line.chunk, line.engine.as_str()), (i, "fake-latent"));
        let latents = line.units.as_latents().expect("latent frames");
        assert_eq!(latents.frames.len(), latents.n_frames() * usize::from(latents.dim));
        assert!(latents.n_frames() > 0);
    }

    // A token engine's file is the codes format, as before.
    let dir = Dir::new("codes");
    let run = render(&dir.0, "fake", &["--codes", "c.jsonl"]);
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let text = std::fs::read_to_string(dir.0.join("c.jsonl")).unwrap();
    let first: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(first["format"], "ggtts-codes/1");
    assert!(ggtts_core::units_file::parse(&text).unwrap()[0]
        .units
        .as_codes()
        .is_some());
}
