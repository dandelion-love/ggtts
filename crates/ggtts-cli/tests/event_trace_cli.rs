use std::path::Path;
use std::process::Command;

#[test]
fn trace_levels_are_explicit_and_reject_invalid_combinations() {
    let root = std::env::temp_dir().join(format!("ggtts-trace-level-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let story = root.join("story.txt");
    std::fs::write(&story, "A short story\nA short sentence.").unwrap();
    for level in ["1", "2"] {
        let trace = root.join(format!("trace-{level}.jsonl"));
        let result = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
            .args(["--engine", "fake", "--story"])
            .arg(&story)
            .arg("--out")
            .arg(root.join(format!("out-{level}.flac")))
            .arg("--trace")
            .arg(&trace)
            .args(["--trace-level", level])
            .output()
            .unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        let lines: Vec<serde_json::Value> = std::fs::read_to_string(trace)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert_eq!(lines[0]["trace_level"].as_u64(), Some(level.parse().unwrap()));
        let step = lines.iter().find(|v| v["ev"] == "step").unwrap();
        assert_eq!(step.get("cb").is_some(), level == "2");
    }
    assert_eq!(
        std::fs::read(root.join("out-1.flac")).unwrap(),
        std::fs::read(root.join("out-2.flac")).unwrap()
    );
    for args in [
        vec!["--trace-level", "0"],
        vec!["--trace-level", "3"],
        vec!["--trace-level", "1"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
            .args(["--engine", "fake", "--story"])
            .arg(&story)
            .arg("--out")
            .arg(root.join("bad.flac"))
            .args(args)
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(!root.join("bad.flac").exists());
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn held_stream_records_the_actual_first_write_before_trace_end() {
    let root = std::env::temp_dir().join(format!("ggtts-held-timing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let story = root.join("story.txt");
    let audio = root.join("audio.flac");
    let stream = root.join("stream.wav");
    let trace = root.join("trace.jsonl");
    let report = root.join("report");
    std::fs::write(&story, "A short story\nA short sentence.").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
        .env(
            "GGTTS_INSTRUMENTS_DIR",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../instruments"),
        )
        .args(["--engine", "fake", "--story"])
        .arg(&story)
        .arg("--out")
        .arg(&audio)
        .arg("--stream")
        .arg(&stream)
        .args(["--stream-level-seconds", "3600"])
        .arg("--trace")
        .arg(&trace)
        .arg("--report")
        .arg(&report)
        .args(["--instrument", "render-timing", "--require", "render-timing"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let stderr = String::from_utf8_lossy(&output.stderr);
    let printed: u64 = stderr
        .split("first audio at ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let lines: Vec<serde_json::Value> = std::fs::read_to_string(&trace)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    let timing = lines
        .iter()
        .position(|v| v["ev"] == "timing" && v["stage"] == "first_audio")
        .expect("trace must record actual first write");
    let end = lines.iter().position(|v| v["ev"] == "end").unwrap();
    assert!(timing < end, "readers stop at end");
    assert_eq!(lines[timing]["ms"].as_u64(), Some(printed));
    let envelope: serde_json::Value =
        serde_json::from_slice(&std::fs::read(report.join("instruments/render-timing/envelope.json")).unwrap())
            .unwrap();
    assert_eq!(envelope["status"], "ok");
    let metrics = envelope["metrics"].as_array().unwrap();
    assert_eq!(
        metrics.iter().find(|m| m["name"] == "ttfa_ms").unwrap()["value"].as_f64(),
        Some(printed as f64)
    );
    assert!(metrics.iter().find(|m| m["name"] == "render_rtf").unwrap()["value"].is_number());
    let printed_render: u64 = stderr
        .rsplit(" render ")
        .next()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        metrics.iter().find(|m| m["name"] == "render_ms").unwrap()["value"].as_f64(),
        Some(printed_render as f64)
    );
    let missing = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
        .env(
            "GGTTS_INSTRUMENTS_DIR",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../instruments"),
        )
        .args(["--engine", "fake", "--story"])
        .arg(&story)
        .arg("--out")
        .arg(root.join("no-stream.flac"))
        .arg("--trace")
        .arg(root.join("no-stream.jsonl"))
        .arg("--report")
        .arg(root.join("no-stream-report"))
        .args(["--instrument", "render-timing", "--require", "render-timing"])
        .output()
        .unwrap();
    assert_eq!(
        missing.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&missing.stderr)
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn required_step_measurement_reports_missing_data_without_changing_audio() {
    let root = std::env::temp_dir().join(format!("ggtts-step-input-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let story = root.join("story.txt");
    std::fs::write(&story, "A short story\nThe quick fox crosses the field.").unwrap();
    let audio = root.join("audio.flac");
    let trace = root.join("events.jsonl");
    let instruments = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../instruments");
    let render = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
        .args(["--engine", "fake", "--story"])
        .arg(&story)
        .arg("--out")
        .arg(&audio)
        .arg("--trace")
        .arg(&trace)
        .output()
        .unwrap();
    assert!(render.status.success(), "{}", String::from_utf8_lossy(&render.stderr));
    let original = std::fs::read(&audio).unwrap();
    let instrumented_audio = root.join("instrumented.flac");
    let instrumented_trace = root.join("instrumented.jsonl");
    let instrumented_report = root.join("instrumented-report");
    let instrumented = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
        .env("GGTTS_INSTRUMENTS_DIR", &instruments)
        .args(["--engine", "fake", "--story"])
        .arg(&story)
        .arg("--out")
        .arg(&instrumented_audio)
        .arg("--trace")
        .arg(&instrumented_trace)
        .arg("--report")
        .arg(&instrumented_report)
        .args(["--instrument", "p-stop-early", "--require", "p-stop-early"])
        .output()
        .unwrap();
    assert_eq!(
        instrumented.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&instrumented.stderr)
    );
    assert_eq!(std::fs::read(&instrumented_audio).unwrap(), original);
    let run = |events: &Path, report: &Path| {
        Command::new(env!("CARGO_BIN_EXE_ggtts-measure"))
            .env("GGTTS_INSTRUMENTS_DIR", &instruments)
            .arg("--audio")
            .arg(&audio)
            .arg("--events")
            .arg(events)
            .arg("--report")
            .arg(report)
            .args(["--instrument", "p-stop-early", "--require", "p-stop-early"])
            .output()
            .unwrap()
    };
    let valid = root.join("valid-report");
    let ok = run(&trace, &valid);
    assert_eq!(ok.status.code(), Some(0), "{}", String::from_utf8_lossy(&ok.stderr));
    let missing = root.join("missing.jsonl");
    let lines = std::fs::read_to_string(&trace).unwrap();
    let without_steps: String = lines
        .lines()
        .filter(|line| !line.contains("\"ev\":\"step\""))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&missing, without_steps).unwrap();
    let report = root.join("missing-report");
    let result = run(&missing, &report);
    assert_eq!(
        result.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let log = std::fs::read_to_string(report.join("run.log")).unwrap();
    assert!(log.contains("p_stop data is unavailable"), "{log}");
    assert_eq!(std::fs::read(&audio).unwrap(), original);
}

#[test]
fn story_trace_reaches_required_event_instrument_without_changing_audio() {
    let root = std::env::temp_dir().join(format!("ggtts-event-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let story = root.join("story.txt");
    std::fs::write(&story, "A short story\nThe quick fox crosses the field.").unwrap();
    let plain = root.join("plain.flac");
    let traced = root.join("traced.flac");
    let trace = root.join("events.jsonl");
    let report = root.join("report");
    let binary = env!("CARGO_BIN_EXE_ggtts-render");
    let instruments = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../instruments");
    let run = |out: &Path, extra: &[&str]| {
        Command::new(binary)
            .env("GGTTS_INSTRUMENTS_DIR", &instruments)
            .args(["--engine", "fake", "--story"])
            .arg(&story)
            .arg("--out")
            .arg(out)
            .args(extra)
            .output()
            .unwrap()
    };
    let base = run(&plain, &[]);
    assert!(base.status.success(), "{}", String::from_utf8_lossy(&base.stderr));
    let traced_run = run(
        &traced,
        &[
            "--trace",
            trace.to_str().unwrap(),
            "--report",
            report.to_str().unwrap(),
            "--instrument",
            "draws",
            "--require",
            "draws",
        ],
    );
    assert!(
        traced_run.status.success(),
        "{}",
        String::from_utf8_lossy(&traced_run.stderr)
    );
    assert!(std::fs::read(&plain).unwrap() == std::fs::read(&traced).unwrap());
    let events = std::fs::read_to_string(trace).unwrap();
    assert!(events.lines().any(|line| line.contains("\"ev\":\"trace\"")));
    assert!(events.lines().any(|line| line.contains("\"ev\":\"end\"")));
    let stream = root.join("stream.wav");
    let stream_out = root.join("stream.flac");
    let stream_trace = root.join("stream.jsonl");
    let stream_report = root.join("stream-report");
    let result = run(
        &stream_out,
        &[
            "--stream",
            stream.to_str().unwrap(),
            "--trace",
            stream_trace.to_str().unwrap(),
            "--report",
            stream_report.to_str().unwrap(),
            "--instrument",
            "draws",
            "--require",
            "draws",
        ],
    );
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert!(std::fs::read(&plain).unwrap() == std::fs::read(&stream_out).unwrap());
    let events = std::fs::read_to_string(stream_trace).unwrap();
    assert!(events.lines().any(|line| line.contains("\"ev\":\"emit\"")));
    assert!(events.lines().any(|line| line.contains("\"ev\":\"end\"")));
}

/// A read streamed by frame decodes inside each draw's generation: its trace writes the decoder's time there as
/// `decode_in_generate`, in place of `decode`, and `render-timing` reports the read on it.
#[test]
fn a_read_streamed_by_frame_reports_its_render_timing() {
    let root = std::env::temp_dir().join(format!("ggtts-frame-timing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let story = root.join("story.txt");
    std::fs::write(&story, "A short story\nA short sentence. And then another one.").unwrap();
    let trace = root.join("trace.jsonl");
    let report = root.join("report");
    let output = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
        .env(
            "GGTTS_INSTRUMENTS_DIR",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../instruments"),
        )
        .args(["--engine", "fake-latent", "--story"])
        .arg(&story)
        .arg("--out")
        .arg(root.join("audio.flac"))
        .args(["--stream-unit", "frame", "--stream-raw", "--stream"])
        .arg(root.join("stream.wav"))
        .arg("--trace")
        .arg(&trace)
        .arg("--report")
        .arg(&report)
        .args(["--instrument", "render-timing", "--require", "render-timing"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let lines: Vec<serde_json::Value> = std::fs::read_to_string(&trace)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    let schema: serde_json::Value = serde_json::from_slice(
        &std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/ggtts-trace-3.schema.json")).unwrap(),
    )
    .unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    for line in &lines {
        let errors: Vec<String> = validator.iter_errors(line).map(|e| e.to_string()).collect();
        assert!(errors.is_empty(), "{errors:?}\n{line}");
    }
    let draws = lines.iter().filter(|v| v["ev"] == "chunk_begin").count();
    let stage = |name: &str| {
        lines
            .iter()
            .filter(|v| v["ev"] == "timing" && v["stage"] == name)
            .count()
    };
    assert!(draws > 0);
    assert_eq!((stage("decode_in_generate"), stage("decode")), (draws, 0));
    let envelope: serde_json::Value =
        serde_json::from_slice(&std::fs::read(report.join("instruments/render-timing/envelope.json")).unwrap())
            .unwrap();
    assert_eq!(envelope["status"], "ok", "{envelope}");
    let metrics = envelope["metrics"].as_array().unwrap();
    for name in ["ttfa_ms", "render_ms", "render_rtf", "decode_ms_total"] {
        assert!(
            metrics.iter().find(|m| m["name"] == name).unwrap()["value"].is_number(),
            "{name}: {envelope}"
        );
    }
    let _ = std::fs::remove_dir_all(root);
}
