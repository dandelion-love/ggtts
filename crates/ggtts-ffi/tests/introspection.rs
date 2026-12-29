//! The C ABI's introspection (version 5): `ggtts_options_schema` is the committed schema byte for byte,
//! `ggtts_capabilities` states what a loaded engine supports and its speakers, and `ggtts_last_error_key` names the
//! option a `GGTTS_ERR_ARG` refused, and nothing otherwise. The fake engine runs everywhere; the real models are
//! opt-in, one model loaded at a time:
//!
//! ```text
//! GGTTS_TALKER=<talker> GGTTS_CODEC=<codec> cargo test -p ggtts-ffi --features ggml --test introspection -- --ignored
//! GGTTS_KITTEN_LM=<lm> GGTTS_KITTEN_S3GEN=<s3gen> GGTTS_KITTEN_VOICE=<voice.json> cargo test -p ggtts-ffi \
//!     --features ggml --test introspection -- --ignored
//! ```

use std::ffi::{c_char, CStr, CString};
use std::ptr;

use ggtts_core::capabilities::Capabilities;
use ggtts_ffi::*;
use serde_json::{json, Value};

fn c(s: &str) -> CString {
    CString::new(s).unwrap()
}

/// `ggtts_load_opts(json)`: its code and handle.
fn load_doc(json: &str) -> (i32, u64) {
    let mut h = 0u64;
    let code = unsafe { ggtts_load_opts(c(json).as_ptr(), &mut h) };
    (code, h)
}

/// `ggtts_capabilities(handle)`: its code and the statement, parsed (`None` when `*json` stayed NULL).
fn capabilities(handle: u64) -> (i32, Option<Value>) {
    let mut out: *mut c_char = ptr::null_mut();
    let code = unsafe { ggtts_capabilities(handle, &mut out) };
    if out.is_null() {
        return (code, None);
    }
    let text = unsafe { CStr::from_ptr(out) }.to_str().unwrap().to_string();
    unsafe { ggtts_string_free(out) };
    (code, Some(serde_json::from_str(&text).unwrap()))
}

/// `ggtts_last_error_key()` as a Rust value: `None` for NULL.
fn key() -> Option<String> {
    let p = ggtts_last_error_key();
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_string())
}

