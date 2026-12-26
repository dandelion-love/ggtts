//! #1391: a language the model does not have is refused before anything is downloaded for a release, and before any
//! weight is read for a file. No model: a talker here is a header of a few keys, so a load that accepts the language
//! fails at the first key it lacks, which is not a refusal of `load.language`.

use std::io::Read;
use std::path::{Path, PathBuf};

use ggtts_load::binding::{self, Device, FileChecks, Models, Wording, ERR_ARG};
use ggtts_load::{resolve, Request, Tuning};
use ggtts_models::{Cache, Fetch};

const WORDING: Wording = Wording {
    choose_speaker: "",
    device_setting: "device",
    cpu_only: |_, _| "cpu only".into(),
    no_engines_for_defaults: "",
    offline_hint: "",
    file_checks: FileChecks::NeededFirst,
};

/// A fetcher that must never be called.
struct NoNetwork;

impl Fetch for NoNetwork {
    fn open(&self, url: &str) -> Result<Box<dyn Read>, String> {
        panic!("tried to download {url}")
    }
}

/// `binding::open` of a Qwen3-TTS load, as the C ABI, Kotlin and Python make it: the refused key, if the refusal is of one
/// option, and the message.
fn open(
    model: Option<&Path>,
    codec: Option<&Path>,
    language: &str,
    cache: &dyn Fn() -> Result<Cache, String>,
    cache_dir: Option<&Path>,
) -> (Option<String>, String) {
    let failed = binding::guard_keyed(|| {
        let request = binding::Request {
            engine: "qwen3-tts",
            model: model.map(Path::to_path_buf),
            codec: codec.map(Path::to_path_buf),
            voice: None,
            speaker: None,
            instruction: None,
            device: Device::Cpu,
            threads: 1,
            models: Some(Models {
                cache,
                offline: false,
                fetch: &NoNetwork,
            }),
            tuning: Tuning {
                language: Some(language.into()),
                cache_dir: cache_dir.map(Path::to_path_buf),
                ..Tuning::default()
            },
        };
        binding::open(request, &WORDING, &mut |_| {}).map(drop)
    });
    let ((code, message), key) = failed.expect_err("there is no whole model here");
    assert!(key.is_none() || code == ERR_ARG, "{message}");
    (key, message)
}

/// AC3: a released model with no Mandarin refuses `cmn` from the catalogue: the cache is not opened and nothing is
/// fetched, for a tool and for a binding alike.
#[test]
fn a_release_refuses_mandarin_before_a_download() {
    for name in [
        "hk-cantonese-1.7b-v0.0.5",
        "hk-cantonese-1.7b-v0.0.5-q8",
        "hk-cantonese-0.6b",
    ] {
        let mut req = Request {
            engine: "qwen3-tts".into(),
            model: Some(name.into()),
            language: Some("cmn".into()),
            ..Default::default()
        };
        let why = resolve(&mut req, &|| panic!("the cache is not opened"), &NoNetwork, &mut |_| {}).unwrap_err();
        assert!(why.starts_with("load.language: cmn (Mandarin) refused: "), "{why}");
        assert!(why.contains(&format!("this model ({name}) ")), "{why}");
        assert!(
            why.contains("reads Chinese text in Cantonese and has no Mandarin"),
            "{why}"
        );

        // The bindings refuse it in the same words, under the option's key.
        let refused = open(
            Some(Path::new(name)),
            None,
            "cmn",
            &|| panic!("the cache is not opened"),
            None,
        );
        assert_eq!(refused, (Some("load.language".to_string()), why));
    }
}

