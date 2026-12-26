//! The default model files as the command line sees them: the offline refusal, and the model files in the timing
//! report. Nothing here reaches the network: the offline run must refuse before any download, and the reports come
//! from the fake engine.

use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_ggtts-render");

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ggtts-default-models-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn json(path: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn a_default_render_offline_with_an_empty_cache_names_each_missing_file_and_its_url() {
    let dir = scratch("offline");
    let cache = dir.join("cache");
    let r = Command::new(BIN)
        .env("GGTTS_CACHE_DIR", &cache)
        .args(["--text", "你好。", "--offline", "--out"])
        .arg(dir.join("x.flac"))
        .output()
        .unwrap();
    assert!(!r.status.success());
    let err = String::from_utf8_lossy(&r.stderr);
    if cfg!(feature = "ggml") {
        for p in ggtts_models::QWEN3_TTS.files {
            assert!(err.contains(p.file_name) && err.contains(p.url), "{err}");
        }
    } else {
        // A build without engines refuses before resolving anything.
        assert!(err.contains("no engines"), "{err}");
    }
    let left: Vec<_> = walk(&cache);
    assert!(left.is_empty(), "an offline refusal left files: {left:?}");
    assert!(!dir.join("x.flac").exists());
    let _ = std::fs::remove_dir_all(dir);
}

/// #1428: offline with only the release the default updates in the cache, the refusal names that release, so a machine
/// with no network reads on with the files it has.
#[test]
fn offline_the_default_names_the_older_release_that_is_in_the_cache() {
    let dir = scratch("older-release");
    let cache = ggtts_models::Cache::new(dir.join("cache"));
    for p in ggtts_models::QWEN3_TTS_V005.files {
        // A file of the pinned size with the record of an earlier check: it is neither fetched nor read.
        let path = cache.path_for(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::File::create(&path).unwrap().set_len(p.size).unwrap();
        let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
        let mtime = mtime.duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let record = serde_json::json!({"sha256": p.sha256, "size": p.size, "mtime_ns": mtime.to_string()});
        let record_path = path.with_file_name(format!("{}.verified", p.file_name));
        std::fs::write(record_path, record.to_string()).unwrap();
    }
    let r = Command::new(BIN)
        .env("GGTTS_CACHE_DIR", cache.root())
        .args(["--text", "你好。", "--offline", "--out"])
        .arg(dir.join("x.flac"))
        .output()
        .unwrap();
    assert!(!r.status.success());
    let err = String::from_utf8_lossy(&r.stderr);
    let says = if cfg!(feature = "ggml") {
        "hk-cantonese-1.7b-v0.0.5 is in the cache and can be loaded now; hk-cantonese-1.7b needs a download: talker "
    } else {
        "no engines"
    };
    assert!(err.contains(says), "{err}");
    let _ = std::fs::remove_dir_all(dir);
}

/// #1391 AC6: a language a named release lacks is refused from the catalogue, for the load and for the one read with the
/// same sentence, each under its own option, with an empty cache and no download. A language it has goes on to the files,
/// which the empty cache then lacks. The default release has Mandarin (#1428).
#[test]
fn a_language_a_release_lacks_is_refused_with_an_empty_cache() {
    let dir = scratch("language");
    let (cache, stream) = (dir.join("cache"), dir.join("s.wav"));
    std::fs::write(&stream, b"an earlier run").unwrap();
    let run = |args: &[&str]| {
        let r = Command::new(BIN)
            .env("GGTTS_CACHE_DIR", &cache)
            .args(args)
            .args(["--text", "你好。", "--offline", "--stream"])
            .arg(&stream)
            .output()
            .unwrap();
        assert_eq!(r.status.code(), Some(2), "{args:?}");
        assert!(walk(&cache).is_empty(), "{args:?} left files in the cache");
        assert_eq!(std::fs::read(&stream).unwrap(), b"an earlier run", "{args:?}");
        String::from_utf8_lossy(&r.stderr).into_owned()
    };
    let goes_on = |args: &[&str]| {
        let on = run(args);
        assert!(!on.contains("refused"), "{args:?}: {on}");
        let missing = if cfg!(feature = "ggml") {
            "not in the cache"
        } else {
            "no engines"
        };
        assert!(on.contains(missing), "{args:?}: {on}");
    };
    for name in [
        "hk-cantonese-1.7b-v0.0.5",
        "hk-cantonese-1.7b-v0.0.5-q8",
        "hk-cantonese-0.6b",
    ] {
        let model = &["--model", name][..];
        let of_load = run(&[model, &["--language", "cmn"]].concat());
        let of_read = run(&[model, &["--read-language", "cmn"]].concat());
        assert!(
            of_read.contains("render.read_language: cmn (Mandarin) refused: ") && of_read.contains(name),
            "{of_read}"
        );
        assert_eq!(of_read.replace("render.read_language: ", "load.language: "), of_load);
        for flag in ["--language", "--read-language"] {
            goes_on(&[model, &[flag, "yue"]].concat());
        }
    }
    for model in [&[][..], &["--model", "hk-cantonese-1.7b-q8"]] {
        for flag in ["--language", "--read-language"] {
            goes_on(&[model, &[flag, "cmn"]].concat());
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn models_lists_every_release_with_its_size_licence_and_cache_state() {
    let dir = scratch("models-list");
    let r = Command::new(BIN)
        .env("GGTTS_CACHE_DIR", dir.join("cache"))
        .arg("--models")
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let out = String::from_utf8_lossy(&r.stdout);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "name\tengine\tsize\tlicence\tcache\tdefault");
    assert_eq!(lines.len(), 1 + ggtts_models::RELEASES.len(), "{out}");
    for (line, release) in lines[1..].iter().zip(ggtts_models::RELEASES) {
        let cells: Vec<&str> = line.split('\t').collect();
        assert_eq!(
            cells[..5],
            [
                release.name,
                release.engine,
                &ggtts_models::human(release.size()),
                &release.licences(),
                "not cached"
            ],
            "{line}"
        );
    }
    assert!(lines[1].ends_with("\tdefault"), "{out}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_named_model_offline_with_an_empty_cache_names_its_files_and_an_unknown_name_lists_the_known() {
    let dir = scratch("named");
    let cache = dir.join("cache");
    let run = |args: &[&str]| {
        let r = Command::new(BIN)
            .env("GGTTS_CACHE_DIR", &cache)
            .args(args)
            .args(["--text", "你好。", "--offline", "--out"])
            .arg(dir.join("x.flac"))
            .output()
            .unwrap();
        assert!(!r.status.success());
        String::from_utf8_lossy(&r.stderr).into_owned()
    };
    let existing = dir.join("x.flac");
    std::fs::write(&existing, b"previous recording").unwrap();
    let err = run(&["--model", "hk-cantonese-1.7b"]);
    assert_eq!(std::fs::read(&existing).unwrap(), b"previous recording");
    if cfg!(feature = "ggml") {
        for p in ggtts_models::QWEN3_TTS.files {
            assert!(err.contains(p.file_name) && err.contains(p.url), "{err}");
        }
    } else {
        assert!(err.contains("no engines"), "{err}");
    }
    let unknown = run(&["--model", "hk-cantonese-9b"]);
    assert!(
        unknown.contains("--model: hk-cantonese-9b") && unknown.contains(&ggtts_models::known_names()),
        "{unknown}"
    );
    let other = run(&["--engine", "kitten-tts-2", "--model", "hk-cantonese-1.7b"]);
    assert!(
        other.contains("is a qwen3-tts release, and the engine is kitten-tts-2"),
        "{other}"
    );
    // A path is still a path: a missing ./NAME fails as a file, not as a name.
    let path = run(&["--model", "./hk-cantonese-1.7b"]);
    assert!(!path.contains("known models"), "{path}");
    assert!(walk(&cache).is_empty(), "an offline refusal left files");
    let _ = std::fs::remove_dir_all(dir);
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                stack.push(e.path());
            } else {
                out.push(e.path());
            }
        }
    }
    out
}

fn timing_report(dir: &Path, extra: &[&str]) -> serde_json::Value {
    let report = dir.join(format!("timing-{}.json", extra.len()));
    let r = Command::new(BIN)
        .args(["--engine", "fake", "--text", "hello", "--log-level", "error", "--out"])
        .arg(dir.join(format!("out-{}.flac", extra.len())))
        .arg("--timing-report")
        .arg(&report)
        .args(extra)
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    json(&report)
}

#[test]
fn the_timing_report_records_every_model_file_and_the_schema_holds_it() {
    let dir = scratch("timing");
    let model = dir.join("an-unreleased-model.bin");
    std::fs::write(&model, b"an unreleased model").unwrap();
    let none = timing_report(&dir, &[]);
    assert_eq!(none["models"], serde_json::json!([]));
    let given = timing_report(&dir, &["--model", model.to_str().unwrap()]);
    let entry = &given["models"][0];
    assert_eq!(entry["role"], "model");
    assert_eq!(entry["source"], "path");
    assert_eq!(entry["path"], model.to_str().unwrap());
    assert!(entry["url"].is_null());
    // sha256 of b"an unreleased model", computed independently.
    assert_eq!(
        entry["sha256"],
        ggtts_models::sha256_file(&model).unwrap(),
        "the given file's own hash"
    );

    let schema = json(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/ggtts-timing-2.schema.json"));
    let validator = jsonschema::validator_for(&schema).expect("the published timing schema compiles");
    let cached = {
        let mut v = given.clone();
        v["models"] = serde_json::json!([{"role": "talker", "path": "/cache/models/x/talker.gguf",
            "sha256": "4eb27e5a3434d15ca818814b8e4f0f1941716654afb8543866732b62f9227041", "source": "cache",
            "url": "https://example.invalid/talker.gguf"}]);
        v
    };
    let older = {
        let mut v = none.clone();
        v.as_object_mut().unwrap().remove("models");
        v
    };
    for (what, report) in [
        ("no model", &none),
        ("a given model", &given),
        ("a cached model", &cached),
        ("a report from before models", &older),
    ] {
        let errors: Vec<String> = validator.iter_errors(report).map(|e| e.to_string()).collect();
        assert!(errors.is_empty(), "{what}: {errors:?}");
    }
    let plant = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut bad = cached.clone();
        edit(&mut bad["models"][0]);
        bad
    };
    let defects = [
        ("a short hash", plant(&|m| m["sha256"] = "4eb27e5a".into())),
        ("an unknown source", plant(&|m| m["source"] = "web".into())),
        (
            "a cached file with no url",
            plant(&|m| m["url"] = serde_json::Value::Null),
        ),
        ("a given path with a url", plant(&|m| m["source"] = "path".into())),
        (
            "no role",
            plant(&|m| {
                m.as_object_mut().unwrap().remove("role");
            }),
        ),
        ("an extra field", plant(&|m| m["trusted"] = true.into())),
    ];
    for (what, bad) in defects {
        assert!(!validator.is_valid(&bad), "the schema accepted {what}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn help_names_the_offline_switch_and_the_cache_override() {
    let r = Command::new(BIN).arg("--help").output().unwrap();
    let out = String::from_utf8_lossy(&r.stdout);
    assert!(out.contains("--offline") && out.contains("GGTTS_CACHE_DIR"), "{out}");
}

fn schema(name: &str, def: Option<&str>) -> jsonschema::Validator {
    let mut s = json(&Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../schemas/{name}")));
    if let Some(d) = def {
        s["$ref"] = serde_json::json!(format!("#/$defs/{d}"));
    }
    jsonschema::validator_for(&s).expect("the schema compiles")
}

/// Every report one render writes names the model file it used, by sha256: the timing report, the duration report,
/// the trace header, the instrument report and its run log, and a stderr line at the default log level. Each schema
/// holds the list and refuses a planted defect in it.
#[test]
fn every_report_a_render_writes_carries_its_model_files() {
    let dir = scratch("every-report");
    let model = dir.join("an-unreleased-model.bin");
    std::fs::write(&model, b"an unreleased model, for the record").unwrap();
    let story = dir.join("story.txt");
    std::fs::write(&story, "Title\nA short sentence.\n").unwrap();
    let report = dir.join("report");
    let instruments = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../instruments");
    let r = Command::new(BIN)
        .env("GGTTS_INSTRUMENTS_DIR", &instruments)
        .args(["--engine", "fake", "--story"])
        .arg(&story)
        .arg("--model")
        .arg(&model)
        .arg("--out")
        .arg(dir.join("out.flac"))
        .arg("--trace")
        .arg(dir.join("trace.jsonl"))
        .arg("--timing-report")
        .arg(dir.join("timing.json"))
        .arg("--report")
        .arg(&report)
        .args(["--instrument", "audio-levels"])
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let sha = ggtts_models::sha256_file(&model).unwrap();
    let want = serde_json::json!([{"role": "model", "path": model.to_str().unwrap(), "sha256": sha,
        "source": "path", "url": null}]);

    let stderr = String::from_utf8_lossy(&r.stderr);
    assert!(
        stderr.contains(&format!("model {} sha256 {sha} (path", model.display())),
        "no stderr line for the model at the default level: {stderr}"
    );
    let timing = json(&dir.join("timing.json"));
    let duration = json(&report.join("duration.json"));
    let merged = json(&report.join("report.json"));
    let header: serde_json::Value = serde_json::from_str(
        std::fs::read_to_string(dir.join("trace.jsonl"))
            .unwrap()
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    for (what, doc) in [
        ("timing", &timing),
        ("duration", &duration),
        ("report.json", &merged),
        ("trace header", &header),
    ] {
        assert_eq!(doc["models"], want, "{what}");
    }
    assert_eq!(header["model_sha256"], sha.as_str());
    let run_log = std::fs::read_to_string(report.join("run.log")).unwrap();
    assert!(run_log.contains(&format!("sha256 {sha} (path)")), "{run_log}");

    let checks = [
        ("timing", schema("ggtts-timing-2.schema.json", None), timing),
        ("duration", schema("ggtts-duration-1.schema.json", None), duration),
        (
            "report.json",
            schema("ggtts-report-2.schema.json", Some("report")),
            merged,
        ),
        ("trace header", schema("ggtts-trace-3.schema.json", None), header),
    ];
    for (what, validator, doc) in &checks {
        let errors: Vec<String> = validator.iter_errors(doc).map(|e| e.to_string()).collect();
        assert!(errors.is_empty(), "{what}: {errors:?}");
        let planted = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut bad = doc.clone();
            edit(&mut bad["models"][0]);
            bad
        };
        for (defect, bad) in [
            ("a short hash", planted(&|m| m["sha256"] = "abc".into())),
            ("an unknown source", planted(&|m| m["source"] = "web".into())),
            (
                "a given path with a url",
                planted(&|m| m["url"] = "https://example.invalid/m".into()),
            ),
        ] {
            assert!(!validator.is_valid(&bad), "{what} accepted {defect}");
        }
        let mut older = doc.clone();
        older.as_object_mut().unwrap().remove("models");
        assert!(
            validator.is_valid(&older),
            "{what}: a document from before models must stay valid"
        );
        // A render with a style instruction records it beside the model files; the fake engine takes none, so this
        // render has none and the field is absent, as it is for every render without one.
        assert!(doc.get("instruction").is_none(), "{what}: an instruction nobody gave");
        let mut instructed = doc.clone();
        instructed["instruction"] = "Speak slowly and softly.".into();
        let errors: Vec<String> = validator.iter_errors(&instructed).map(|e| e.to_string()).collect();
        assert!(errors.is_empty(), "{what} with an instruction: {errors:?}");
        instructed["instruction"] = "".into();
        assert!(!validator.is_valid(&instructed), "{what} accepted an empty instruction");
        instructed["instruction"] = 3.into();
        assert!(
            !validator.is_valid(&instructed),
            "{what} accepted an instruction that is not text"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}
