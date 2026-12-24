//! Each option names the capability key it needs, each engine declares its keys, and refusals come from that data.

use ggtts_core::capabilities::{Capabilities, KEYS, SETTINGS_KEYS};
use ggtts_core::engines::{declaring, REGISTRY};
use ggtts_core::options::{check, frame_cap, needs, Options, SAMPLER, TABLE};

fn flags(list: &[&str]) -> Options {
    let args: Vec<String> = list.iter().map(|s| s.to_string()).collect();
    Options::from_args(&args).unwrap_or_else(|e| panic!("{list:?}: {e}"))
}

/// The keys of the engine-settings group: what [`SAMPLER`] lists.
const SETTINGS: &[&str] = SETTINGS_KEYS;

#[test]
fn every_row_that_needs_a_key_names_a_known_one() {
    for d in TABLE.iter() {
        if let Some(key) = d.needs {
            assert!(
                KEYS.iter().any(|(k, _)| *k == key),
                "{} needs unknown key {key}",
                d.key()
            );
        }
    }
    // Every key is needed by at least one option, so none is declared for nothing.
    for (key, words) in KEYS {
        assert!(TABLE.iter().any(|d| d.needs == Some(*key)), "no option needs {key}");
        assert!(!words.is_empty(), "{key}");
    }
    // The settings list is exactly the load's rows of the settings keys. A read may have one of its own
    // (`render.read_language`), which is no setting of the load.
    let mut rows: Vec<String> = TABLE
        .iter()
        .filter(|d| d.needs.is_some_and(|k| SETTINGS.contains(&k)))
        .map(|d| d.key())
        .filter(|k| k != "render.read_language")
        .collect();
    rows.sort();
    let mut listed: Vec<String> = SAMPLER.iter().map(|k| k.to_string()).collect();
    listed.sort();
    assert_eq!(rows, listed);
}

/// The sampler group is split: each option of the old group names one of its parts.
#[test]
fn the_sampler_group_is_split_by_key() {
    for (key, want) in [
        ("load.top_k", "sampler.tokens"),
        ("load.top_p", "sampler.tokens"),
        ("load.repetition_penalty", "sampler.tokens"),
        ("load.temperature", "sampler.temperature"),
        ("load.subtalker_top_k", "sampler.subtalker"),
        ("load.subtalker_threads", "sampler.subtalker"),
        ("load.language", "language"),
        ("load.max_frames", "length_cap"),
        ("load.max_audio_s", "length_cap"),
        ("load.codec_runtime", "codec_runtime"),
        ("load.codec_litert", "codec_runtime"),
        ("load.decoder_threads", "decoder_threads"),
        ("load.cpu_threadpool", "threadpool"),
        ("load.speaker", "speakers"),
        ("load.kitten_full_head", "full_head"),
        ("render.instruction", "instruction"),
        ("render.steer", "steering"),
        ("render.read_language", "language"),
    ] {
        assert_eq!(needs(key), Some(want), "{key}");
    }
    assert_eq!(needs("load.threads"), None, "every engine takes it");
    assert_eq!(needs("load.nope"), None);
}

/// A registered engine declares only keys that are handled: listed in [`KEYS`] and needed by an option. A planted
/// declaration of a key nothing handles is found.
#[test]
fn no_registered_engine_declares_a_key_nothing_handles() {
    for row in REGISTRY {
        let caps = (row.capabilities)();
        assert_eq!(caps.unhandled(), Vec::<&str>::new(), "{}", row.name);
    }
    let planted = Capabilities {
        keys: vec!["length_cap", "planted.key"],
        ..Capabilities::none("planted")
    };
    assert_eq!(planted.unhandled(), vec!["planted.key"]);
    assert!(planted.has("length_cap") && planted.has("planted.key") && !planted.has("sampler.tokens"));
    assert_eq!(planted.declared(), vec!["length_cap", "planted.key"]);
}

