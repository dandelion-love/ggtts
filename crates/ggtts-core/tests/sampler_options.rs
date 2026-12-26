//! #351: the Qwen3-TTS sampler settings, frame cap and language are load options of the shared table. Each is unset by
//! default (the engine's fixed value), read from its flag and from a document, refused by name on an engine without
//! them (kitten-tts-2, fake), refused with its reason when it asks for greedy decoding, and recorded when given.

use ggtts_core::capabilities::Capabilities;
use ggtts_core::engine::EngineInfo;
use ggtts_core::options::{check, descriptor, record, reported, Options, LANGUAGES, SAMPLER};

fn flags(list: &[&str]) -> Options {
    let args: Vec<String> = list.iter().map(|s| s.to_string()).collect();
    Options::from_args(&args).unwrap_or_else(|e| panic!("{list:?}: {e}"))
}

/// The settings refused without speculation, so read beside it.
const NEEDS_SPECULATION: [&str; 2] = ["load.subtalker_draft_offsets", "load.subtalker_draft_tree"];

/// A sample value for a key's flag: the first language, else a number every key takes.
fn sample(key: &str) -> &'static str {
    match key {
        "load.language" => "en",
        "load.subtalker_draft_offsets" => "o.safetensors",
        "load.subtalker_draft_tree" => "t.json",
        "load.codec_runtime" => "ggml",
        "load.codec_litert" => "c.tflite",
        "load.cpu_threadpool" => "persistent",
        _ => "2",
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
        // Drafter offsets are refused without speculation, so they are read beside it.
        let mut given = vec![row.flags[0], sample(key)];
        if NEEDS_SPECULATION.contains(&key) {
            given.extend(["--subtalker-speculate", "2"]);
        }
        let o = flags(&given);
        let given = o.load.sampling();
        let expected = if NEEDS_SPECULATION.contains(&key) { 2 } else { 1 };
        assert_eq!(given.len(), expected, "{key}: {given:?}");
        assert!(given.contains_key(row.name), "{key}: {given:?}");
        let value = match key {
            "load.language" => "\"en\"",
            "load.subtalker_speculate" => "\"2\"",
            "load.subtalker_draft_offsets" => "\"o.safetensors\"",
            "load.subtalker_draft_tree" => "\"t.json\"",
            "load.codec_runtime" => "\"ggml\"",
            "load.codec_litert" => "\"c.tflite\"",
            "load.cpu_threadpool" => "\"persistent\"",
            _ => "2",
        };
        let doc = format!(r#"{{"load": {{"{}": {value}}}}}"#, row.name);
        let o = Options::from_json(&doc).unwrap_or_else(|e| panic!("{doc}: {e}"));
        assert!(o.load.sampling().contains_key(row.name), "{doc}");
    }
    // A value the list does not have is refused by the table. A regional tag is one: it is never shortened to `zh`.
    for value in ["zh-HK", "yue-HK", "Cantonese", "zh-yue", ""] {
        let args: Vec<String> = ["--language", value].iter().map(|s| s.to_string()).collect();
        let e = Options::from_args(&args).unwrap_err().to_string();
        assert!(e.contains("load.language"), "{value:?}: {e}");
        let doc = serde_json::json!({"load": {"language": value}}).to_string();
        let e = Options::from_json(&doc).unwrap_err().to_string();
        assert!(e.contains("load.language"), "{value:?}: {e}");
    }
}

