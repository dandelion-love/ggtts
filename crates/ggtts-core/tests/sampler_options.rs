//! #351: the Qwen3-TTS sampler settings, frame cap and language are load options of the shared table. Each is unset by
//! default (the engine's fixed value), read from its flag and from a document, refused by name on an engine without
//! them (kitten-tts-2, fake), refused with its reason when it asks for greedy decoding, and recorded when given.

use ggtts_core::capabilities::Capabilities;
use ggtts_core::engine::EngineInfo;
use ggtts_core::options::{check, descriptor, record, Options, SAMPLER};

fn flags(list: &[&str]) -> Options {
    let args: Vec<String> = list.iter().map(|s| s.to_string()).collect();
    Options::from_args(&args).unwrap_or_else(|e| panic!("{list:?}: {e}"))
}

/// A sample value for a key's flag: the first language, else a number every key takes.
fn sample(key: &str) -> &'static str {
    if key == "load.language" {
        "en"
    } else {
        "2"
    }
}

#[test]
fn every_setting_is_a_load_row_unset_by_default() {
    let d = Options::default();
    assert!(
        d.load.sampling().is_empty(),
        "unset by default: {:?}",
        d.load.sampling()
    );
    for key in SAMPLER {
        let row = descriptor(key).unwrap_or_else(|| panic!("{key} is a row"));
        assert_eq!(row.phase.name(), "load", "{key}");
        assert_eq!(row.default, "null", "{key}: unset is the engine's fixed value");
        assert!(!row.flags.is_empty() && !row.help.is_empty(), "{key}");
    }
}

