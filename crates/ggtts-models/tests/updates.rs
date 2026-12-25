//! #1428: a release that updates an older one. The update fetches the talker alone, because the codec and its LiteRT
//! export are the same files, and with no network the older release still loads by its own name. The model files here are
//! stand-ins of the pinned sizes with the record of an earlier check; nothing is fetched and nothing is read whole.

use std::cell::RefCell;
use std::io::Read;
use std::path::PathBuf;

use ggtts_models::{
    install_files, named, resolve, resolve_optional, update_files, Cache, Fetch, Pinned, Release, Source, QWEN3_TTS,
    QWEN3_TTS_CODEC_LITERT, QWEN3_TTS_Q8, QWEN3_TTS_V005, QWEN3_TTS_V005_Q8, RELEASES,
};

/// Every update in the catalogue: the newer release, the one it updates, and the size of what it fetches.
const UPDATES: [(&Release, &Release, u64); 2] = [
    (&QWEN3_TTS, &QWEN3_TTS_V005, 1_298_869_504),
    (&QWEN3_TTS_Q8, &QWEN3_TTS_V005_Q8, 2_042_834_176),
];

/// A cache of the test's own, removed however the test ends.
struct Held(Cache);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.root());
    }
}

/// A cache that holds `files`: each a file of the pinned size, with the record of an earlier check.
fn holding(name: &str, files: &[&Pinned]) -> Held {
    let root: PathBuf = std::env::temp_dir().join(format!("ggtts-models-updates-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cache = Cache::new(root);
    for p in files {
        let path = cache.path_for(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::File::create(&path).unwrap().set_len(p.size).unwrap();
        let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
        let mtime = mtime.duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let record = serde_json::json!({"sha256": p.sha256, "size": p.size, "mtime_ns": mtime.to_string()});
        let record_path = path.with_file_name(format!("{}.verified", p.file_name));
        std::fs::write(record_path, record.to_string()).unwrap();
    }
    Held(cache)
}

/// A fetcher that records what it is asked for and fetches nothing.
#[derive(Default)]
struct Recording(RefCell<Vec<String>>);

impl Fetch for Recording {
    fn open(&self, url: &str) -> Result<Box<dyn Read>, String> {
        self.0.borrow_mut().push(url.to_string());
        Err("no network in this test".into())
    }
}

/// The catalogue says which release updates which, and what that adds: the languages the newer file declares and the
/// older does not. The older one is a release of the same engine with the same files by role, so a front end can offer
/// one in place of the other.
#[test]
fn an_update_says_which_release_it_is_for_and_what_it_adds() {
    let said: Vec<_> = RELEASES
        .iter()
        .filter_map(|r| r.updates.map(|u| (r.name, u.from, u.adds)))
        .collect();
    assert_eq!(
        said,
        [
            ("hk-cantonese-1.7b", "hk-cantonese-1.7b-v0.0.5", "Mandarin"),
            ("hk-cantonese-1.7b-q8", "hk-cantonese-1.7b-v0.0.5-q8", "Mandarin"),
        ]
    );
    for (newer, older, _) in UPDATES {
        assert_eq!(newer.updates.unwrap().from, older.name);
        assert_eq!(named(older.name).map(|r| r.name), Some(older.name));
        assert_eq!(older.updates.map(|u| u.from), None, "{}", older.name);
        let roles = |r: &Release| r.files.iter().map(|p| p.role).collect::<Vec<_>>();
        assert_eq!((newer.engine, roles(newer)), (older.engine, roles(older)));
        assert_eq!(newer.default_speaker, older.default_speaker);
        let codes = |r: &Release| r.listing().languages.iter().map(|l| l.code).collect::<Vec<_>>();
        let (now, before) = (codes(newer), codes(older));
        let added: Vec<_> = now.iter().filter(|c| !before.contains(c)).collect();
        assert_eq!(added, [&"cmn"], "{}", newer.name);
        assert!(before.iter().all(|c| now.contains(c)), "{} lost a language", newer.name);
    }
}

/// AC4: the files an update fetches are the new talker and nothing else, on a desktop and on Android, where the codec's
/// LiteRT export is installed too. A release that updates none has no such list.
#[test]
fn an_update_fetches_the_talker_alone() {
    for (newer, _, size) in UPDATES {
        for android_litert in [false, true] {
            let files = update_files(named(newer.name).unwrap(), android_litert);
            let roles: Vec<_> = files.iter().map(|p| (p.role, p.size)).collect();
            assert_eq!(roles, [("talker", size)], "{} android {android_litert}", newer.name);
            assert_eq!(files[0], &newer.files[0]);
        }
    }
    for r in RELEASES.iter().copied().filter(|r| r.updates.is_none()) {
        assert!(update_files(r, true).is_empty(), "{}", r.name);
    }
}

/// AC4 where the files are taken from the cache: with the older release's files there, a load by the plain name asks for
/// one file, the new talker. The codec and its export are found.
#[test]
fn a_cache_with_the_older_release_downloads_the_talker_alone() {
    let older = named("hk-cantonese-1.7b-v0.0.5").unwrap();
    let held = holding("talker-alone", &install_files(older, true));
    let (fetch, mut said) = (Recording::default(), Vec::new());
    let why = resolve(&QWEN3_TTS, &[None, None], &held.0, false, &fetch, &mut |m| {
        said.push(m.to_string())
    })
    .unwrap_err();
    assert!(why.contains("no network in this test"), "{why}");
    let talker = &QWEN3_TTS.files[0];
    assert_eq!(*fetch.0.borrow(), [talker.url]);
    // What it said it would fetch, before it started: a failed first file hides no second one.
    assert!(said[0].starts_with("downloading 1 file(s) of "), "{said:?}");
    assert!(said[0].contains("1.30 GB (1298869504 bytes) in all"), "{said:?}");

    let export = resolve_optional(&QWEN3_TTS_CODEC_LITERT, &held.0, false, &fetch, &mut |_| {});
    assert_eq!(export.map(|f| f.source), Some(Source::Cache));
    assert_eq!(fetch.0.borrow().len(), 1, "{:?}", fetch.0.borrow());
}

/// With no network, a plain name whose files are not in the cache is refused, and the refusal names the older release
/// when that one can be loaded now, which it can: by its own name, from the cache, with nothing fetched.
#[test]
fn offline_the_refusal_names_the_older_release_that_is_in_the_cache() {
    let fetch = Recording::default();
    let offline = |r: &'static Release, given: &[Option<PathBuf>], cache: &Cache| {
        resolve(r, given, cache, true, &fetch, &mut |_| {})
    };
    for (i, (newer, older, _)) in UPDATES.into_iter().enumerate() {
        let (newer, older) = (named(newer.name).unwrap(), named(older.name).unwrap());
        let held = holding(&format!("offline-{i}"), &older.files.iter().collect::<Vec<_>>());
        let why = offline(newer, &[None, None], &held.0).unwrap_err();
        let says = format!(
            "{} is in the cache and can be loaded now; {} needs a download: talker {} is not in the cache",
            older.name, newer.name, newer.files[0].file_name
        );
        assert!(why.starts_with(&says), "{why}");
        assert!(why.contains("offline mode does not download it from https://"), "{why}");

        let files = offline(older, &[None, None], &held.0).unwrap();
        let paths: Vec<_> = files.iter().map(|f| f.path.clone()).collect();
        assert_eq!(paths, [0, 1].map(|n| held.0.path_for(&older.files[n])));
    }

    // Not when one of its files is missing too, unless that one was given as a path.
    let held = holding("offline-no-codec", &[&QWEN3_TTS_V005.files[0]]);
    let why = offline(&QWEN3_TTS, &[None, None], &held.0).unwrap_err();
    assert!(
        why.starts_with("talker ") && !why.contains("can be loaded now"),
        "{why}"
    );
    let why = offline(&QWEN3_TTS, &[None, Some("my-codec.gguf".into())], &held.0).unwrap_err();
    assert!(why.starts_with("hk-cantonese-1.7b-v0.0.5 is in the cache"), "{why}");
    // Nor by a release that updates none, or one the cache's files are not an older release of.
    for r in [&QWEN3_TTS_V005_Q8, &QWEN3_TTS_Q8] {
        let why = offline(r, &[None, Some("my-codec.gguf".into())], &held.0).unwrap_err();
        assert!(!why.contains("can be loaded now"), "{}: {why}", r.name);
    }
    assert!(fetch.0.borrow().is_empty(), "fetched {:?}", fetch.0.borrow());
}