#[test]
fn steering_prefetch_validates_inputs_and_reports_offline_misses() {
    let root = std::env::temp_dir().join(format!("ggtts-ffi-prefetch-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let cache = c(root.to_str().unwrap());
    let mut out = ptr::dangling_mut::<c_char>();
    let local = c("local.safetensors");
    assert_eq!(
        unsafe { ggtts_prefetch_steer(local.as_ptr(), cache.as_ptr(), 0, &mut out) },
        GGTTS_ERR_ARG
    );
    assert!(out.is_null());
    assert_eq!(key().as_deref(), Some("render.steer"));
    let url = c("https://example.test/steer.safetensors");
    assert_eq!(
        unsafe { ggtts_prefetch_steer(url.as_ptr(), cache.as_ptr(), 1, &mut out) },
        GGTTS_ERR_ARG
    );
    assert!(out.is_null());
    assert_eq!(key().as_deref(), Some("render.steer"));
    assert_eq!(
        unsafe { ggtts_prefetch_steer(url.as_ptr(), cache.as_ptr(), 2, &mut out) },
        GGTTS_ERR_ARG
    );
    assert!(out.is_null());
    std::fs::remove_dir_all(root).unwrap();
}

/// What a statement and a catalogue entry say of languages.
const LANGUAGE_KEYS: [&str; 4] = [
    "languages",
    "languages_missing",
    "languages_unchecked",
    "languages_defect",
];

/// The statement an engine with `caps` and `speakers` must give, spelled out here rather than by the library's own
/// function, so a field the library drops, renames or reshapes is red.
fn expected(caps: &Capabilities, speakers: &[String], backend: &str) -> Value {
    json!({
        "format": "ggtts-capabilities/1",
        "cancellable": false,
        "family": caps.family,
        "instruction": caps.instruction,
        "no_instruction_why": caps.no_instruction_why,
        "steering": caps.steering,
        "speakers": caps.speakers,
        "speaker_names": speakers,
        "devices": caps.devices,
        "hooks": {"p_stop": caps.hooks.p_stop, "logits": caps.hooks.logits},
        "step_events": caps.step_events,
        "full_head": caps.full_head,
        "sampler": caps.has("sampler.tokens"),
        "keys": caps.keys,
        "flow": serde_json::Value::Null,
        "reference": serde_json::Value::Null,
        "chunk_reference": caps.chunk_reference,
        "schedulers": caps.schedulers,
        "stream_units": caps.stream_units,
        "codec_runtimes": caps.codec_runtimes,
        "backend": backend,
        // An engine that takes no language. One that does replaces them.
        "languages": [],
        "languages_missing": [],
        "languages_unchecked": [],
        "languages_defect": serde_json::Value::Null,
    })
}

/// AC1: the schema is the committed file, byte for byte, and the same static string on every call.
#[test]
fn the_options_schema_is_the_committed_file() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // A Windows checkout may hold the file with CRLF line ends (core.autocrlf): the bytes git stores are LF.
    let committed = std::fs::read_to_string(root.join("schemas/ggtts-options-1.schema.json"))
        .unwrap()
        .replace("\r\n", "\n");
    let p = ggtts_options_schema();
    assert!(!p.is_null());
    let got = unsafe { CStr::from_ptr(p) }.to_bytes();
    assert!(
        got == committed.as_bytes(),
        "ggtts_options_schema() is not schemas/ggtts-options-1.schema.json"
    );
    assert_eq!(ggtts_options_schema(), p, "one static string");
    // It is the schema itself, not a copy of some file: it names its own id.
    let v: Value = serde_json::from_slice(got).unwrap();
    assert_eq!(v["$id"], ggtts_core::options::SCHEMA_ID);
    assert_eq!(ggtts_abi_version(), 22);
}

#[test]
fn picker_distinguishes_published_coverage_from_runtime_choices() {
    let eight = ["yue", "cmn", "en", "ko", "de", "fr", "ru", "es"];
    let eleven: Vec<_> = eight.into_iter().chain(["ja", "pt", "it"]).collect();
    for android in [false, true] {
        let catalog: Value = serde_json::from_str(&ggtts_ffi::model_catalog_text(android)).unwrap();
        let models = catalog["models"].as_array().unwrap();
        assert_eq!(models.iter().filter(|m| m.get("edition").is_some()).count(), 4);
        for (id, version, bits, listed) in [
            ("hk-cantonese-1.7b", "v0.0.6", 4, &eight[..]),
            ("hk-cantonese-1.7b-q8", "v0.0.6", 8, &eleven[..]),
            ("hk-cantonese-1.7b-v0.0.5", "v0.0.5", 4, &[][..]),
            ("hk-cantonese-1.7b-v0.0.5-q8", "v0.0.5", 8, &[][..]),
        ] {
            let row = models.iter().find(|m| m["id"] == id).unwrap();
            assert_eq!(
                row["edition"],
                json!({
                    "family": "Qwen3-TTS 1.7B", "version": version, "bits": bits, "listed_languages": listed,
                })
            );
            let title = row["title"].as_str().unwrap();
            assert!(title.contains(version) && title.contains(&format!("{bits}-bit")));
            assert_eq!(title.contains("Multilingual"), !listed.is_empty());
            for code in listed {
                assert!(row["languages"].as_array().unwrap().iter().any(|l| l["code"] == *code));
            }
        }
    }
}

#[test]
fn catalog_lists_exactly_the_releases_the_resolver_knows() {
    let pointer = ggtts_model_catalog();
    assert!(!pointer.is_null());
    assert_eq!(pointer, ggtts_model_catalog());
    let catalog: Value = serde_json::from_str(unsafe { CStr::from_ptr(pointer) }.to_str().unwrap()).unwrap();
    assert_eq!(catalog["format"], "ggtts-model-catalog/1");
    let models = catalog["models"].as_array().unwrap();
    assert_eq!(models.len(), ggtts_models::RELEASES.len());
    // A model picker starts on exactly one release, though more than one engine has a default of its own.
    assert_eq!(models.iter().filter(|m| m["default"] == true).count(), 1);
    assert!(ggtts_models::ALL.len() > 1);
    let voxcpm = models
        .iter()
        .find(|m| m["id"] == "voxcpm2-2b-q4k")
        .expect("VoxCPM2 is listed");
    assert_eq!(
        (voxcpm["engine"].as_str(), voxcpm["files"].as_array().map(Vec::len)),
        (Some("voxcpm"), Some(1))
    );
    assert_eq!(voxcpm["size_bytes"], 1_517_531_200u64);
    // The memory a load needs is stated beside the size, where it is measured, and is never below the files' size.
    assert_eq!(voxcpm["memory_bytes"], 1_601_155_072u64);
    // Every release states it (#1211).
    assert!(models.iter().all(|m| m.get("memory_bytes").is_some()));
    for (entry, release) in models.iter().zip(ggtts_models::RELEASES) {
        assert_eq!(entry["id"], release.name);
        assert_eq!(entry["size_bytes"], release.size());
        assert_eq!(entry.get("memory_bytes").and_then(Value::as_u64), release.memory);
        assert!(
            release.memory.is_none_or(|memory| memory >= release.size() * 9 / 10),
            "{}",
            release.name
        );
        assert_eq!(entry["voices"], release.speakers.len());
        // The languages a load would state, before one: the Qwen3-TTS releases have Cantonese, and the newest 1.7B one
        // Mandarin too.
        let codes = |key: &str| -> Vec<&str> {
            let list = entry[key]
                .as_array()
                .unwrap_or_else(|| panic!("{}: {key}", release.name));
            list.iter().map(|l| l["code"].as_str().unwrap()).collect()
        };
        let (spoken, missing) = (codes("languages"), codes("languages_missing"));
        if release.engine == "qwen3-tts" {
            if ["hk-cantonese-1.7b", "hk-cantonese-1.7b-q8"].contains(&release.name) {
                assert_eq!((spoken.len(), spoken[0], &missing[..]), (11, "yue", &[][..]));
                assert!(spoken.contains(&"cmn"), "{spoken:?}");
            } else {
                assert_eq!((spoken.len(), spoken[0], &missing[..]), (10, "yue", &["cmn"][..]));
            }
            assert_eq!(entry["languages"][0]["asked_as"], json!(["yue", "zh"]));
        } else {
            assert!(spoken.is_empty() && missing.is_empty(), "{}", release.name);
        }
        assert!(codes("languages_unchecked").is_empty());
        assert_eq!(entry.get("languages_defect"), Some(&Value::Null));
        assert_eq!(entry["default_speaker"].as_str(), release.default_speaker);
        assert_eq!(entry["default"], ggtts_models::is_picker_default(release));
        assert!(!entry["title"].as_str().unwrap().is_empty());
        let files = entry["files"].as_array().unwrap();
        assert_eq!(files.len(), release.files.len());
        for (file, pinned) in files.iter().zip(release.files) {
            assert_eq!(file["role"], pinned.role);
            assert_eq!(file["filename"], pinned.file_name);
            assert_eq!(file["url"], pinned.url);
            assert_eq!(file["size_bytes"], pinned.size);
            assert_eq!(file["sha256"], pinned.sha256);
            assert_eq!(file["licence"], pinned.licence);
        }
    }
}

/// #1428: a front end can offer an update from the catalogue alone, on a desktop and on Android: which release it is for,
/// what it adds, and the one file it fetches with its size. A release that updates none has no such key.
#[test]
fn the_catalog_says_which_release_updates_which_and_what_that_fetches() {
    for android_litert in [false, true] {
        let catalog: Value = serde_json::from_str(&model_catalog_text(android_litert)).unwrap();
        let models = catalog["models"].as_array().unwrap();
        let updates: Vec<_> = models
            .iter()
            .filter_map(|m| m.get("updates").map(|u| (m["id"].as_str().unwrap(), u.clone())))
            .collect();
        let update = |id: &str, file: &str, size: u64| json!({"id": id, "adds": "Mandarin", "files": [file], "size_bytes": size});
        assert_eq!(
            updates,
            [
                (
                    "hk-cantonese-1.7b",
                    update(
                        "hk-cantonese-1.7b-v0.0.5",
                        "qwen-talker-hk-cantonese-cc0-v0.0.6-q4_0.gguf",
                        1_298_869_504
                    )
                ),
                (
                    "hk-cantonese-1.7b-q8",
                    update(
                        "hk-cantonese-1.7b-v0.0.5-q8",
                        "qwen-talker-hk-cantonese-cc0-v0.0.6-q8_0.gguf",
                        2_042_834_176
                    )
                ),
            ]
        );
        // Every name in it is an entry of the same catalogue: the older release, and the release's own files.
        for (id, update) in updates {
            assert!(models.iter().any(|m| m["id"] == update["id"]), "{update}");
            let own = &models.iter().find(|m| m["id"] == id).unwrap()["files"];
            for name in update["files"].as_array().unwrap() {
                assert!(own.as_array().unwrap().iter().any(|f| f["filename"] == *name), "{name}");
            }
        }
    }
}

#[test]
fn kitten_release_requires_voice_before_resolving_or_downloading() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let cache = std::env::temp_dir().join(format!("ggtts-kitten-no-voice-{}-{nonce}", std::process::id()));
    assert!(!cache.exists());
    let doc = json!({"load": {"engine": "kitten-tts-2", "model": "hk-cantonese-kitten-tq1", "cache_dir": cache, "offline": false}});
    let (result, handle) = load_doc(&doc.to_string());
    assert_eq!(result, GGTTS_ERR_ARG);
    assert_eq!(handle, 0);
    assert_eq!(key().as_deref(), Some("load.voice"));
    assert!(!cache.exists(), "missing voice must be refused before cache access");
}

