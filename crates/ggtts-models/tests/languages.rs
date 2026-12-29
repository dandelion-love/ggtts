//! #1391: which release a talker file is, for the languages the catalogue knows and the file does not declare. Its
//! content decides, it is read whole at most once, and a file that could not be read is never taken for another file.
//! Small stand-in files and releases; nothing is fetched.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use ggtts_core::languages::{Identity, ReleaseLanguages};
use ggtts_core::options::LANGUAGES;
use ggtts_models::{check_pinned, identify, Cache, PinCheck, Pinned, Release, KITTEN_CANTONESE, QWEN3_TTS, RELEASES};
use sha2::{Digest, Sha256};

/// The bytes of a stand-in for a released talker, of a length no other test's stand-in has. A process remembers a file's
/// hash by its device, inode, length and modified time. A test's deleted file leaves its inode to the next one, within
/// one tick of the clock, so files of one length in two tests would be taken for one file. The lengths are two apart: a
/// file one byte longer than a test's own is no other test's either.
fn stand_in() -> Vec<u8> {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let mut bytes = b"GGUF a stand-in for a released talker".to_vec();
    bytes.resize(bytes.len() + 2 * MADE.fetch_add(1, Ordering::Relaxed), b'.');
    bytes
}

/// A folder of the test's own, removed however the test ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

fn scratch(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("ggtts-models-languages-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}

/// A release whose talker is `bytes`, and whose `chinese` row reads Cantonese.
fn release(name: &'static str, bytes: &[u8]) -> &'static Release {
    let files: &'static [Pinned] = Box::leak(Box::new([Pinned {
        role: "talker",
        file_name: "talker.gguf",
        url: "https://example.invalid/talker",
        size: bytes.len() as u64,
        sha256: Box::leak(format!("{:x}", Sha256::digest(bytes)).into_boxed_str()),
        licence: "Apache-2.0",
    }]));
    Box::leak(Box::new(Release {
        name,
        files,
        speakers: &[],
        default_speaker: None,
        codec_litert: None,
        languages: Some(ReleaseLanguages {
            declares: &[("chinese", 5)],
            reads: &[("yue", "chinese")],
        }),
        edition: None,
        ..QWEN3_TTS
    }))
}

/// The length and the first bytes of `talker`, and another last byte.
fn same_size(talker: &[u8]) -> Vec<u8> {
    let mut other = talker.to_vec();
    *other.last_mut().unwrap() ^= 1;
    other
}

fn model(id: &Identity) -> Option<&'static str> {
    match id {
        Identity::Release(known) => Some(known.model),
        _ => None,
    }
}

/// A released file under any name is the release, by its bytes. The first question that may read it does; one that may
/// not says it has not been checked, and after a check both know.
#[test]
fn a_released_file_is_known_by_its_content_and_read_once() {
    let (root, talker) = (scratch("content"), stand_in());
    let ours = release("ours", &talker);
    let path = root.join("renamed.gguf");
    std::fs::write(&path, &talker).unwrap();
    let cache = root.join("cache");
    match identify(&path, &[ours], Some(&cache), false) {
        Identity::Unchecked(like) => assert_eq!(like.iter().map(|k| k.model).collect::<Vec<_>>(), ["ours"]),
        other => panic!("{other:?}"),
    }
    assert!(!cache.exists(), "looking without reading leaves no record");
    assert_eq!(model(&identify(&path, &[ours], Some(&cache), true)), Some("ours"));
    assert_eq!(std::fs::read_dir(cache.join("pinned-checks")).unwrap().count(), 1);
    assert_eq!(model(&identify(&path, &[ours], Some(&cache), false)), Some("ours"));
}

/// The same size and the same start with other content is no release, and neither is another size. With two releases of
/// one size, the content says which.
#[test]
fn a_file_with_other_content_is_no_release() {
    let (root, talker) = (scratch("other"), stand_in());
    let other = same_size(&talker);
    let (ours, twin) = (release("ours", &talker), release("twin", &other));
    let path = root.join("talker.gguf");
    std::fs::write(&path, &other).unwrap();
    assert_eq!(identify(&path, &[ours], None, true), Identity::Unknown);
    assert_eq!(model(&identify(&path, &[ours, twin], None, true)), Some("twin"));
    let longer = root.join("longer.gguf");
    std::fs::write(&longer, [&talker[..], b"x"].concat()).unwrap();
    assert_eq!(identify(&longer, &[ours, twin], None, false), Identity::Unknown);
    assert_eq!(
        identify(&root.join("missing.gguf"), &[ours], None, true),
        Identity::Unknown
    );
}