/// #1391 AC1: `yue` and `cmn` are values of the one option, by its flag and in a document, and reach the record of what
/// a render was asked to do.
#[test]
fn cantonese_and_mandarin_are_values_of_the_language_option() {
    for value in ["yue", "cmn"] {
        let doc = format!(r#"{{"load": {{"language": "{value}"}}}}"#);
        for o in [flags(&["--language", value]), Options::from_json(&doc).unwrap()] {
            assert_eq!(o.load.language.as_deref(), Some(value));
            assert_eq!(o.load.sampling()["language"], value);
        }
    }
}

/// #1391 AC6: `render.read_language` takes the values of `load.language`, by its flag and in either document. Given, the
/// record, the reports and the trace header say so; not given, they are what they were before the option.
#[test]
fn a_reads_language_is_recorded_only_when_given() {
    let engine = ggtts_fake::latent::LatentFake::new(1);
    let info = ggtts_core::engine::Engine::info(&engine);
    let header = |record: &serde_json::Value| {
        let mut h = ggtts_core::trace::Header::for_engine(&engine, 1);
        h.set_reported(record);
        serde_json::Value::Object(ggtts_core::trace::Event::Trace(&h).to_json())
    };
    let profile = ggtts_core::engines::QWEN3_TTS_PROFILE;
    for value in LANGUAGES {
        let doc = format!(r#"{{"render": {{"read_language": "{value}"}}}}"#);
        for o in [
            flags(&["--read-language", value]),
            Options::from_json(&doc).unwrap(),
            Options::from_render_json(&doc).unwrap(),
        ] {
            assert_eq!(o.render.read_language.as_deref(), Some(*value));
            // The load's own option is another one.
            assert_eq!(o.load.language, None);
            let opts = o.render_options(&profile).unwrap();
            assert_eq!(opts.read_language.as_deref(), Some(*value));
            let record = record(&o, info);
            assert_eq!(record["read_language"], *value);
            assert!(record.get("sampling").is_none(), "{record}");
            assert_eq!(reported(&record)["read_language"], *value);
            assert_eq!(header(&record)["read_language"], *value);
        }
    }
    let unset = Options::default();
    assert_eq!(unset.render_options(&profile).unwrap().read_language, None);
    assert!(!unset.to_json().to_string().contains("read_language"));
    let record = record(&unset, info);
    assert!(record.get("read_language").is_none(), "{record}");
    assert!(reported(&record).is_empty(), "{record}");
    assert!(header(&record).get("read_language").is_none());

    // A language ggtts has no name for is refused as a document is read, like the load's.
    let r = Options::from_render_json(r#"{"render": {"read_language": "zh-HK"}}"#).unwrap_err();
    assert_eq!(r.key, "render.read_language");
    assert!(r.message.contains("cmn"), "{r}");
}

/// An engine that takes no language refuses it for a read as it does for a load, naming the option and who takes it.
#[test]
fn an_engine_without_a_language_refuses_one_for_a_read() {
    for engine in ["kitten-tts-2", "fake", "voxcpm"] {
        let caps = Capabilities::of(engine).unwrap();
        let of_read = check(&flags(&["--read-language", "cmn"]), &caps).unwrap_err();
        let of_load = check(&flags(&["--language", "cmn"]), &caps).unwrap_err();
        assert_eq!(of_read.key, "render.read_language", "{engine}");
        assert_eq!(of_read.message, of_load.message, "{engine}");
        assert_eq!(
            of_read.message,
            format!("the {engine} engine does not take the language (supported only by the qwen3-tts engine)")
        );
        check(&Options::default(), &caps).unwrap();
    }
    for engine in ["qwen3-tts", "fake-latent"] {
        check(&flags(&["--read-language", "cmn"]), &Capabilities::of(engine).unwrap()).unwrap();
    }
}

/// #1391 AC1: every published schema that lists the languages lists the option's own, so a report of a `yue` read
/// passes its schema. The formats that are written today carry a read's language too; the older ones do not.
#[test]
fn every_schema_lists_the_options_languages() {
    fn lists<'a>(v: &'a serde_json::Value, key: &str, found: &mut Vec<&'a serde_json::Value>) {
        match v {
            serde_json::Value::Object(m) => {
                if let Some(e) = m.get(key).and_then(|l| l.get("enum")) {
                    found.push(e);
                }
                m.values().for_each(|v| lists(v, key, found));
            }
            serde_json::Value::Array(a) => a.iter().for_each(|v| lists(v, key, found)),
            _ => {}
        }
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
    let (mut with, mut with_a_reads) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let schema: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for (key, with) in [("language", &mut with), ("read_language", &mut with_a_reads)] {
            let mut found = Vec::new();
            lists(&schema, key, &mut found);
            for list in &found {
                assert_eq!(**list, serde_json::json!(LANGUAGES), "{} {key}", path.display());
            }
            if !found.is_empty() {
                with.push(path.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
    }
    with.sort();
    with_a_reads.sort();
    assert_eq!(
        with_a_reads,
        [
            "ggtts-duration-1.schema.json",
            "ggtts-options-1.schema.json",
            "ggtts-timing-2.schema.json",
            "ggtts-timing-3.schema.json",
            "ggtts-trace-3.schema.json",
        ]
    );
    assert_eq!(
        with,
        [
            "ggtts-duration-1.schema.json",
            "ggtts-options-1.schema.json",
            "ggtts-timing-1.schema.json",
            "ggtts-timing-2.schema.json",
            "ggtts-timing-3.schema.json",
            "ggtts-trace-2.schema.json",
            "ggtts-trace-3.schema.json",
        ]
    );
}

/// AC3: an engine without them refuses each one given, naming its key.
#[test]
fn an_engine_without_them_refuses_each_by_its_key() {
    for engine in ["kitten-tts-2", "fake"] {
        let caps = Capabilities::of(engine).unwrap();
        assert!(!caps.has("sampler.tokens"), "{engine}");
        for key in SAMPLER {
            let row = descriptor(key).unwrap();
            let r = check(&flags(&[row.flags[0], sample(key)]), &caps).unwrap_err();
            assert_eq!(r.key, key, "{engine}");
            assert!(r.message.contains(engine), "{engine} {key}: {}", r.message);
        }
    }
    // Qwen3-TTS takes every one of them.
    let qwen = Capabilities::of("qwen3-tts").unwrap();
    assert!(qwen.has("sampler.tokens"));
    for key in SAMPLER {
        // Bar the settings of a kind of engine it is not: a flow's.
        if ggtts_core::options::needs(key).is_some_and(|k| !qwen.has(k)) {
            assert!(key.starts_with("load.flow_"), "{key}");
            continue;
        }
        let row = descriptor(key).unwrap();
        let mut given = vec![row.flags[0], sample(key)];
        if NEEDS_SPECULATION.contains(&key) {
            given.extend(["--subtalker-speculate", "2"]);
        }
        if key == "load.codec_litert" {
            given.extend(["--codec-runtime", "litert-cpu"]);
        }
        check(&flags(&given), &qwen).unwrap_or_else(|e| panic!("{key}: {e}"));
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

/// #685: trained drafter offsets are a path the record names, and are refused by their key without speculation,
/// where they would do nothing.
#[test]
fn drafter_offsets_need_speculation_and_are_recorded() {
    let qwen = Capabilities::of("qwen3-tts").unwrap();
    for extra in [&[][..], &["--subtalker-speculate", "1"][..]] {
        let mut given = vec!["--subtalker-draft-offsets", "o.safetensors"];
        given.extend(extra);
        let r = check(&flags(&given), &qwen).unwrap_err();
        assert_eq!(r.key, "load.subtalker_draft_offsets", "{given:?}");
        assert!(r.message.contains("load.subtalker_speculate above 1"), "{}", r.message);
    }
    let o = flags(&[
        "--subtalker-speculate",
        "4",
        "--subtalker-draft-offsets",
        "o.safetensors",
    ]);
    check(&o, &qwen).unwrap();
    let info = EngineInfo {
        family: "qwen3-tts".into(),
        backend: "cpu".into(),
        parity: "exact".into(),
    };
    assert_eq!(
        record(&o, &info)["sampling"],
        serde_json::json!({"subtalker_speculate": "4", "subtalker_draft_offsets": "o.safetensors"})
    );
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

/// #724: a draft tree is a path the record names, refused by its key without speculation, where it would do nothing.
#[test]
fn a_draft_tree_needs_speculation_and_is_recorded() {
    let qwen = Capabilities::of("qwen3-tts").unwrap();
    for extra in [&[][..], &["--subtalker-speculate", "1"][..]] {
        let mut given = vec!["--subtalker-draft-tree", "t.json"];
        given.extend(extra);
        let r = check(&flags(&given), &qwen).unwrap_err();
        assert_eq!(r.key, "load.subtalker_draft_tree", "{given:?}");
        assert!(r.message.contains("load.subtalker_speculate above 1"), "{}", r.message);
    }
    let o = flags(&["--subtalker-speculate", "2", "--subtalker-draft-tree", "t.json"]);
    check(&o, &qwen).unwrap();
    let info = EngineInfo {
        family: "qwen3-tts".into(),
        backend: "cpu".into(),
        parity: "exact".into(),
    };
    assert_eq!(
        record(&o, &info)["sampling"],
        serde_json::json!({"subtalker_speculate": "2", "subtalker_draft_tree": "t.json"})
    );
}

/// #583, #758, #800: the codec runtime. Each LiteRT runtime needs its file, the file is refused beside ggml named, and
/// a build without LiteRT refuses a named LiteRT runtime under the option's key.
#[test]
fn the_codec_runtime_is_refused_where_it_cannot_run() {
    let qwen = Capabilities::of("qwen3-tts").unwrap();
    let r = check(&flags(&["--codec-runtime", "litert-gpu"]), &qwen).unwrap_err();
    assert_eq!(r.key, "load.codec_runtime");
    assert!(
        r.message.starts_with("litert-gpu needs load.codec_litert"),
        "{}",
        r.message
    );
    let gpu = flags(&["--codec-runtime", "litert-gpu", "--codec-litert", "c.tflite"]);
    check(&gpu, &qwen).unwrap();
    let r = check(&flags(&["--codec-runtime", "litert-cpu"]), &qwen).unwrap_err();
    assert_eq!(r.key, "load.codec_runtime");
    assert!(r.message.contains("load.codec_litert"), "{}", r.message);
    // #800: a file with no runtime named is the default, the fastest LiteRT runtime that loads; a file with ggml
    // named is refused, since ggml would not read it.
    let file_only = flags(&["--codec-litert", "c.tflite"]);
    check(&file_only, &qwen).unwrap();
    let r = check(
        &flags(&["--codec-runtime", "ggml", "--codec-litert", "c.tflite"]),
        &qwen,
    )
    .unwrap_err();
    assert_eq!(r.key, "load.codec_litert");
    assert!(r.message.contains("unset"), "{}", r.message);
    let both = flags(&["--codec-runtime", "litert-cpu", "--codec-litert", "c.tflite"]);
    check(&both, &qwen).unwrap();
    check(&flags(&["--codec-runtime", "ggml"]), &qwen).unwrap();
    // A build without LiteRT lists ggml only, and refuses both LiteRT runtimes by their key.
    let unbuilt = qwen.clone().compiled_codec_runtimes(false);
    assert_eq!(unbuilt.codec_runtimes, vec!["ggml"]);
    let r = check(&both, &unbuilt).unwrap_err();
    assert_eq!(r.key, "load.codec_runtime");
    assert_eq!(check(&gpu, &unbuilt).unwrap_err().key, "load.codec_runtime");
    // Unnamed, a build without LiteRT decodes on ggml rather than refusing (#800).
    check(&file_only, &unbuilt).unwrap();
    assert_eq!(
        qwen.compiled_codec_runtimes(true).codec_runtimes,
        vec!["ggml", "litert-cpu", "litert-gpu", "litert-gpu-fp16"]
    );
}

/// #759: the GPU decode at fp16 is its own value, `litert-gpu-fp16`. It parses from the flag and from a document,
/// needs its file like every LiteRT runtime, and is refused under its key where LiteRT is not built and on an engine
/// without LiteRT. It is never the default: unset is ggml, and `litert-gpu` names itself, not fp16.
#[test]
fn the_fp16_gpu_decode_is_its_own_opt_in_value() {
    let qwen = Capabilities::of("qwen3-tts").unwrap();
    let fp16 = flags(&["--codec-runtime", "litert-gpu-fp16", "--codec-litert", "c.tflite"]);
    assert_eq!(fp16.load.codec_runtime.as_deref(), Some("litert-gpu-fp16"));
    check(&fp16, &qwen).unwrap();
    let doc = Options::from_json(
        r#"{"version": 1, "load": {"codec_runtime": "litert-gpu-fp16", "codec_litert": "c.tflite"}}"#,
    )
    .unwrap_or_else(|e| panic!("{}", e.message));
    assert_eq!(doc.load.codec_runtime.as_deref(), Some("litert-gpu-fp16"));
    check(&doc, &qwen).unwrap();
    let r = check(&flags(&["--codec-runtime", "litert-gpu-fp16"]), &qwen).unwrap_err();
    assert_eq!(r.key, "load.codec_runtime");
    assert!(
        r.message.starts_with("litert-gpu-fp16 needs load.codec_litert"),
        "{}",
        r.message
    );
    // Where it cannot run: a build without LiteRT (every platform but the LiteRT builds), and an engine with none.
    let unbuilt = qwen.clone().compiled_codec_runtimes(false);
    assert_eq!(check(&fp16, &unbuilt).unwrap_err().key, "load.codec_runtime");
    for engine in ["kitten-tts-2", "fake"] {
        let caps = Capabilities::of(engine).unwrap();
        assert_eq!(check(&fp16, &caps).unwrap_err().key, "load.codec_runtime", "{engine}");
    }
    // Never the default, and no other value is it.
    assert_eq!(Options::default().load.codec_runtime, None);
    let gpu = flags(&["--codec-runtime", "litert-gpu", "--codec-litert", "c.tflite"]);
    assert_eq!(gpu.load.codec_runtime.as_deref(), Some("litert-gpu"));
    assert_eq!(descriptor("load.codec_runtime").unwrap().default, "null");
}

/// #800: the default scheduler is recorded as the one it runs: overlapped on qwen3-tts, sequential on an engine that
/// does not split and where overlapped would refuse (every chunk streamed by frame). A named scheduler is recorded as
/// named.
#[test]
fn the_default_scheduler_is_recorded_as_the_one_that_runs() {
    let info = |family: &str| EngineInfo {
        family: family.into(),
        backend: "cpu".into(),
        parity: "exact".into(),
    };
    let named = |o: &Options, family: &str| record(o, &info(family))["scheduler"].clone();
    let exact = |name: &str| serde_json::json!({"name": name, "identity": "exact"});
    let unset = flags(&[]);
    assert_eq!(unset.render.scheduler, "auto");
    assert_eq!(named(&unset, "qwen3-tts"), exact("overlapped"));
    assert_eq!(named(&unset, "kitten-tts-2"), exact("sequential"));
    assert_eq!(
        named(&flags(&["--stream-unit", "frame_all"]), "qwen3-tts"),
        exact("sequential")
    );
    assert_eq!(
        named(&flags(&["--scheduler", "sequential"]), "qwen3-tts"),
        exact("sequential")
    );
}

/// #1236: on VoxCPM2 a named LiteRT runtime is satisfied by the flow head's LiteRT file alone, and still refused
/// with no LiteRT file at all.
#[test]
fn a_named_litert_runtime_takes_another_parts_litert_file() {
    let vox = Capabilities::of("voxcpm").unwrap();
    check(
        &flags(&["--codec-runtime", "litert-cpu", "--file", "flow_litert=f.tflite"]),
        &vox,
    )
    .unwrap();
    let r = check(&flags(&["--codec-runtime", "litert-cpu"]), &vox).unwrap_err();
    assert_eq!(r.key, "load.codec_runtime");
    assert!(r.message.contains("flow_litert"), "{}", r.message);
}
