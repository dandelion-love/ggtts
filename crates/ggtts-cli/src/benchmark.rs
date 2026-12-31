//! `ggtts-render --benchmark`: how fast this computer renders, as a small report its owner can share.
//!
//! It renders one text of each size of the size fixture (`ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json`), after one
//! that is not counted, and prints a `ggtts-benchmark/1` report (`schemas/ggtts-benchmark-1.schema.json`). Each render
//! is this program run again as a user would run it, measured by its own `--timing-report`, so the benchmark has no
//! render path of its own to drift from the real one.
//!
//! **It sends nothing.** The last line is a link to a filled-in GitHub issue form; the user reads it and decides. The
//! report holds the fields built in [`report`] and [`machine`] and no others: no user name, host name, path,
//! environment, text or audio (`docs/share-a-benchmark.md`, and the test of its field list).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ggtts_core::options;
use serde_json::{json, Value};

const SIZES: &str = include_str!("../../ggtts-qwen3-tts/fixtures/sizes/hk-sizes.json");
const FORM: &str = "https://github.com/dandelion-love/ggtts/issues/new?template=benchmark.yml";

/// Speech per character of these texts, for the estimate only: 183.6 s for their 637 on the default model.
const SECONDS_PER_CHAR: f64 = 0.29;

/// The options a benchmark takes: which model, and what it runs on. Everything else would make two reports differ in
/// a way the report does not say.
const TAKES: &[&str] = &[
    "load.engine",
    "load.model",
    "load.codec",
    "load.device",
    "load.threads",
    "load.profile",
    "load.offline",
];

pub const HELP: &str =
    "\nbenchmark: --benchmark measures how fast this computer renders eight Cantonese texts of 15 to 240 \
characters. It downloads the model first when it is not cached (never with --offline), prints a report of this \
computer's hardware and the timings, and then a link that opens the report as a public GitHub issue for you to read \
and submit. It sends nothing itself. It takes only --engine, --model, --codec, --device, --threads, --profile and \
--offline.";

struct Text {
    id: String,
    chars: u64,
    text: String,
}

/// One text of each size, shortest first.
fn texts() -> Vec<Text> {
    let all: Vec<Value> = serde_json::from_str(SIZES).expect("the size fixture is JSON");
    all.iter()
        .filter(|t| t["id"].as_str().is_some_and(|id| id.ends_with("-a")))
        .map(|t| Text {
            id: t["id"].as_str().unwrap_or_default().into(),
            chars: t["chars"].as_u64().unwrap_or_default(),
            text: t["text"].as_str().unwrap_or_default().into(),
        })
        .collect()
}

/// The command line without `--benchmark`, or why it is refused.
pub fn arguments(args: &[String]) -> Result<Vec<String>, String> {
    let rest: Vec<String> = args.iter().filter(|a| *a != "--benchmark").cloned().collect();
    for a in options::walk_args(&rest) {
        if !a.row.is_some_and(|d| TAKES.contains(&d.key().as_str())) {
            return Err(format!(
                "--benchmark takes only --engine, --model, --codec, --device, --threads, --profile and --offline, not {}",
                a.flag
            ));
        }
    }
    Ok(rest)
}

/// A directory of this run's own, removed with what the run wrote in it.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("ggtts-benchmark-{}", std::process::id()));
        std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Renders `text` as `ggtts-render --story` does, streaming, and returns its timing report.
fn time(program: &Path, args: &[String], dir: &Path, text: &Text) -> Result<Value, String> {
    let [story, audio, timing] = ["story.txt", "audio.wav", "timing.json"].map(|f| dir.join(f));
    // The first line of a story is its title, which is not read.
    std::fs::write(&story, format!("{}\n{}\n", text.id, text.text)).map_err(|e| format!("{}: {e}", story.display()))?;
    let status = Command::new(program)
        .args(args)
        .args(["--log-level", "error", "--stream-raw", "--story"])
        .arg(&story)
        .arg("--stream")
        .arg(&audio)
        .arg("--timing-report")
        .arg(&timing)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .map_err(|e| format!("could not start the render: {e}"))?;
    if !status.success() {
        return Err(format!(
            "the render of {} failed, so there is no benchmark result",
            text.id
        ));
    }
    let read = std::fs::read_to_string(&timing).map_err(|e| format!("{}: {e}", timing.display()))?;
    // `--timing-report` never replaces a file.
    std::fs::remove_file(&timing).map_err(|e| format!("{}: {e}", timing.display()))?;
    let report: Value = serde_json::from_str(&read).map_err(|e| format!("the timing report is not JSON: {e}"))?;
    if report["audio_seconds"].as_f64().is_none_or(|s| s <= 0.0) {
        return Err(format!(
            "the render of {} made no audio, so there is no benchmark result",
            text.id
        ));
    }
    Ok(report)
}

