//! `ggtts-render --benchmark` (#1477): the report's fields, that it says nothing private, and what it refuses.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_ggtts-render");

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Runs the benchmark on the fake engine, which needs no model, as a user with a telling name in telling places.
fn benchmark(home: &Path, args: &[&str]) -> Output {
    let tmp = home.join("private-tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    Command::new(BIN)
        .args(["--benchmark", "--engine", "fake"])
        .args(args)
        .envs([
            ("USER", "secretuser"),
            ("USERNAME", "secretuser"),
            ("LOGNAME", "secretuser"),
        ])
        .envs([
            ("HOSTNAME", "secrethost"),
            ("COMPUTERNAME", "secrethost"),
            ("GGTTS_SECRET", "secretvalue"),
        ])
        // A setting the report has no field for: it would fail the render, so a passing run shows it was removed.
        .env("GGTTS_LOG_LEVEL", "not-a-level")
        .envs([("TMPDIR", &tmp), ("TMP", &tmp), ("TEMP", &tmp)])
        .output()
        .unwrap()
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ggtts-secretuser-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Every key in `v`, as `a.b.c`, with list items as one.
fn fields(v: &Value, at: &str, out: &mut std::collections::BTreeSet<String>) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                fields(v, &format!("{at}.{k}"), out);
            }
        }
        Value::Array(a) => a.iter().for_each(|v| fields(v, at, out)),
        _ => {
            out.insert(at.trim_start_matches('.').to_string());
        }
    }
}

#[test]
fn the_report_holds_the_listed_fields_and_nothing_private() {
    let home = scratch("report");
    let r = benchmark(&home, &["--threads", "1"]);
    let (out, err) = (
        String::from_utf8(r.stdout).unwrap(),
        String::from_utf8(r.stderr).unwrap(),
    );
    assert!(r.status.success(), "{err}");
    let report: Value = serde_json::from_str(&out).expect("stdout is the report alone");

    let schema = std::fs::read_to_string(root().join("schemas/ggtts-benchmark-1.schema.json")).unwrap();
    let schema: Value = serde_json::from_str(&schema).unwrap();
    let validator = jsonschema::validator_for(&schema).expect("the published schema compiles");
    let errors: Vec<String> = validator.iter_errors(&report).map(|e| e.to_string()).collect();
    assert!(errors.is_empty(), "{errors:?}\n{out}");
    let mut extra = report.clone();
    extra["machine"]["host"] = "x".into();
    assert!(
        !validator.is_valid(&extra),
        "a field the schema does not list is refused"
    );

    // The whole list, so a new field is a decision made here too. The fake engine has no `run.files`.
    let mut got = std::collections::BTreeSet::new();
    fields(&report, "", &mut got);
    let want = "format ggtts.commit ggtts.ggml ggtts.version machine.arch machine.chip machine.cores machine.gpu \
        machine.memory_gb machine.os machine.os_version machine.performance_cores run.device run.engine run.model \
        run.profile run.scheduler run.threads texts.audio_s texts.chars texts.first_audio_s texts.id texts.render_s \
        texts.rtf total.audio_s total.render_s total.rtf";
    assert_eq!(
        got.iter().map(String::as_str).collect::<Vec<_>>(),
        want.split_whitespace().collect::<Vec<_>>()
    );
    assert_eq!(report["texts"].as_array().unwrap().len(), 8);
    assert_eq!(report["run"]["threads"], 1);

    for private in ["secretuser", "secrethost", "secretvalue", "private-tmp"] {
        assert!(
            !out.contains(private) && !err.contains(private),
            "{private} is in the output"
        );
    }
    assert!(!out.contains('。'), "the texts are named by id, not quoted");
    assert_eq!(
        std::fs::read_dir(home.join("private-tmp")).unwrap().count(),
        0,
        "the run removes its files"
    );

    // The link is the last thing said, and carries this report to the form in this repository.
    let link = err.trim_end().lines().last().unwrap();
    let query = link
        .strip_prefix("https://github.com/dandelion-love/ggtts/issues/new?template=benchmark.yml&title=")
        .unwrap_or_else(|| panic!("{link}"));
    let carried = percent_decoded(query.split_once("&report=").unwrap().1);
    assert_eq!(serde_json::from_str::<Value>(&carried).unwrap(), report);
    assert!(link.len() < 6000, "GitHub refuses a long address: {}", link.len());
    let form = std::fs::read_to_string(root().join(".github/ISSUE_TEMPLATE/benchmark.yml")).unwrap();
    assert!(
        form.lines().any(|l| l.trim() == "id: report"),
        "the form has the field that the link fills"
    );
    let _ = std::fs::remove_dir_all(home);
}

fn percent_decoded(text: &str) -> String {
    let (mut out, mut bytes) = (Vec::new(), text.bytes());
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'%' => {
                let hex = [bytes.next().unwrap(), bytes.next().unwrap()];
                u8::from_str_radix(std::str::from_utf8(&hex).unwrap(), 16).unwrap()
            }
            b => b,
        });
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn an_option_that_would_change_what_is_measured_is_refused() {
    let home = scratch("refused");
    for (args, named) in [
        (&["--out", "x.flac"][..], "--out"),
        (&["--text", "hello"][..], "--text"),
        (&["--scheduler", "sequential"][..], "--scheduler"),
        (&["--bogus"][..], "--bogus"),
    ] {
        let r = benchmark(&home, args);
        let err = String::from_utf8(r.stderr).unwrap();
        assert_eq!(r.status.code(), Some(2), "{err}");
        assert!(r.stdout.is_empty());
        assert!(
            err.contains("--benchmark takes only") && err.trim_end().ends_with(&format!("not {named}")),
            "{err}"
        );
    }
    let _ = std::fs::remove_dir_all(home);
}

/// Another engine's release is found by its name alone, and one that needs a voice says so before any download.
#[test]
fn a_released_model_is_taken_by_name_whatever_its_engine() {
    let home = scratch("named");
    let run = |name: &str| {
        let r = Command::new(BIN)
            .args(["--benchmark", "--offline", "--model", name])
            .env("GGTTS_CACHE_DIR", home.join("empty"))
            .output()
            .unwrap();
        assert_eq!(r.status.code(), Some(2));
        String::from_utf8(r.stderr).unwrap()
    };
    for r in ggtts_models::RELEASES {
        let err = run(r.name);
        assert!(!err.contains("and the engine is"), "{}: {err}", r.name);
        assert_eq!(
            err.contains("needs a prepared voice"),
            r.requires_voice,
            "{}: {err}",
            r.name
        );
    }
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn a_render_that_fails_gives_no_report() {
    let home = scratch("fails");
    let r = benchmark(&home, &["--device", "cuda"]);
    let err = String::from_utf8(r.stderr).unwrap();
    assert_eq!(r.status.code(), Some(2), "{err}");
    assert!(r.stdout.is_empty() && !err.contains("issues/new"), "{err}");
    assert!(err.contains("there is no benchmark result"), "{err}");
    let _ = std::fs::remove_dir_all(home);
}