/// `yue` on a release passes the catalogue, and the load goes on to the files. So does `cmn` on the default and on the
/// 8-bit talker of the same release, which have Mandarin (#1428).
#[test]
fn a_release_takes_cantonese_and_the_newest_one_mandarin() {
    let refused = |model: Option<&str>, language: &str| {
        let mut req = Request {
            engine: "qwen3-tts".into(),
            model: model.map(PathBuf::from),
            language: Some(language.into()),
            offline: true,
            ..Default::default()
        };
        let why = resolve(&mut req, &|| Err("the cache".into()), &NoNetwork, &mut |_| {}).unwrap_err();
        why.contains("load.language")
    };
    for language in ["yue", "zh", "auto", "en"] {
        for model in [None, Some("hk-cantonese-1.7b-v0.0.5")] {
            assert!(!refused(model, language), "{model:?} {language}");
        }
    }
    for model in [None, Some("hk-cantonese-1.7b"), Some("hk-cantonese-1.7b-q8")] {
        assert!(!refused(model, "cmn"), "{model:?}");
    }
}

/// A talker given by path is judged by its own file, not by the release a missing file would come from. A codec given by
/// path says nothing about the talker.
#[test]
fn a_talker_given_by_path_is_not_judged_by_the_release() {
    let ask = |model: Option<&str>| {
        let mut req = Request {
            engine: "qwen3-tts".into(),
            model: model.map(PathBuf::from),
            codec: Some("my-codec.gguf".into()),
            language: Some("cmn".into()),
            ..Default::default()
        };
        resolve(&mut req, &|| panic!("the cache is not opened"), &NoNetwork, &mut |_| {})
    };
    let files = ask(Some("my-talker.gguf")).unwrap();
    let paths: Vec<_> = files.iter().map(|f| f.path.to_str().unwrap()).collect();
    assert_eq!(paths, ["my-talker.gguf", "my-codec.gguf"]);
    let why = ask(Some("hk-cantonese-0.6b")).unwrap_err();
    assert!(why.starts_with("load.language: cmn (Mandarin) refused: "), "{why}");
}

#[cfg(feature = "ggml")]
mod header {
    use super::*;
    #[cfg(unix)]
    use ggtts_core::engine::Engine;
    use ggtts_core::gguf_meta::{rewrite_keys, Kv};
    use ggtts_core::languages::{IDS_KEY, NAMES_KEY};
    use ggtts_models::QWEN3_TTS_V005;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ggtts-load-languages-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A talker of a header alone: these languages, and no tensor.
    fn talker(dir: &Path, table: &[(&str, i32)]) -> PathBuf {
        talker_with(dir, table, None)
    }

    /// [`talker`] whose header says how many codec rows it has. One that does not has the usual 3072.
    fn talker_with(dir: &Path, table: &[(&str, i32)], rows: Option<u32>) -> PathBuf {
        let (empty, path) = (dir.join("empty.gguf"), dir.join("talker.gguf"));
        let _ = std::fs::remove_file(&path);
        std::fs::write(&empty, [b"GGUF".as_slice(), &3u32.to_le_bytes(), &[0; 16]].concat()).unwrap();
        let names: Vec<&str> = table.iter().map(|(n, _)| *n).collect();
        let ids: Vec<i32> = table.iter().map(|(_, r)| *r).collect();
        let mut keys = vec![
            Kv::string("general.architecture", "qwen3-tts"),
            Kv::strings(NAMES_KEY, &names),
            Kv::ints(IDS_KEY, &ids),
        ];
        keys.extend(rows.map(|rows| Kv {
            key: "qwen3-tts.talker.vocab_size".into(),
            ty: 4, // a 32-bit unsigned integer
            raw: rows.to_le_bytes().to_vec(),
        }));
        rewrite_keys(&empty, &path, &keys, &[]).unwrap();
        path
    }

    /// A load of the talker at `model`, which also stands in for the codec: the language is refused before a codec is read.
    fn open_file(model: &Path, language: &str, cache: &Path) -> (Option<String>, String) {
        let root = || Ok(Cache::new(cache.to_path_buf()));
        open(Some(model), Some(model), language, &root, Some(cache))
    }

    const TEN: &[(&str, i32)] = QWEN3_TTS_V005.languages.unwrap().declares;