/// `value` as one short line of printable ASCII: what a system says about itself, made safe to paste anywhere.
fn line(value: &str) -> Option<String> {
    let kept: String = value
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() && !"`<>\"\\".contains(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    let joined: String = kept
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect();
    (!joined.is_empty()).then_some(joined)
}

/// The first line a command prints, or `None` when it is missing or fails.
fn says(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).lines().next().and_then(line))
        .flatten()
}

/// The value of `key` in a file of `key<separator>value` lines, unquoted.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn field(text: &str, key: &str, separator: char) -> Option<String> {
    text.lines()
        .filter_map(|l| l.split_once(separator))
        .find(|(k, _)| k.trim() == key)
        .and_then(|(_, v)| line(v.trim().trim_matches('"')))
}

/// The system's version, its processor's name and its memory in bytes, each where the system says.
fn system() -> (Option<String>, Option<String>, Option<u64>) {
    #[cfg(target_os = "macos")]
    return (
        says("/usr/bin/sw_vers", &["-productVersion"]),
        says("/usr/sbin/sysctl", &["-n", "machdep.cpu.brand_string"]),
        says("/usr/sbin/sysctl", &["-n", "hw.memsize"]).and_then(|v| v.parse().ok()),
    );
    #[cfg(windows)]
    return {
        let ask = |what: &str| says("powershell", &["-NoProfile", "-NonInteractive", "-Command", what]);
        (
            ask("(Get-CimInstance Win32_OperatingSystem).Version"),
            ask("(Get-CimInstance Win32_Processor | Select-Object -First 1).Name"),
            ask("(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory").and_then(|v| v.parse().ok()),
        )
    };
    #[cfg(target_os = "linux")]
    return {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        let kib = field(&read("/proc/meminfo"), "MemTotal", ':')
            .and_then(|v| v.split(' ').next().and_then(|n| n.parse::<u64>().ok()));
        (
            field(&read("/etc/os-release"), "PRETTY_NAME", '='),
            field(&read("/proc/cpuinfo"), "model name", ':'),
            kib.map(|k| k * 1024),
        )
    };
    #[allow(unreachable_code)]
    (None, None, None)
}

/// The computer, by what decides its speed. `timing` is a render's report, whose profile counted the cores.
fn machine(timing: &Value, device: &str) -> Value {
    let (version, chip, memory) = system();
    let facts = &timing["profile"]["facts"];
    json!({
        "os": std::env::consts::OS,
        "os_version": version,
        "arch": std::env::consts::ARCH,
        "chip": chip,
        "gpu": (device == "cuda")
            .then(|| says("nvidia-smi", &["--query-gpu=name", "--format=csv,noheader"]))
            .flatten(),
        "cores": facts["physical_cores"].as_u64(),
        "performance_cores": facts["performance_cores"].as_u64(),
        "memory_gb": memory.map(|b| (b as f64 / f64::from(1 << 30)).round() as u64),
    })
}

/// The released model whose files these are, or what else was rendered. Never a path.
fn model_name(engine: &str, models: &[Value]) -> String {
    let released = ggtts_models::RELEASES.iter().find(|r| {
        r.engine == engine
            && !models.is_empty()
            && models
                .iter()
                .all(|m| r.files.iter().any(|f| Some(f.sha256) == m["sha256"].as_str()))
    });
    match released {
        Some(r) => r.name.into(),
        None if models.is_empty() => engine.into(),
        None => "custom".into(),
    }
}

fn round(value: f64, places: i32) -> f64 {
    let k = 10f64.powi(places);
    (value * k).round() / k
}

