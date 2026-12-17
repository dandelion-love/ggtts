//! `ggtts-render --scheduler batched` on a real talker names its batches in the record its reports carry: the timing
//! report and the duration report list `batches`, and the timing report's component times are all measured, the code
//! predictor's prefill included (#814). A `sequential` render of the same story lists none.
//!
//! Needs the tiny fixture (`scripts/tiny_fixture.sh`): `GGTTS_TINY_TALKER` and `GGTTS_CODEC`.
//!
//! ```text
//! eval "$(scripts/tiny_fixture.sh)"
//! cargo test --release -p ggtts-cli --features ggml --test batched_cli -- --ignored --nocapture
//! ```
#![cfg(feature = "ggml")]

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn env_path(name: &str) -> PathBuf {
    PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("set {name} (see scripts/tiny_fixture.sh)")))
}

fn json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
#[ignore = "needs GGTTS_TINY_TALKER and GGTTS_CODEC (scripts/tiny_fixture.sh)"]
fn a_batched_render_lists_its_batches_and_measures_every_component() {
    let (talker, codec) = (env_path("GGTTS_TINY_TALKER"), env_path("GGTTS_CODEC"));
    let dir = std::env::temp_dir().join(format!("ggtts-batched-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let story = dir.join("story.txt");
    std::fs::write(&story, "飲茶\n\n你好。今日天氣好好。我哋去飲茶。食完再傾。聽日見。\n").unwrap();
    for scheduler in ["sequential", "batched"] {
        let (out, timing, duration) = (
            dir.join(format!("{scheduler}.flac")),
            dir.join(format!("{scheduler}.timing.json")),
            dir.join(format!("{scheduler}.duration.json")),
        );
        let o = Command::new(env!("CARGO_BIN_EXE_ggtts-render"))
            .arg("--model")
            .arg(&talker)
            .arg("--codec")
            .arg(&codec)
            .arg("--story")
            .arg(&story)
            .args([
                "--chunk-ceiling",
                "6",
                "--max-frames",
                "40",
                "--threads",
                "4",
                "--scheduler",
                scheduler,
            ])
            .arg("--out")
            .arg(&out)
            .arg("--timing-report")
            .arg(&timing)
            .arg("--duration-report")
            .arg(&duration)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{scheduler}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        let (t, d) = (json(&timing), json(&duration));
        println!("{scheduler}: batches {} components {}", t["batches"], t["components"]);
        if scheduler == "batched" {
            let batches = t["batches"].as_array().expect("the timing report lists batches");
            assert!(!batches.is_empty() && batches.iter().all(|b| b.as_array().is_some_and(|b| b.len() >= 2)));
            assert_eq!(d["batches"], t["batches"], "the duration report lists the same batches");
        } else {
            assert!(
                t["batches"].is_null() && d["batches"].is_null(),
                "{scheduler} lists batches"
            );
        }
        let components = t["components"].as_object().expect("components measured");
        let schema = json(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/ggtts-timing-2.schema.json"));
        let validator = jsonschema::validator_for(&schema).unwrap();
        assert!(validator.is_valid(&t), "{scheduler}: invalid timing report {t}");
        if scheduler == "batched" {
            let bins = components["batch_by_live_rows"].as_array().unwrap();
            assert_eq!(bins.len(), 4);
            for name in [
                "talker_steps",
                "talker_step_ns",
                "code_predictor_calls",
                "code_predictor_ns",
            ] {
                let sum: u64 = bins.iter().map(|bin| bin[name].as_u64().unwrap()).sum();
                assert!(
                    sum > 0 && sum <= components[name].as_u64().unwrap(),
                    "{name}: batch bins {sum}, all passes {}",
                    components[name]
                );
            }
        } else {
            assert!(components["batch_by_live_rows"].is_null());
        }
        for name in [
            "talker_prefill_ns",
            "talker_step_ns",
            "talker_steps",
            "code_predictor_ns",
            "code_predictor_calls",
            "code_predictor_prefill_ns",
        ] {
            assert!(
                components[name].as_u64().is_some_and(|v| v > 0),
                "{scheduler}: {name} is {}",
                components[name]
            );
        }
    }
    std::fs::remove_dir_all(&dir).ok();
}