/// A file in the model cache was verified when it arrived, so it is known without being read. The stand-in's bytes are
/// not the release's: only the cache's own record can have answered.
#[test]
fn a_cached_file_is_known_without_being_read() {
    let (root, talker) = (scratch("cached"), stand_in());
    let ours = release("ours", &talker);
    let cache = Cache::new(root.to_path_buf());
    let path = cache.path_for(&ours.files[0]);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &talker).unwrap();
    assert!(
        cache.check(&ours.files[0], &mut |_| {}).unwrap(),
        "verified, and recorded"
    );
    let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::fs::write(&path, same_size(&talker)).unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(mtime).unwrap();
    assert_eq!(model(&identify(&path, &[ours], Some(&root), false)), Some("ours"));
    assert!(!root.join("pinned-checks").exists(), "nothing was read");
}

/// An earlier build recorded a yes or a no for each pin, and a file it could not open as a no. That record is not used.
#[test]
fn a_record_an_earlier_build_left_is_not_used() {
    let (root, talker) = (scratch("earlier"), stand_in());
    let ours = release("ours", &talker);
    let path = root.join("talker.gguf");
    std::fs::write(&path, &talker).unwrap();
    let cache = root.join("cache");
    let records = cache.join("pinned-checks");
    // Where a record of this build goes, so the earlier one is planted over it as well as under its own name.
    assert_eq!(check_pinned(&path, &ours.files[0], Some(&cache)), PinCheck::Match);
    let now = std::fs::read_dir(&records).unwrap().next().unwrap().unwrap().path();
    let mine: serde_json::Value = serde_json::from_slice(&std::fs::read(&now).unwrap()).unwrap();
    let key = format!("{} {}", mine["file"].as_str().unwrap(), ours.files[0].sha256);
    let earlier = serde_json::json!({"key": key, "matches": false}).to_string();
    std::fs::write(
        records.join(format!("{:x}.json", Sha256::digest(key.as_bytes()))),
        &earlier,
    )
    .unwrap();
    std::fs::write(&now, &earlier).unwrap();
    assert!(ggtts_models::is_pinned_on_record(&path, &ours.files[0], Some(&cache)));
    let rewritten: serde_json::Value = serde_json::from_slice(&std::fs::read(&now).unwrap()).unwrap();
    assert_eq!(rewritten, mine, "the file was read again and recorded");
}

/// A file behind a descriptor may be one this process cannot open by path: Android gives a file of a picked folder so.
#[cfg(any(target_os = "linux", target_os = "android"))]
mod descriptor {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::PermissionsExt;

    /// Gives the file its mode back however the test ends.
    struct Restore(PathBuf);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o600));
        }
    }

    fn mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    /// The descriptor is read, not reopened, so the released file is known behind it.
    #[test]
    fn a_descriptor_whose_file_may_not_be_opened_is_read() {
        let (root, talker) = (scratch("descriptor"), stand_in());
        let ours = release("ours", &talker);
        let path = root.join("talker.gguf");
        std::fs::write(&path, &talker).unwrap();
        let held = std::fs::File::open(&path).unwrap();
        let _restore = Restore(path.clone());
        mode(&path, 0o000);
        let fd = PathBuf::from(format!("/proc/self/fd/{}", held.as_raw_fd()));
        if std::fs::File::open(&fd).is_ok() {
            eprintln!("skipped: this user reads a mode-000 file (root?), so a reopen cannot be told apart");
            return;
        }
        assert_eq!(check_pinned(&fd, &ours.files[0], None), PinCheck::Match);
        assert_eq!(model(&identify(&fd, &[ours], None, true)), Some("ours"));
    }

    /// A file that cannot be read is neither the release nor another file. That is not remembered, in this process or on
    /// record, so the file is known as soon as it can be read.
    #[test]
    fn an_unreadable_file_is_said_to_be_unreadable_and_not_remembered() {
        let (root, talker) = (scratch("unreadable"), stand_in());
        let ours = release("ours", &talker);
        let path = root.join("talker.gguf");
        std::fs::write(&path, &talker).unwrap();
        let cache = root.join("cache");
        let _restore = Restore(path.clone());
        mode(&path, 0o000);
        if std::fs::File::open(&path).is_ok() {
            eprintln!("skipped: this user reads a mode-000 file (root?)");
            return;
        }
        let PinCheck::Unreadable(why) = check_pinned(&path, &ours.files[0], Some(&cache)) else {
            panic!("a file that cannot be opened has not been compared")
        };
        assert!(why.contains("ermission denied"), "{why}");
        match identify(&path, &[ours], Some(&cache), true) {
            Identity::Unreadable { like, why } => {
                assert_eq!(like[0].model, "ours");
                assert!(why.contains("ermission denied"), "{why}");
            }
            other => panic!("{other:?}"),
        }
        assert!(!cache.join("pinned-checks").exists(), "nothing recorded");
        mode(&path, 0o600);
        assert_eq!(check_pinned(&path, &ours.files[0], Some(&cache)), PinCheck::Match);
        assert_eq!(model(&identify(&path, &[ours], Some(&cache), true)), Some("ours"));
    }
}