/// The report: every field it may hold is named here and in [`machine`].
fn report(args: &options::Options, runs: &[(Text, Value)]) -> Value {
    let timing = &runs[0].1;
    let engine = timing["engine"].as_str().unwrap_or_default();
    let device = args.load.device.as_deref().unwrap_or("cpu");
    let models: Vec<Value> = timing["models"].as_array().cloned().unwrap_or_default();
    let (mut audio, mut render) = (0.0, 0.0);
    let rows: Vec<Value> = runs
        .iter()
        .map(|(text, t)| {
            let audio_s = t["audio_seconds"].as_f64().unwrap_or_default();
            let render_s = t["render_ms"].as_f64().unwrap_or_default() / 1000.0;
            audio += audio_s;
            render += render_s;
            json!({
                "id": text.id, "chars": text.chars,
                "audio_s": round(audio_s, 2), "render_s": round(render_s, 3), "rtf": round(render_s / audio_s, 3),
                "first_audio_s": t["stream"]["first_audio_ms"].as_f64().map(|ms| round(ms / 1000.0, 3)),
            })
        })
        .collect();
    let threads = args.load.threads.map(|n| n as u64).or_else(|| {
        timing["profile"]["filled"]["load.threads"]
            .as_str()
            .and_then(|n| n.parse().ok())
    });
    json!({
        "format": "ggtts-benchmark/1",
        "ggtts": {
            "version": ggtts_core::VERSION, "commit": ggtts_core::SOURCE_COMMIT, "ggml": ggtts_core::ggml::COMMIT,
        },
        "machine": machine(timing, device),
        "run": {
            "engine": engine, "device": device, "threads": threads,
            "profile": timing["profile"]["name"].as_str(), "scheduler": timing["scheduler"]["name"].as_str(),
            "model": model_name(engine, &models),
            "files": models
                .iter()
                .map(|m| json!({"role": m["role"].as_str(), "sha256": m["sha256"].as_str()}))
                .collect::<Vec<_>>(),
        },
        "texts": rows,
        "total": {"audio_s": round(audio, 2), "render_s": round(render, 3), "rtf": round(render / audio, 3)},
    })
}

/// `text` percent-encoded for a query value.
fn encoded(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The issue form, filled in with `report`.
fn link(report: &Value) -> String {
    let title = format!(
        "[Benchmark] {}, {}: RTF {}",
        report["machine"]["gpu"]
            .as_str()
            .or(report["machine"]["chip"].as_str())
            .unwrap_or("unknown chip"),
        report["run"]["model"].as_str().unwrap_or("?"),
        report["total"]["rtf"],
    );
    format!(
        "{FORM}&title={}&report={}",
        encoded(&title),
        encoded(&report.to_string())
    )
}

fn duration(seconds: f64) -> String {
    match (seconds / 60.0).ceil() {
        minutes if minutes > 1.0 => format!("{minutes} minutes"),
        _ => "a minute or less".into(),
    }
}

/// The report as JSON with one line for each part and each text, so all of it fits on a screen.
fn readable(report: &Value) -> String {
    let parts = report
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, value)| match value {
            Value::Array(rows) => {
                let rows: Vec<String> = rows.iter().map(|r| format!("    {r}")).collect();
                format!("  \"{key}\": [\n{}\n  ]", rows.join(",\n"))
            }
            _ => format!("  \"{key}\": {value}"),
        });
    format!("{{\n{}\n}}", parts.collect::<Vec<_>>().join(",\n"))
}

/// Says what will be downloaded: the size of `release`'s files that `cache` lacks.
fn download_notice(release: &ggtts_models::Release, cache: &ggtts_models::Cache) -> Result<Option<String>, String> {
    let mut missing = 0;
    for f in release.files {
        if !cache.check(f, &mut |_| {})? {
            missing += f.size;
        }
    }
    Ok((missing > 0).then(|| {
        format!(
            "The model {} is not on this computer yet: this downloads {}.",
            release.name,
            ggtts_models::human(missing)
        )
    }))
}