    /// AC5, through a whole load: a file that declares `cmn` takes it. One that does not refuses it by key, says what
    /// the file declares, and is not compared with a release it cannot be.
    #[test]
    fn the_file_decides() {
        let dir = scratch("decides");
        let cache = dir.join("cache");
        let model = talker(&dir, TEN);
        let (key, why) = open_file(&model, "cmn", &cache);
        assert_eq!(key.as_deref(), Some("load.language"), "{why}");
        assert!(
            why.contains("cmn (Mandarin) refused: this model file does not declare it"),
            "{why}"
        );
        assert!(why.contains("it declares chinese, english"), "{why}");
        let (key, why) = open_file(&model, "zh", &cache);
        assert_eq!(key, None, "zh goes on past the language: {why}");

        let with = talker(&dir, &[TEN, &[("cmn", 7), ("mandarin", 7)]].concat());
        let (key, why) = open_file(&with, "cmn", &cache);
        assert_eq!(key, None, "{why}");
        assert!(!why.contains("Mandarin"), "{why}");
        assert!(!cache.exists(), "nothing was compared with a release");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A row past the talker's own never reaches the prompt: the table is measured by the rows this talker's header gives
    /// it, whatever that number is.
    #[test]
    fn a_row_the_talker_does_not_have_is_refused() {
        let dir = scratch("rows");
        let cache = dir.join("cache");
        for (rows, row, defect) in [
            (None, 3072, "\"yue\" is row 3072, and the talker has rows 0 to 3071"),
            (
                Some(2087),
                2087,
                "\"yue\" is row 2087, and the talker has rows 0 to 2086",
            ),
            (Some(0x8000_0000), 7, "it has 11 names, and the talker has 0 rows"),
        ] {
            let table = [TEN, &[("yue", row)]].concat();
            let (key, why) = open_file(&talker_with(&dir, &table, rows), "yue", &cache);
            assert_eq!(key.as_deref(), Some("load.language"), "{why}");
            assert!(why.contains(&format!("table is malformed: {defect}. ")), "{why}");
        }
        // The talker's last row is one of its own.
        let table = [TEN, &[("yue", 2087)]].concat();
        let (key, why) = open_file(&talker_with(&dir, &table, Some(2088)), "yue", &cache);
        assert_eq!(key, None, "{why}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Two empty lists are no table, and not a malformed one.
    #[test]
    fn an_empty_table_is_no_table() {
        let dir = scratch("empty");
        let cache = dir.join("cache");
        let model = talker(&dir, &[]);
        let (key, why) = open_file(&model, "yue", &cache);
        assert_eq!(key.as_deref(), Some("load.language"), "{why}");
        assert!(
            why.contains("this model file has no language table (qwen3-tts.codec.language_names)"),
            "{why}"
        );
        let (key, why) = open_file(&model, "zh", &cache);
        assert_eq!(key, None, "{why}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A name the option does not list but the file declares reaches the engine from Rust, and is not replaced by the
    /// default on the way.
    #[test]
    fn a_name_outside_the_options_list_is_not_dropped() {
        let dir = scratch("other-name");
        let model = talker(&dir, &[("chinese", 2055), ("klingon", 9)]);
        let load = |language: &str| {
            ggtts_load::load(&Request {
                engine: "qwen3-tts".into(),
                model: Some(model.clone()),
                codec: Some(model.clone()),
                language: Some(language.into()),
                ..Default::default()
            })
            .err()
            .expect("there is no whole model here")
        };
        assert!(!load("klingon").contains("unknown language"), "{}", load("klingon"));
        assert!(
            load("vulcan").contains("unknown language: vulcan"),
            "{}",
            load("vulcan")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The file an environment variable names, for the tests on real files.
    #[cfg(unix)]
    fn real_file(name: &str) -> PathBuf {
        PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name}")))
    }

    /// A load of a real talker on the CPU, with a cache of the test's own.
    #[cfg(unix)]
    fn load_real(talker: &Path, dir: &Path, language: Option<&str>) -> Result<Box<dyn Engine>, String> {
        ggtts_load::load(&Request {
            engine: "qwen3-tts".into(),
            model: Some(talker.to_path_buf()),
            codec: Some(real_file("GGTTS_CODEC")),
            language: language.map(String::from),
            max_frames: Some(48),
            cache_dir: Some(dir.join("cache")),
            device: Some("cpu".into()),
            ..Default::default()
        })
    }

    /// The one line and the one seed every draw on a real file is made with.
    #[cfg(unix)]
    const LINE: ggtts_core::engine::ChunkRequest = ggtts_core::engine::ChunkRequest {
        text: "今日天氣好好，我哋去海邊行下。",
        seed: 3,
        chunk: 0,
        draw: 0,
        instruction: None,
        steer: None,
        reference: None,
    };

    /// The release a real talker is, by its content. It reads the file whole.
    #[cfg(unix)]
    fn release_of(talker: &Path) -> &'static ggtts_models::Release {
        match ggtts_models::identify(talker, ggtts_models::RELEASES, None, true) {
            ggtts_core::languages::Identity::Release(known) => ggtts_models::named(known.model).unwrap(),
            other => panic!("{} is no released talker: {other:?}", talker.display()),
        }
    }

    /// AC2 and AC3 on a real file, where this machine has one: a released talker, known by its content alone, draws the
    /// same tokens for `zh`, `yue` and no language, and draws others for `en`. One whose file declares `cmn` draws others
    /// again for that, in a read as in a load (#1428); any other refuses it.
    #[test]
    #[cfg(unix)]
    #[ignore = "needs GGTTS_RELEASED_TALKER, a released Qwen3-TTS talker, and GGTTS_CODEC; reads the talker whole"]
    fn a_released_talker_draws_the_same_tokens_for_zh_yue_and_no_language() {
        let dir = scratch("real");
        // Named by a link elsewhere, so neither its folder nor its name says what it is.
        let talker = dir.join("a-model.gguf");
        std::os::unix::fs::symlink(real_file("GGTTS_RELEASED_TALKER"), &talker).unwrap();
        let load = |language: Option<&str>| load_real(&talker, &dir, language);
        let draw = |language: Option<&str>| load(language).unwrap().generate(&LINE).unwrap().expect_codes().clone();
        let unset = draw(None);
        // One loaded engine, read by read. It has not been compared with a release, and a read does not compare it.
        let mut engine = load(None).unwrap();
        let mut read = |language: Option<&str>| {
            engine.read_in(language)?;
            Ok::<_, String>(engine.generate(&LINE).unwrap().expect_codes().clone())
        };
        assert!(read(None).unwrap() == unset && read(Some("zh")).unwrap() == unset);
        let english = read(Some("en")).unwrap();
        assert!(english != unset, "a read in en drew the same tokens");
        assert!(
            read(None).unwrap() == unset,
            "a read in no language was in the one before it"
        );
        let why = read(Some("yue")).unwrap_err();
        assert!(why.contains("a load with load.language yue does"), "{why}");
        assert!(!dir.join("cache").exists(), "no language asked reads no file whole");
        assert!(draw(Some("zh")) == unset, "zh drew other tokens");
        assert!(draw(Some("yue")) == unset, "yue drew other tokens");
        assert!(
            draw(Some("en")) != unset,
            "en drew the same tokens: the check hears no language"
        );
        assert!(draw(Some("en")) == english, "a read in en is not a load in en");
        // The load in yue compared the file. The answer is kept, so a load that asks for nothing has it for its reads.
        let mut engine = load(None).unwrap();
        for language in ["yue", "zh"] {
            engine.read_in(Some(language)).unwrap();
            assert!(engine.generate(&LINE).unwrap().expect_codes() == &unset, "{language}");
        }
        let release = release_of(&talker);
        if release.check_language(Some("cmn")).is_ok() {
            engine.read_in(Some("cmn")).unwrap();
            let mandarin = engine.generate(&LINE).unwrap().expect_codes().clone();
            assert!(mandarin != unset, "cmn drew the tokens of Cantonese");
            assert!(mandarin != english, "cmn drew the tokens of en");
            assert!(draw(Some("cmn")) == mandarin, "a read in cmn is not a load in cmn");
        } else {
            let why = engine.read_in(Some("cmn")).unwrap_err();
            let says = format!("this model ({}) ", release.name);
            assert!(
                why.contains(&says) && why.contains("has no Mandarin. Use yue or zh for Cantonese"),
                "{why}"
            );
            let why = load(Some("cmn")).err().expect("cmn is refused");
            assert!(
                why.contains("reads Chinese text in Cantonese and has no Mandarin"),
                "{why}"
            );
        }
        engine.read_in(None).unwrap();
        assert!(
            engine.generate(&LINE).unwrap().expect_codes() == &unset,
            "after a read in cmn, or a refused one"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// #1428 AC1 on two real files: a release and the one it updates draw the same tokens with no language, so an update
    /// does not change how the text of an unset language is read. They do in `en` too, one row of the ones both have.
    #[test]
    #[cfg(unix)]
    #[ignore = "needs GGTTS_RELEASED_TALKER, GGTTS_OLDER_TALKER (the release it updates) and GGTTS_CODEC"]
    fn a_release_draws_the_tokens_of_the_one_it_updates() {
        let dir = scratch("real-update");
        let (newer, older) = (real_file("GGTTS_RELEASED_TALKER"), real_file("GGTTS_OLDER_TALKER"));
        // Known by their sizes, which no two releases share. Reading them whole would tell the engine, for the rest of
        // this process, which release each is, and the test above is about a file that it does not know yet.
        let by_size = |path: &Path| {
            let size = std::fs::metadata(path).unwrap().len();
            let mut of_that_size = ggtts_models::RELEASES.iter().filter(|r| r.files[0].size == size);
            let release = of_that_size.next().expect("a released talker");
            assert!(of_that_size.next().is_none(), "two releases of {size} bytes");
            release
        };
        let update = by_size(&newer).updates.expect("a release that updates another");
        assert_eq!(update.from, by_size(&older).name);
        for language in [None, Some("en")] {
            let draw = |talker: &Path| {
                let mut engine = load_real(talker, &dir, language).unwrap();
                engine.generate(&LINE).unwrap().expect_codes().clone()
            };
            assert!(
                draw(&newer) == draw(&older),
                "{language:?}: the update drew other tokens"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The engine learns from the catalogue which release a file is, with the load's own cache. A stand-in of the released
    /// talker's size at its place in the cache, with the cache's record of an earlier check, takes `yue`. Outside the
    /// cache it has not been checked: asking `cmn` says which release it may be, and does not read it.
    #[test]
    fn a_load_asks_the_catalogue_which_release_a_file_is() {
        let dir = scratch("release");
        let pin = QWEN3_TTS_V005.files.iter().find(|p| p.role == "talker").unwrap();
        let cache = Cache::new(dir.join("cache"));
        let place = cache.path_for(pin);
        std::fs::create_dir_all(place.parent().unwrap()).unwrap();
        let grown = |path: &Path| {
            let file = std::fs::File::options().write(true).open(path).unwrap();
            file.set_len(pin.size).unwrap();
        };
        std::fs::rename(talker(&dir, TEN), &place).unwrap();
        grown(&place);
        let (key, why) = open_file(&place, "cmn", cache.root());
        assert_eq!(key.as_deref(), Some("load.language"), "{why}");
        assert!(why.contains("It has the size of hk-cantonese-1.7b-v0.0.5"), "{why}");
        assert!(!cache.root().join("pinned-checks").exists(), "it was not read");

        let mtime = std::fs::metadata(&place).unwrap().modified().unwrap();
        let mtime = mtime.duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let record = serde_json::json!({"sha256": pin.sha256, "size": pin.size, "mtime_ns": mtime.to_string()});
        let mut sidecar = place.clone().into_os_string();
        sidecar.push(".verified");
        std::fs::write(sidecar, record.to_string()).unwrap();
        let (key, why) = open_file(&place, "yue", cache.root());
        assert_eq!(key, None, "yue goes on past the language: {why}");
        let (_, why) = open_file(&place, "cmn", cache.root());
        assert!(
            why.contains("this model (hk-cantonese-1.7b-v0.0.5) reads Chinese text in Cantonese"),
            "{why}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