/// The Cantonese releases of Qwen3-TTS answer `yue`, `zh` and no language with one row, from the catalogue alone. The
/// ones whose file declares `cmn` take it, on a row of its own, and the others refuse it with the reason. A release that
/// takes no language has nothing to say of one.
#[test]
fn the_catalogue_answers_for_a_release_before_a_download() {
    let speak: Vec<&Release> = RELEASES.iter().copied().filter(|r| r.languages.is_some()).collect();
    let mandarin: Vec<(&str, bool)> = speak
        .iter()
        .map(|r| (r.name, r.check_language(Some("cmn")).is_ok()))
        .collect();
    assert_eq!(
        mandarin,
        [
            ("hk-cantonese-1.7b", true),
            ("hk-cantonese-1.7b-q8", true),
            ("hk-cantonese-1.7b-v0.0.5", false),
            ("hk-cantonese-1.7b-v0.0.5-q8", false),
            ("hk-cantonese-0.6b", false),
        ]
    );
    for (r, (_, mandarin)) in speak.into_iter().zip(mandarin) {
        for ok in [None, Some("auto"), Some("zh"), Some("yue"), Some("en")] {
            assert_eq!(r.check_language(ok), Ok(()), "{} {ok:?}", r.name);
        }
        if !mandarin {
            let why = r.check_language(Some("cmn")).unwrap_err();
            assert!(why.starts_with("load.language: cmn (Mandarin) refused: "), "{why}");
            assert!(why.contains(r.name) && why.contains("in Cantonese"), "{why}");
        }
        // A read is answered as a load is, with the same sentence, which names no option.
        for asked in LANGUAGES {
            let of_load = r.check_language(Some(asked));
            let of_load = of_load.map_err(|why| why.strip_prefix("load.language: ").unwrap().to_string());
            assert_eq!(r.check_read_language(Some(asked)), of_load, "{} {asked}", r.name);
        }
        assert_eq!(r.check_read_language(None), Ok(()));
        let listing = r.listing();
        let spoken = &listing.languages[0];
        assert_eq!((spoken.code, spoken.default), ("yue", true));
        assert_eq!((spoken.id, &spoken.asked_as[..]), (2055, &["yue", "zh"][..]));
        let missing: Vec<&str> = listing.missing.iter().map(|m| m.code).collect();
        let cmn: Vec<_> = listing.languages.iter().filter(|l| l.code == "cmn").collect();
        if mandarin {
            assert_eq!((listing.languages.len(), &missing[..]), (11, &[][..]), "{}", r.name);
            assert_eq!((cmn[0].id, cmn[0].default), (2087, false), "{}", r.name);
            assert_eq!(cmn[0].names, ["cmn", "mandarin"], "{}", r.name);
            assert_eq!(cmn[0].asked_as, ["cmn"], "{}", r.name);
        } else {
            assert_eq!(
                (listing.languages.len(), &missing[..]),
                (10, &["cmn"][..]),
                "{}",
                r.name
            );
            assert!(cmn.is_empty(), "{}", r.name);
        }
        assert!(listing.unchecked.is_empty() && listing.defect.is_none());
    }
    assert_eq!(
        KITTEN_CANTONESE.check_language(Some("cmn")),
        Ok(()),
        "its engine refuses the option"
    );
    assert_eq!(KITTEN_CANTONESE.check_read_language(Some("cmn")), Ok(()));
    assert_eq!(KITTEN_CANTONESE.listing(), Default::default());
}

/// The real files, where this machine has them: `GGTTS_RELEASED_TALKER` is a talker of the catalogue. Its header is what
/// the catalogue says it declares.
#[test]
#[ignore = "needs GGTTS_RELEASED_TALKER, a released Qwen3-TTS talker"]
fn a_released_talker_declares_what_the_catalogue_says() {
    let path = PathBuf::from(std::env::var_os("GGTTS_RELEASED_TALKER").expect("GGTTS_RELEASED_TALKER"));
    let Identity::Release(known) = identify(&path, RELEASES, None, true) else {
        panic!("{} is no released talker", path.display())
    };
    let release = RELEASES.iter().find(|r| r.name == known.model).unwrap();
    let header = ggtts_core::gguf_meta::header(&path).unwrap();
    let raw = |key: &str| &header.kv.iter().find(|kv| kv.key == key).expect(key).raw;
    let declares = release.languages.unwrap().declares;
    let names: Vec<&str> = declares.iter().map(|(n, _)| *n).collect();
    let rows: Vec<i32> = declares.iter().map(|(_, row)| *row).collect();
    use ggtts_core::{gguf_meta::Kv, languages};
    assert_eq!(
        raw(languages::NAMES_KEY),
        &Kv::strings("", &names).raw,
        "{}",
        release.name
    );
    assert_eq!(raw(languages::IDS_KEY), &Kv::ints("", &rows).raw, "{}", release.name);
}