/// Runs the benchmark: progress and advice on stderr, the report alone on stdout.
pub fn run(rest: &[String], parsed: &options::Options, cache: &ggtts_models::Cache) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|e| format!("this program's own path: {e}"))?;
    let engine = match parsed.load.engine.as_str() {
        "auto" => "qwen3-tts",
        named => named,
    };
    let named = ggtts_models::select(engine, parsed.load.model.as_deref()).map_err(|m| format!("--model: {m}"))?;
    let release = named.or_else(|| {
        (parsed.load.model.is_none())
            .then(|| ggtts_models::defaults_for(engine))
            .flatten()
    });
    if let Some(release) = release.filter(|_| !parsed.load.offline) {
        if let Some(notice) = download_notice(release, cache)? {
            eprintln!("{notice}");
        }
    }
    eprintln!(
        "Measuring how fast this computer renders speech. This usually takes 2 to 20 minutes.\n\
         For a fair result, plug in the charger and close other apps. Nothing is sent anywhere."
    );
    let dir = Scratch::new()?;
    let texts = texts();
    // The first render reads the model from a cold disk and wakes the processor, so it is not counted.
    let first = time(&program, rest, &dir.0, &texts[0])?;
    let rtf = first["render_ms"].as_f64().unwrap_or_default() / 1000.0 / first["audio_seconds"].as_f64().unwrap_or(1.0);
    let load = first["load_ms"].as_f64().unwrap_or_default() / 1000.0;
    let speech: f64 = texts.iter().map(|t| t.chars as f64 * SECONDS_PER_CHAR).sum();
    eprintln!(
        "Warm-up done. Time left: about {}.",
        duration(speech * rtf + load * texts.len() as f64)
    );
    let count = texts.len();
    let mut runs = Vec::new();
    for (i, text) in texts.into_iter().enumerate() {
        let t = time(&program, rest, &dir.0, &text)?;
        eprintln!(
            "{} of {count}: {} characters, RTF {:.2}",
            i + 1,
            text.chars,
            t["render_rtf"].as_f64().unwrap_or_default()
        );
        runs.push((text, t));
    }
    let report = report(parsed, &runs);
    let rtf = report["total"]["rtf"].as_f64().unwrap_or_default();
    eprintln!(
        "\nResult: RTF {rtf:.2}. One second of speech takes {rtf:.2} seconds to make{}\n\nThe whole report:",
        if rtf < 1.0 {
            ", which is faster than real time."
        } else {
            ", which is slower than real time."
        }
    );
    println!("{}", readable(&report));
    eprintln!(
        "\nTo share it, open this link, read the form and press Create. The issue is public under your GitHub name.\n\n{}",
        link(&report)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_texts_are_one_of_each_size_shortest_first() {
        let targets: Vec<u64> = texts().iter().map(|t| t.chars).collect();
        assert_eq!(targets.len(), 8);
        assert!(targets.windows(2).all(|w| w[0] < w[1]), "{targets:?}");
    }

    #[test]
    fn what_a_system_says_is_made_one_plain_line() {
        assert_eq!(line("  Apple M3\tPro\n").as_deref(), Some("Apple M3 Pro"));
        assert_eq!(line("a`b<script>\u{202e}x").as_deref(), Some("a b script x"));
        assert_eq!(line("\n \u{1b}"), None);
        assert_eq!(line(&"x".repeat(200)).map(|l| l.len()), Some(80));
        assert_eq!(
            field("NAME=x\nPRETTY_NAME=\"Ubuntu 24.04\"\n", "PRETTY_NAME", '=').as_deref(),
            Some("Ubuntu 24.04")
        );
    }

    #[test]
    fn a_custom_file_is_named_by_no_path() {
        let release = ggtts_models::defaults_for("qwen3-tts").unwrap();
        let files: Vec<Value> = release
            .files
            .iter()
            .map(|f| json!({"role": f.role, "sha256": f.sha256}))
            .collect();
        assert_eq!(model_name("qwen3-tts", &files), release.name);
        let mine = [json!({"role": "talker", "path": "/home/me/my.gguf", "sha256": "00"})];
        assert_eq!(model_name("qwen3-tts", &mine), "custom");
        assert_eq!(model_name("fake", &[]), "fake");
    }

    #[test]
    fn a_download_is_announced_with_its_size_unless_cached() {
        let dir = std::env::temp_dir().join(format!("ggtts-benchmark-notice-{}", std::process::id()));
        let release = ggtts_models::defaults_for("qwen3-tts").unwrap();
        let notice = download_notice(release, &ggtts_models::Cache::new(dir))
            .unwrap()
            .unwrap();
        assert!(notice.contains(&ggtts_models::human(release.size())), "{notice}");
        assert!(notice.contains(release.name), "{notice}");
    }
}