#[cfg(feature = "ggml")]
#[test]
fn invalid_kitten_voice_is_refused_before_resolving_or_downloading() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir();
    let voice = root.join(format!("ggtts-invalid-voice-{}-{nonce}.json", std::process::id()));
    let cache = root.join(format!("ggtts-voice-cache-{}-{nonce}", std::process::id()));
    for contents in [
        r#"{}"#,
        r#"{"transcript":"hello","reference_tokens":[1],"embedding":[0.5]}"#,
    ] {
        std::fs::write(&voice, contents).unwrap();
        let doc = json!({"load": {"engine": "kitten-tts-2", "model": "hk-cantonese-kitten-tq1", "voice": voice, "cache_dir": cache, "offline": false}});
        let (result, handle) = load_doc(&doc.to_string());
        assert_eq!(result, GGTTS_ERR_ARG);
        assert_eq!(handle, 0);
        assert_eq!(key().as_deref(), Some("load.voice"));
        assert!(!cache.exists(), "invalid voice must be refused before cache access");
    }
    std::fs::remove_file(&voice).unwrap();
}

/// AC2 on the fake engine: what `Engine::capabilities` reports, with no speakers.
#[test]
fn the_fake_engines_capabilities() {
    let (code, h) = load_doc(r#"{"load": {"engine": "fake"}}"#);
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    let (code, statement) = capabilities(h);
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    let caps = ggtts_core::engine::Engine::capabilities(&ggtts_fake::FakeEngine::default());
    assert_eq!(statement.unwrap(), expected(&caps, &[], "none"));
    assert_eq!(last_error(), "");
    assert_eq!(key(), None);
    assert_eq!(ggtts_free(h), GGTTS_OK);
}

/// #1391: an engine that takes a language states each one it speaks: its code, its row, the file's names for it, every
/// value that asks for it, and whether it is the default.
#[test]
fn an_engine_that_takes_a_language_states_the_ones_it_speaks() {
    let (code, h) = load_doc(r#"{"load": {"engine": "fake-latent", "language": "yue"}}"#);
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    let statement = capabilities(h).1.unwrap();
    let spoken = statement["languages"].as_array().unwrap();
    assert_eq!(spoken.len(), 12);
    for want in [
        json!({"code": "zh", "id": 0, "names": ["chinese"], "asked_as": ["zh"], "default": true}),
        json!({"code": "yue", "id": 10, "names": ["cantonese"], "asked_as": ["yue"], "default": false}),
        json!({"code": "cmn", "id": 11, "names": ["mandarin"], "asked_as": ["cmn"], "default": false}),
    ] {
        assert!(spoken.contains(&want), "{want} in {statement}");
    }
    assert_eq!(ggtts_free(h), GGTTS_OK);
}

/// #1391 AC3 through the C ABI: a released model with no Mandarin refuses it under the option's key before it opens the
/// cache or downloads. One that has it, by name or as the default, goes on to its files (#1428).
#[test]
fn a_release_refuses_mandarin_before_resolving_or_downloading() {
    let cache = std::env::temp_dir().join(format!("ggtts-ffi-mandarin-{}", std::process::id()));
    let load = |model: Value| {
        let mut doc = json!({"load": {"engine": "qwen3-tts", "language": "cmn", "cache_dir": cache, "offline": true}});
        if !model.is_null() {
            doc["load"]["model"] = model;
        }
        load_doc(&doc.to_string())
    };
    for model in [
        "hk-cantonese-1.7b-v0.0.5",
        "hk-cantonese-1.7b-v0.0.5-q8",
        "hk-cantonese-0.6b",
    ] {
        let (code, h) = load(json!(model));
        assert_eq!((code, h), (GGTTS_ERR_ARG, 0), "{model}: {}", last_error());
        assert_eq!(key().as_deref(), Some("load.language"), "{model}");
        assert!(last_error().contains("has no Mandarin"), "{model}: {}", last_error());
        assert!(!cache.exists(), "{model}: refused before cache access");
    }
    for model in [json!(null), json!("hk-cantonese-1.7b"), json!("hk-cantonese-1.7b-q8")] {
        let (code, h) = load(model.clone());
        assert_eq!(
            (code, h, key()),
            (GGTTS_ERR_ENGINE, 0, None),
            "{model}: {}",
            last_error()
        );
        let missing = if ggtts_load::engines_built() {
            "is not in the cache"
        } else {
            "built without the ggml feature"
        };
        assert!(last_error().contains(missing), "{model}: {}", last_error());
    }
}

/// AC4 (rejection): a freed, never-loaded or zero handle is GGTTS_ERR_HANDLE, and `*json` is NULL; a NULL `json` is
/// GGTTS_ERR_ARG with no key.
#[test]
fn capabilities_of_no_engine_is_a_handle_error() {
    let (code, h) = load_doc(r#"{"load": {"engine": "fake"}}"#);
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    assert_eq!(ggtts_free(h), GGTTS_OK);
    for handle in [h, 0, u64::MAX] {
        let mut out: *mut c_char = ptr::dangling_mut(); // not NULL, so the call must clear it
        let code = unsafe { ggtts_capabilities(handle, &mut out) };
        assert_eq!(code, GGTTS_ERR_HANDLE, "handle {handle}: {}", last_error());
        assert!(out.is_null(), "handle {handle}: *json was left set");
        assert!(last_error().contains("no engine with handle"), "{}", last_error());
        assert_eq!(key(), None);
    }
    let (code, h) = load_doc(r#"{"load": {"engine": "fake"}}"#);
    assert_eq!(code, GGTTS_OK);
    assert_eq!(unsafe { ggtts_capabilities(h, ptr::null_mut()) }, GGTTS_ERR_ARG);
    assert_eq!(last_error(), "json is NULL");
    assert_eq!(key(), None);
    ggtts_free(h);
    unsafe { ggtts_string_free(ptr::null_mut()) };
}

/// AC3: a refused option sets its schema key; a refusal that is not about one option, and every success, leave it NULL.
/// #865: a load document's `observe.log_level` sets the process's engine log level, which the logcat layer (and any
/// host's subscriber filtered with `ggtts_load::log::filter`) reads on each event; the format is refused by name.
#[test]
fn a_load_document_sets_the_engine_log_level() {
    use ggtts_core::logging::Level;
    let (code, h) = load_doc(r#"{"load": {"engine": "fake"}, "observe": {"log_level": "debug"}}"#);
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    assert_eq!(ggtts_load::log::level(), Level::Debug);
    assert_eq!(ggtts_free(h), GGTTS_OK);
    let (code, h) = load_doc(r#"{"load": {"engine": "fake"}, "observe": {"log_level": "info"}}"#);
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    assert_eq!(ggtts_load::log::level(), Level::Info);
    assert_eq!(ggtts_free(h), GGTTS_OK);
    let (code, _) = load_doc(r#"{"load": {"engine": "fake"}, "observe": {"log_format": "json"}}"#);
    assert_eq!(code, GGTTS_ERR_ARG);
    assert_eq!(key().as_deref(), Some("observe.log_format"), "{}", last_error());
}

#[test]
fn the_refused_key_names_the_option_and_only_that() {
    // Steering an engine that cannot steer is refused by name, before any file is read.
    let (code, h) = load_doc(r#"{"load": {"engine": "kitten-tts-2"}, "render": {"steer": "s.safetensors"}}"#);
    assert_eq!((code, h), (GGTTS_ERR_ARG, 0));
    assert_eq!(key().as_deref(), Some("render.steer"), "{}", last_error());
    assert!(last_error().starts_with("render.steer: "), "{}", last_error());

    // A success clears it.
    let (code, h) = load_doc(r#"{"load": {"engine": "fake"}}"#);
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    assert_eq!(key(), None);

    // An unknown key, in a render document and in a load document: that key.
    let text = c("今日天氣好好。");
    let (mut pcm, mut len, mut rate) = (ptr::null_mut(), 0usize, 0u32);
    let render = |doc: &str, pcm: &mut *mut f32, len: &mut usize, rate: &mut u32| unsafe {
        ggtts_render_opts(h, text.as_ptr(), c(doc).as_ptr(), None, ptr::null_mut(), pcm, len, rate)
    };
    assert_eq!(
        render(r#"{"render": {"no_such_option": 1}}"#, &mut pcm, &mut len, &mut rate),
        GGTTS_ERR_ARG
    );
    assert_eq!(key().as_deref(), Some("render.no_such_option"), "{}", last_error());
    let (code, _) = load_doc(r#"{"load": {"engine": "fake", "no_such_option": 1}}"#);
    assert_eq!(code, GGTTS_ERR_ARG);
    assert_eq!(key().as_deref(), Some("load.no_such_option"), "{}", last_error());

    // An option a binding does not take, a load option in a render document, and steering the fake engine.
    for (doc, want) in [
        (r#"{"observe": {"log_level": "info"}}"#, "observe.log_level"),
        (r#"{"load": {"threads": 2}}"#, "load.threads"),
        (r#"{"render": {"steer": "s.safetensors"}}"#, "render.steer"),
        (r#"{"output": {"stream": "louder"}}"#, "output.stream"),
    ] {
        assert_eq!(render(doc, &mut pcm, &mut len, &mut rate), GGTTS_ERR_ARG, "{doc}");
        assert_eq!(key().as_deref(), Some(want), "{doc}: {}", last_error());
    }

    // A render that succeeds after a refusal clears it.
    assert_eq!(
        render(r#"{"render": {"seed_salt": "7"}}"#, &mut pcm, &mut len, &mut rate),
        GGTTS_OK,
        "{}",
        last_error()
    );
    assert_eq!(key(), None);
    unsafe { ggtts_pcm_free(pcm, len) };

    // Not about one option: a document that is not JSON (the whole document), a NULL text, and a missing model file.
    assert_eq!(render(r#"{"render": "#, &mut pcm, &mut len, &mut rate), GGTTS_ERR_ARG);
    assert_eq!(key(), None, "{}", last_error());
    let code = unsafe {
        ggtts_render_opts(
            h,
            ptr::null(),
            ptr::null(),
            None,
            ptr::null_mut(),
            &mut pcm,
            &mut len,
            &mut rate,
        )
    };
    assert_eq!(code, GGTTS_ERR_ARG);
    assert_eq!(key(), None, "{}", last_error());
    let missing = std::env::temp_dir().join(format!("ggtts-ffi-no-such-{}.gguf", std::process::id()));
    let doc = json!({"load": {"engine": "qwen3-tts", "model": missing, "codec": missing, "offline": true}});
    let (code, _) = load_doc(&doc.to_string());
    assert_ne!(code, GGTTS_OK);
    assert_eq!(key(), None, "{code}: {}", last_error());

    // A key is per thread: another thread's refusal does not reach this one.
    let (code, _) = load_doc(r#"{"load": {"engine": "fake", "no_such_option": 1}}"#);
    assert_eq!(code, GGTTS_ERR_ARG);
    std::thread::spawn(|| {
        assert_eq!(key(), None, "a fresh thread has no key");
    })
    .join()
    .unwrap();
    assert_eq!(key().as_deref(), Some("load.no_such_option"));
    assert_eq!(ggtts_free(h), GGTTS_OK);
}

/// The speakers a Qwen3-TTS talker has, as its unknown-speaker refusal lists them: a path that is not the
/// capability statement's, so the two are checked against each other.
fn speakers_from_the_refusal(load: &str) -> Vec<String> {
    let (code, _) = load_doc(&format!(r#"{{"load": {{{load}, "speaker": "no-such-speaker"}}}}"#));
    assert_eq!(code, GGTTS_ERR_ENGINE, "{}", last_error());
    let msg = last_error();
    let list = msg
        .split_once("speakers are: ")
        .unwrap_or_else(|| panic!("no speaker list in {msg:?}"))
        .1;
    let list = list.split(". Choose").next().unwrap();
    list.split(", ").map(str::to_string).collect()
}

/// AC2 on a real Qwen3-TTS talker (the tiny model in CI's fixture, or any): its capabilities as the engine reports
/// them, and its speakers, the same list its unknown-speaker refusal names.
#[test]
#[ignore = "needs GGTTS_TALKER and GGTTS_CODEC (a real Qwen3-TTS talker and codec) and a ggml build"]
fn a_qwen3_tts_models_capabilities_and_speakers() {
    let env = |n: &str| std::env::var(n).unwrap_or_else(|_| panic!("set {n}"));
    let load = format!(
        r#""engine": "qwen3-tts", "model": {}, "codec": {}, "device": "cpu", "offline": true"#,
        serde_json::to_string(&env("GGTTS_TALKER")).unwrap(),
        serde_json::to_string(&env("GGTTS_CODEC")).unwrap()
    );
    let speakers = speakers_from_the_refusal(&load);
    assert!(!speakers.is_empty());
    let (code, h) = load_doc(&format!(r#"{{"load": {{{load}}}}}"#));
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    let (code, statement) = capabilities(h);
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    let statement = statement.unwrap();
    // Everything but the instruction is the engine's; whether this checkpoint takes an instruction is its own.
    let mut caps = Capabilities::of("qwen3-tts").unwrap();
    caps.instruction = statement["instruction"].as_bool().unwrap();
    caps.no_instruction_why = statement["no_instruction_why"].as_str().map(str::to_string);
    assert_eq!(caps.instruction, caps.no_instruction_why.is_none(), "{statement}");
    // The CPU talker with the decoder an unnamed load.codec_runtime picked (#800): ggml without a LiteRT file.
    let mut expected_statement = expected(&caps, &speakers, "ggml-cpu");
    expected_statement["cancellable"] = json!(true);
    // Which languages it lists is the file's: every value of the option but `auto` is answered or explained once.
    let mut told: Vec<&str> = ["languages_missing", "languages_unchecked"]
        .iter()
        .flat_map(|k| statement[k].as_array().unwrap())
        .map(|m| m["code"].as_str().unwrap())
        .collect();
    for l in statement["languages"].as_array().unwrap() {
        told.extend(l["asked_as"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()));
    }
    told.sort_unstable();
    let mut values: Vec<&str> = ggtts_core::options::LANGUAGES[1..].to_vec();
    values.sort_unstable();
    assert_eq!(told, values, "{statement}");
    for key in LANGUAGE_KEYS {
        expected_statement[key] = statement[key].clone();
    }
    assert_eq!(statement, expected_statement);
    println!("qwen3-tts statement: {statement}");
    assert_eq!(ggtts_free(h), GGTTS_OK);
}

/// AC2 on kitten-tts-2: no instruction, steering or speakers, CPU and CUDA, nothing to hooks.
#[test]
#[ignore = "needs GGTTS_KITTEN_LM, GGTTS_KITTEN_S3GEN and GGTTS_KITTEN_VOICE (a kitten-tts-2 model) and a ggml build"]
fn a_kitten_tts_2_models_capabilities() {
    let env = |n: &str| std::env::var(n).unwrap_or_else(|_| panic!("set {n}"));
    let doc = json!({"load": {
        "engine": "kitten-tts-2",
        "model": env("GGTTS_KITTEN_LM"),
        "codec": env("GGTTS_KITTEN_S3GEN"),
        "voice": env("GGTTS_KITTEN_VOICE"),
        "device": "cpu",
        "offline": true,
    }});
    let (code, h) = load_doc(&doc.to_string());
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    let (code, statement) = capabilities(h);
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    let statement = statement.unwrap();
    assert_eq!(
        statement,
        expected(
            &Capabilities::of("kitten-tts-2").unwrap(),
            &[],
            statement["backend"].as_str().unwrap()
        )
    );
    println!("kitten-tts-2 statement: {statement}");
    assert_eq!(ggtts_free(h), GGTTS_OK);
}