#[test]
fn each_setting_is_read_from_its_flag_and_from_a_document() {
    for key in SAMPLER {
        let row = descriptor(key).unwrap();
        let o = flags(&[row.flags[0], sample(key)]);
        let given = o.load.sampling();
        assert_eq!(given.len(), 1, "{key}: {given:?}");
        assert!(given.contains_key(row.name), "{key}: {given:?}");
        let value = match key {
            "load.language" => "\"en\"",
            "load.subtalker_speculate" => "\"2\"",
            _ => "2",
        };
        let doc = format!(r#"{{"load": {{"{}": {value}}}}}"#, row.name);
        let o = Options::from_json(&doc).unwrap_or_else(|e| panic!("{doc}: {e}"));
        assert!(o.load.sampling().contains_key(row.name), "{doc}");
    }
    // A language the reference CLI does not take is refused by the table.
    let args: Vec<String> = ["--language", "yue"].iter().map(|s| s.to_string()).collect();
    assert!(Options::from_args(&args)
        .unwrap_err()
        .to_string()
        .contains("load.language"));
}

/// AC3: an engine without them refuses each one given, naming its key.
#[test]
fn an_engine_without_them_refuses_each_by_its_key() {
    for engine in ["kitten-tts-2", "fake"] {
        let caps = Capabilities::of(engine).unwrap();
        assert!(!caps.sampler, "{engine}");
        for key in SAMPLER {
            let row = descriptor(key).unwrap();
            let r = check(&flags(&[row.flags[0], sample(key)]), &caps).unwrap_err();
            assert_eq!(r.key, key, "{engine}");
            assert!(r.message.contains(engine), "{engine} {key}: {}", r.message);
        }
    }
    // Qwen3-TTS takes every one of them.
    let qwen = Capabilities::of("qwen3-tts").unwrap();
    assert!(qwen.sampler);
    for key in SAMPLER {
        let row = descriptor(key).unwrap();
        check(&flags(&[row.flags[0], sample(key)]), &qwen).unwrap_or_else(|e| panic!("{key}: {e}"));
    }
}

/// AC4: greedy decoding is refused with the reason, talker and sub-talker alike, and so is a repetition penalty the
/// sampler would divide by zero with.
#[test]
fn greedy_decoding_is_refused_with_the_reason() {
    let qwen = Capabilities::of("qwen3-tts").unwrap();
    for (flag, key, says) in [
        (
            "--temperature",
            "load.temperature",
            "greedy decoding does not terminate",
        ),
        (
            "--subtalker-temperature",
            "load.subtalker_temperature",
            "greedy decoding of the sub-talker does not terminate",
        ),
        ("--repetition-penalty", "load.repetition_penalty", "divides by it"),
    ] {
        for value in ["0", "-0.5"] {
            let r = check(&flags(&[flag, value]), &qwen).unwrap_err();
            assert_eq!(r.key, key, "{flag} {value}");
            assert!(r.message.contains(says), "{flag} {value}: {}", r.message);
        }
    }
}

/// Review of #351: a top-k of 1 keeps only the most likely token, which is greedy decoding by another name; it is
/// refused with the same reason, talker and sub-talker. Top-k 0 (off) and 2 are not.
#[test]
fn a_top_k_of_1_is_greedy_decoding_and_refused() {
    let qwen = Capabilities::of("qwen3-tts").unwrap();
    for (flag, key, says) in [
        ("--top-k", "load.top_k", "greedy decoding does not terminate"),
        (
            "--subtalker-top-k",
            "load.subtalker_top_k",
            "greedy decoding of the sub-talker does not terminate",
        ),
    ] {
        let r = check(&flags(&[flag, "1"]), &qwen).unwrap_err();
        assert_eq!(r.key, key);
        assert!(r.message.contains(says), "{flag}: {}", r.message);
        for ok in ["0", "2"] {
            check(&flags(&[flag, ok]), &qwen).unwrap_or_else(|e| panic!("{flag} {ok}: {e}"));
        }
    }
}

/// #628: speculative codebooks are a variant option of the sampler settings, off when unset, recorded in provenance
/// when given, refused by name on an engine without them (above), and refused by name beside a greedy sub-talker.
#[test]
fn speculative_codebooks_are_a_recorded_variant_and_never_run_with_a_greedy_sub_talker() {
    let row = descriptor("load.subtalker_speculate").unwrap();
    let variants = row.variants.expect("a variant option");
    let classes: Vec<(&str, &str)> = variants.iter().map(|v| (v.name, v.identity.name())).collect();
    assert_eq!(
        classes,
        [
            ("1", "exact"),
            ("2", "distribution"),
            ("4", "distribution"),
            ("8", "distribution")
        ]
    );
    assert!(
        row.help.contains("the same seed") && row.help.contains("different codes"),
        "{}",
        row.help
    );
    let schema = ggtts_core::options::schema();
    assert_eq!(
        schema["properties"]["load"]["properties"]["subtalker_speculate"]["x-ggtts-identity"]["4"],
        "distribution"
    );
    // Recorded when given, so every report and the trace header name K.
    let info = EngineInfo {
        family: "qwen3-tts".into(),
        backend: "cpu".into(),
        parity: "exact".into(),
    };
    let r = record(&flags(&["--subtalker-speculate", "4"]), &info);
    assert_eq!(r["sampling"], serde_json::json!({"subtalker_speculate": "4"}));
    // A value the table does not list is refused by its key.
    let args: Vec<String> = ["--subtalker-speculate", "3"].iter().map(|s| s.to_string()).collect();
    assert!(Options::from_args(&args)
        .unwrap_err()
        .to_string()
        .contains("subtalker_speculate"));
    // Beside a greedy sub-talker it is refused by the greedy setting's name, with the reason.
    let qwen = Capabilities::of("qwen3-tts").unwrap();
    for (flag, value, key) in [
        ("--subtalker-top-k", "1", "load.subtalker_top_k"),
        ("--subtalker-temperature", "0", "load.subtalker_temperature"),
    ] {
        let r = check(&flags(&["--subtalker-speculate", "4", flag, value]), &qwen).unwrap_err();
        assert_eq!(r.key, key, "{flag} {value}");
        assert!(r.message.contains("greedy decoding of the sub-talker"), "{}", r.message);
    }
    check(&flags(&["--subtalker-speculate", "4"]), &qwen).unwrap();
    // Measured on CPU only: K above 1 on CUDA is refused by its key until a CUDA run is recorded; off is not.
    let r = check(&flags(&["--subtalker-speculate", "4", "--device", "cuda"]), &qwen).unwrap_err();
    assert_eq!(r.key, "load.subtalker_speculate");
    assert!(r.message.contains("measured on CPU only"), "{}", r.message);
    check(&flags(&["--subtalker-speculate", "1", "--device", "cuda"]), &qwen).unwrap();
    check(&flags(&["--subtalker-speculate", "4", "--device", "cpu"]), &qwen).unwrap();
}

#[test]
fn the_record_carries_the_settings_given_and_only_those() {
    let info = EngineInfo {
        family: "qwen3-tts".into(),
        backend: "cpu".into(),
        parity: "exact".into(),
    };
    assert!(record(&Options::default(), &info).get("sampling").is_none());
    let o = flags(&["--temperature", "0.7", "--language", "en"]);
    let r = record(&o, &info);
    assert_eq!(r["sampling"], serde_json::json!({"temperature": 0.7, "language": "en"}));
    assert_eq!(
        ggtts_core::options::reported(&r).get("sampling"),
        Some(&r["sampling"]),
        "every report carries it"
    );
}