/// A refusal names who has the key, read from the registry, and scripted test engines are left out of it.
#[test]
fn a_refusal_lists_the_engines_that_declare_the_key() {
    assert_eq!(declaring("sampler.tokens"), "the qwen3-tts engine");
    assert_eq!(declaring("full_head"), "the kitten-tts-2 engine");
    assert_eq!(
        declaring("instruction"),
        "the qwen3-tts engine's custom_voice (1.7B) and voice_design checkpoints and the voxcpm engine's VoxCPM2 \
         checkpoints, with no voice or a reference voice"
    );
    // The latent test engine declares the length cap and is not a model engine.
    assert!(Capabilities::of("fake-latent").unwrap().has("length_cap"));
    assert_eq!(declaring("length_cap"), "the qwen3-tts engine and the voxcpm engine");
    assert_eq!(declaring("flow"), "the voxcpm engine");
    assert_eq!(declaring("planted.key"), "no engine in this build");

    let kitten = Capabilities::of("kitten-tts-2").unwrap();
    let r = check(&flags(&["--top-k", "40"]), &kitten).unwrap_err();
    assert_eq!(r.key, "load.top_k");
    assert_eq!(
        r.message,
        "the kitten-tts-2 engine does not take the token sampling settings (supported only by the qwen3-tts engine)"
    );
    let r = check(&flags(&["--kitten-full-head"]), &Capabilities::of("fake").unwrap()).unwrap_err();
    assert_eq!(r.key, "load.kitten_full_head");
    assert!(r.message.contains("only supported by the kitten-tts-2 engine"), "{r}");
}

/// An engine with some of the old group's keys takes those options and refuses the rest: a temperature and a
/// length cap and no token sampler.
#[test]
fn an_engine_with_part_of_the_group_takes_that_part() {
    let caps = Capabilities {
        keys: vec!["sampler.temperature", "length_cap"],
        ..Capabilities::none("fake-latent")
    };
    check(&flags(&["--temperature", "0.7"]), &caps).unwrap();
    // Greedy decoding is a token sampler's failure: with none, a temperature of 0 is the engine's to take.
    check(&flags(&["--temperature", "0"]), &caps).unwrap();
    check(&flags(&["--max-audio-s", "20"]), &caps).unwrap();
    check(&flags(&["--max-frames", "300"]), &caps).unwrap();
    for (flag, value, key) in [
        ("--top-k", "40", "load.top_k"),
        ("--subtalker-top-k", "40", "load.subtalker_top_k"),
        ("--language", "en", "load.language"),
        ("--read-language", "en", "render.read_language"),
        ("--codec-runtime", "ggml", "load.codec_runtime"),
    ] {
        let r = check(&flags(&[flag, value]), &caps).unwrap_err();
        assert_eq!(r.key, key);
        assert!(r.message.contains("the fake-latent engine does not take"), "{r}");
    }
    // The token sampler's own engine still refuses greedy decoding.
    let qwen = Capabilities::of("qwen3-tts").unwrap();
    let r = check(&flags(&["--temperature", "0"]), &qwen).unwrap_err();
    assert_eq!(r.key, "load.temperature");
}

/// The cap in seconds of audio: the last whole frame within it, refused with the frame cap and at or below zero,
/// and recorded when given.
#[test]
fn the_cap_in_seconds_is_one_cap_per_draw() {
    assert_eq!(frame_cap(None, None, 12.5), None);
    assert_eq!(frame_cap(Some(600), None, 12.5), Some(600));
    assert_eq!(frame_cap(None, Some(20.0), 12.5), Some(250));
    assert_eq!(frame_cap(None, Some(1.99), 25.0), Some(49));
    assert_eq!(frame_cap(None, Some(0.01), 12.5), Some(1), "at least one frame");

    for engine in ["qwen3-tts", "fake-latent"] {
        let caps = Capabilities::of(engine).unwrap();
        let o = flags(&["--max-audio-s", "20"]);
        let checked = check(&o, &caps).unwrap_or_else(|e| panic!("{engine}: {e}"));
        assert_eq!(checked.options.load.max_audio_s, Some(20.0));
        assert_eq!(checked.options.load.sampling()["max_audio_s"], 20.0);
        // The frame cap keeps its meaning and stays unset by default.
        assert_eq!(Options::default().load.max_frames, None);
        check(&flags(&["--max-frames", "600"]), &caps).unwrap();

        let r = check(&flags(&["--max-audio-s", "20", "--max-frames", "600"]), &caps).unwrap_err();
        assert_eq!(r.key, "load.max_audio_s", "{engine}");
        assert!(r.message.contains("refused with load.max_frames"), "{r}");
        let r = check(&flags(&["--max-audio-s", "0"]), &caps).unwrap_err();
        assert_eq!(r.key, "load.max_audio_s", "{engine}");
        assert!(r.message.contains("must be above 0"), "{r}");
    }
    // An engine without the length cap refuses it by its key.
    for engine in ["kitten-tts-2", "fake"] {
        let r = check(&flags(&["--max-audio-s", "20"]), &Capabilities::of(engine).unwrap()).unwrap_err();
        assert_eq!(r.key, "load.max_audio_s", "{engine}");
        assert!(r.message.contains("the cap on a draw's length"), "{r}");
    }
    let doc = Options::from_json(r#"{"load": {"max_audio_s": 12.5}}"#).unwrap();
    assert_eq!(doc.load.max_audio_s, Some(12.5));
}
