//! The model files a render needs when it is not given them: a table pinned by sha256, a per-user cache, and a
//! download that is verified before anything uses it.
//!
//! * **The table** ([`QWEN3_TTS`]) names each default file of an engine by an exact URL at a fixed commit, its size,
//!   its sha256 and its licence. "Latest" means the newest release this build knows about; a newer release needs a
//!   new table, never a moving branch.
//! * **A given path wins.** [`resolve`] uses a file named on the command line as it is: it is never downloaded over
//!   and never compared with the table, so an unreleased model can be rendered. Its sha256 is computed once per run
//!   for the record ([`ModelFile::ensure_sha256`]), never compared with anything.
//! * **The cache** ([`Cache`]) holds each file at `models/<sha256>/<file name>` under one root, the platform's
//!   per-user cache directory or `GGTTS_CACHE_DIR`. A download goes to a temporary name in the same directory, is
//!   hashed as it arrives, and is renamed into place only when its size and sha256 match the table. On a mismatch
//!   or an interruption the partial file is deleted.
//! * **Re-verification is cheap.** After a file is verified, a sidecar (`<file name>.verified`) records its sha256,
//!   size and modification time. A later run trusts the file when the sidecar names the pinned hash and the size and
//!   modification time still match; otherwise it hashes the file again (a few seconds for 2 GB) and removes it if
//!   it does not match. The trade-off: an edit that keeps both the size and the modification time is not noticed
//!   until the sidecar is deleted. The cache is ggtts's own directory, so that edit would have to be deliberate.
//! * **Two processes at once** each download to their own temporary name, and the rename is atomic, so a lost race
//!   costs a second download, never a corrupt file.
//! * **Each download holds a separate guard** before staging appears until publication finishes: Unix uses
//!   `flock`; Windows opens the guard without sharing. Cleanup checks that guard before touching the partial or its
//!   staging name, including the Windows close-before-rename window. A dead writer's partial is removed on the next
//!   resolve. A crash before a partial appears or after publication can leave a small orphan guard, which is not
//!   removed automatically. Concurrent processes using older library versions do not honor these guards.
//! * **On local filesystems with working process locks**, active guarded downloads are not removed by another current
//!   process. Filesystems that do not implement those locking semantics are not covered by this guarantee.
//! * **A download that stops sending** fails after [`READ_IDLE`] without a byte, naming the file and how much arrived.
//!   Progress is reported every [`PROGRESS_EVERY`].

pub mod profiles;

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ggtts_core::languages::{self, Declared, Identity, Known, Languages, ReleaseLanguages};
use sha2::{Digest, Sha256};

/// Overrides the cache root.
pub const CACHE_ENV: &str = "GGTTS_CACHE_DIR";

/// A download that receives nothing for this long has stalled, and fails.
pub const READ_IDLE: Duration = Duration::from_secs(60);

/// How often a download reports its progress.
pub const PROGRESS_EVERY: Duration = Duration::from_secs(5);

/// One default file of an engine, pinned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pinned {
    /// What the engine uses it as, for example `talker` or `codec`.
    pub role: &'static str,
    pub file_name: &'static str,
    /// The exact URL, at a fixed commit.
    pub url: &'static str,
    pub size: u64,
    /// Lower-case hex.
    pub sha256: &'static str,
    /// The file's licence, as its publisher states it.
    pub licence: &'static str,
}

/// One named release: the files of one engine, in the order the engine's command-line paths take them.
#[derive(Debug)]
pub struct Release {
    /// What `load.model` (`--model`) names it by. Never a file name: it has no path separator and no `.gguf`.
    pub name: &'static str,
    /// Human-readable model name and brief guidance for a model picker.
    pub title: &'static str,
    pub description: &'static str,
    /// Version and publisher's language guidance, when available for this particular file.
    pub edition: Option<Edition>,
    /// Whether this release needs a caller-provided prepared reference voice.
    pub requires_voice: bool,
    pub engine: &'static str,
    /// Where the files come from, for messages and the README.
    pub release: &'static str,
    pub files: &'static [Pinned],
    /// The speakers the default model has.
    pub speakers: &'static [&'static str],
    /// The speaker a render uses when it is given none and the model is this release's.
    pub default_speaker: Option<&'static str>,
    /// The resident memory a load of this release needs, in bytes: the peak of a load and one 20-character read on a
    /// desktop CPU (x86-64, 4 threads), measured with `/usr/bin/time -v ggtts-render`. `None` where it is not
    /// measured. A front end compares it with the device's available memory before a load. A long read can need more,
    /// which depends on the render settings and is not stated here.
    pub memory: Option<u64>,
    /// The LiteRT export of this release's codec that an Android LiteRT build takes by default (#818,
    /// [`codec_litert_default`]), or `None` where its codec has none.
    pub codec_litert: Option<&'static Pinned>,
    /// What its talker's language table declares, and which language its Chinese is. `None` for an engine that takes no
    /// language.
    pub languages: Option<ReleaseLanguages>,
    /// The older release this one is a newer version of, or `None`. A front end that has the older one offers this one
    /// by it, with the files [`update_files`] gives.
    pub updates: Option<Update>,
}

/// The version and bit depth of the talker. The languages here are those the publisher
/// lists for this quantization. They never restrict the engine's runtime language options.
#[derive(Debug, Clone, Copy)]
pub struct Edition {
    pub version: &'static str,
    pub bits: u8,
    /// Empty when the publisher's list is unavailable.
    pub listed_languages: &'static [&'static str],
}

/// What a newer release says of the older one it updates ([`Release::updates`]). It is a statement and starts nothing:
/// the older release keeps its own name in the catalogue, so it can still be installed and loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Update {
    /// The older release's name.
    pub from: &'static str,
    /// What the newer one adds, in a few words for a person.
    pub adds: &'static str,
}

impl Release {
    /// The size of every file, in bytes.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|p| p.size).sum()
    }

    /// The file its language table is in, for a release that has one.
    fn talker(&self) -> Option<&'static Pinned> {
        self.languages
            .and_then(|_| self.files.iter().find(|p| p.role == "talker"))
    }

    fn known(&self) -> Known {
        Known {
            model: self.name,
            reads: self.languages.map_or(&[][..], |l| l.reads),
        }
    }

    /// What a load of this release speaks, from its catalogue entry alone: the listing a loaded engine gives
    /// ([`ggtts_core::engine::Engine::languages`]). Empty for an engine that takes no language.
    pub fn listing(&self) -> languages::Listing {
        self.spoken().as_ref().map(languages::listing).unwrap_or_default()
    }

    /// What a load of this release keeps of its languages. `None` for an engine that takes no language.
    fn spoken(&self) -> Option<Languages> {
        self.languages.map(|l| Languages {
            declared: Declared::of_release(&l),
            identity: Identity::Release(self.known()),
        })
    }

    /// Refuses a `load.language` this release does not have, in the words a load of it would use, so a front end that
    /// loads a named or default release can refuse before anything is downloaded. `None` is an unset option.
    pub fn check_language(&self, asked: Option<&str>) -> Result<(), String> {
        match (asked, self.spoken()) {
            (Some(asked), Some(of)) => languages::resolve(asked, &of.declared, &of.identity).map(drop),
            _ => Ok(()),
        }
    }

    /// Refuses a `render.read_language` this release does not have, in the words its loaded model would use, so a front
    /// end that loads a release for one read can refuse before anything is downloaded. The refusal names no option, as
    /// [`languages::for_read`]'s does not. `None` is an unset option.
    pub fn check_read_language(&self, asked: Option<&str>) -> Result<(), String> {
        match (asked, self.spoken()) {
            // The load's own row answers only a read that gives no language.
            (Some(_), Some(of)) => languages::for_read(asked, -1, &of).map(drop),
            _ => Ok(()),
        }
    }

    /// The files' licences, each once, in file order, joined with `, `.
    pub fn licences(&self) -> String {
        let mut seen: Vec<&str> = Vec::new();
        for p in self.files {
            if !seen.contains(&p.licence) {
                seen.push(p.licence);
            }
        }
        seen.join(", ")
    }
}

/// An engine's default files are a release: the one [`defaults_for`] gives.
pub type Defaults = Release;

/// The languages of a Hong Kong Cantonese Qwen3-TTS release whose talker declares the ten names of the model it was made
/// from. They do not say which Chinese its `chinese` row speaks, and the file of the model it was made from has the same
/// ten, so its publisher's statement stands here: the row speaks Cantonese. A release whose file declares other names
/// gets an entry of its own.
const HK_CANTONESE: ReleaseLanguages = ReleaseLanguages {
    declares: &[
        ("chinese", 2055),
        ("english", 2050),
        ("german", 2053),
        ("italian", 2070),
        ("portuguese", 2071),
        ("spanish", 2054),
        ("japanese", 2058),
        ("korean", 2064),
        ("french", 2061),
        ("russian", 2069),
    ],
    reads: &[("yue", "chinese")],
};

/// The languages of the 1.7B release v0.0.6: the ten names of [`HK_CANTONESE`], and `cmn` and `mandarin` for the one row
/// it adds. Its `chinese` row is still Cantonese.
const HK_CANTONESE_AND_MANDARIN: ReleaseLanguages = ReleaseLanguages {
    declares: &[
        ("chinese", 2055),
        ("english", 2050),
        ("german", 2053),
        ("italian", 2070),
        ("portuguese", 2071),
        ("spanish", 2054),
        ("japanese", 2058),
        ("korean", 2064),
        ("french", 2061),
        ("russian", 2069),
        ("cmn", 2087),
        ("mandarin", 2087),
    ],
    reads: &[("yue", "chinese")],
};

/// The 12 Hz codec of the 1.7B releases. Its bytes are the same in v0.0.5 and v0.0.6, so the releases share this one pin,
/// and a codec that is already in the cache or installed serves all of them.
const QWEN3_TTS_CODEC: Pinned = Pinned {
    role: "codec",
    file_name: "qwen-tokenizer-12hz-q8_0.gguf",
    url: "https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF/resolve/3fc8293176c9208354759510817cfccc161dabbb/qwen-tokenizer-12hz-q8_0.gguf",
    size: 291_150_624,
    sha256: "7771c653aea5d26cdbf461cf00279b78e6c97af5f313da3a8cb3d2b61b837824",
    licence: "Apache-2.0",
};

/// Qwen3-TTS, `hk-cantonese-1.7b`: the 4-bit talker of `jmtl/hk-cantonese-cc0-qwen3-tts-GGUF` v0.0.6 (commit
/// `17283d54d7b3f454f1f61c77d3d5c2a5ea966a08`) and the 12 Hz codec. It is the qwen3-tts engine's default. The talker is
/// v0.0.5's ([`QWEN3_TTS_V005`]) with one added row in its codec embedding, 2087, which speaks Mandarin. Every other
/// weight is the same, so its Cantonese, its speed and its memory are v0.0.5's, and so is what a steering vector made
/// for v0.0.5 does. Both files are Apache-2.0 by the repository's card. The default speaker is `hk_voice_343`, the voice
/// the card's own example renders. The 8-bit talker is [`QWEN3_TTS_Q8`].
pub const QWEN3_TTS: Release = Release {
    name: "hk-cantonese-1.7b",
    title: "Qwen3-TTS 1.7B",
    edition: Some(Edition {
        version: "v0.0.6",
        bits: 4,
        // https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF#asking-for-a-language
        listed_languages: &["yue", "cmn", "en", "ko", "de", "fr", "ru", "es"],
    }),
    description: "Recommended",
    requires_voice: false,
    engine: "qwen3-tts",
    release: "jmtl/hk-cantonese-cc0-qwen3-tts-GGUF v0.0.6 (4-bit talker)",
    files: &[
        Pinned {
            role: "talker",
            file_name: "qwen-talker-hk-cantonese-cc0-v0.0.6-q4_0.gguf",
            url: "https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF/resolve/17283d54d7b3f454f1f61c77d3d5c2a5ea966a08/qwen-talker-hk-cantonese-cc0-v0.0.6-q4_0.gguf",
            size: 1_298_869_504,
            sha256: "132d0566167ce5b2a9ac8244e41d86417010f2b078645e8b9499a25abbd6b011",
            licence: "Apache-2.0",
        },
        QWEN3_TTS_CODEC,
    ],
    speakers: &["hk_voice_343", "hk_voice_777"],
    default_speaker: Some("hk_voice_343"),
    memory: Some(2_304_970_752),
    codec_litert: Some(&QWEN3_TTS_CODEC_LITERT),
    languages: Some(HK_CANTONESE_AND_MANDARIN),
    updates: Some(Update {
        from: "hk-cantonese-1.7b-v0.0.5",
        adds: "Mandarin",
    }),
};

/// Qwen3-TTS, `hk-cantonese-1.7b-v0.0.5`: what `hk-cantonese-1.7b` named until v0.0.6, under a name of its own, for an
/// install that has it and for anyone who stays on it. Its talker is the 4-bit one of v0.0.5 (commit
/// `3fc8293176c9208354759510817cfccc161dabbb`), on `Qwen3-TTS-12Hz-1.7B-Base`: that release's q8_0 talker with its
/// transformer blocks' linear weights requantized to Q4_0 and everything else as released
/// (`crates/ggtts-qwen3-tts/scripts/cp_requant.py`, #602), 1.45x faster generation on a desktop CPU and judged not worse
/// than q8_0 in a blind listen.
pub const QWEN3_TTS_V005: Release = Release {
    name: "hk-cantonese-1.7b-v0.0.5",
    title: "Qwen3-TTS 1.7B",
    edition: Some(Edition {
        version: "v0.0.5",
        bits: 4,
        listed_languages: &[],
    }),
    description: "The previous version · no Mandarin",
    requires_voice: false,
    engine: "qwen3-tts",
    release: "jmtl/hk-cantonese-cc0-qwen3-tts-GGUF v0.0.5 (4-bit talker)",
    files: &[
        Pinned {
            role: "talker",
            file_name: "qwen-talker-hk-cantonese-cc0-v0.0.5-q4_0.gguf",
            url: "https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF/resolve/3fc8293176c9208354759510817cfccc161dabbb/qwen-talker-hk-cantonese-cc0-v0.0.5-q4_0.gguf",
            size: 1_298_869_472,
            sha256: "90ab4088135cd5337aaffee4addcde5437b33bcdc3d542cda225d4908c4b762f",
            licence: "Apache-2.0",
        },
        QWEN3_TTS_CODEC,
    ],
    speakers: &["hk_voice_343", "hk_voice_777"],
    default_speaker: Some("hk_voice_343"),
    memory: Some(2_304_970_752),
    codec_litert: Some(&QWEN3_TTS_CODEC_LITERT),
    languages: Some(HK_CANTONESE),
    updates: None,
};

/// The Qwen3-TTS 12 Hz codec decoder exported to LiteRT with carried state (#820). Its `b16` signature
/// keeps the causal convolution, transpose-convolution and attention context between blocks, so every chunk can
/// decode on the GPU without padding to a whole-chunk window or falling back at 192 frames. The export stores fp16
/// weights and carries the GPU fixes. The source codec is the same pinned 12 Hz codec used by the GGUF release.
/// Android builds with LiteRT take it as `load.codec_litert` when the codec is a default one and none is given
/// ([`codec_litert_default`]); other platforms and explicitly named files are unaffected.
pub const QWEN3_TTS_CODEC_LITERT: Pinned = Pinned {
    role: "codec_litert",
    file_name: "qwen-codec-12hz-litert-b16-fp16-gpufix1.tflite",
    url: "https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF/resolve/46aace71d818069217c76d1dd5232554013fc53d/qwen-codec-12hz-litert-b16-fp16-gpufix1.tflite",
    size: 228_517_136,
    sha256: "93c15b08ce9d5e2ceb4e758bf99415c5e79a5742160cd95b3dcb873df5e82fd4",
    licence: "Apache-2.0",
};

/// The `load.codec_runtime` values under which a load takes the codec's LiteRT export by default
/// ([`codec_litert_default`]); unset is one too. Published with the export in the C ABI's catalog
/// (`files[].codec_runtimes`), so a front end that installs and binds the export follows this rule, not a copy of it.
pub const CODEC_LITERT_RUNTIMES: &[&str] = &["auto", "litert-gpu-fp16", "litert-gpu"];

/// Whether a load may take its release's codec LiteRT export (`export`, [`Release::codec_litert`]) as its
/// `load.codec_litert` (#818), on the conditions that need no file read: the release's codec has an export, no LiteRT
/// file is given, `load.codec_runtime` is unset or a GPU one, the talker is not on CUDA, and the build is for Android
/// with LiteRT (`android_litert`). The codec must also be the release's: resolved from the cache, or given as a path
/// whose bytes are the pinned codec's ([`is_pinned`]), which `ggtts_load::default_codec_litert` checks only after this
/// rule passes, so a desktop load never hashes its codec.
pub fn codec_litert_default(
    export: Option<&Pinned>,
    codec_litert_given: bool,
    codec_runtime: Option<&str>,
    cuda: bool,
    android_litert: bool,
) -> bool {
    android_litert
        && export.is_some()
        && !codec_litert_given
        && !cuda
        && codec_runtime.is_none_or(|r| CODEC_LITERT_RUNTIMES.contains(&r))
}

/// The files installing `release` fetches (#818): its own, then [`QWEN3_TTS_CODEC_LITERT`] where a load of it would
/// take that export by [`codec_litert_default`] on this build (`android_litert`) and the release has a codec. A front
/// end that installs a release's files itself and loads them offline (the Android app, through the C ABI's
/// [`ggtts_model_catalog`](../ggtts_ffi/fn.ggtts_model_catalog.html)) then has the export at hand, from this one pin.
/// The export is optional ([`is_optional_install`]): a release installed without it loads with the ggml decoder.
pub fn install_files(release: &'static Release, android_litert: bool) -> Vec<&'static Pinned> {
    let mut files: Vec<&'static Pinned> = release.files.iter().collect();
    if let Some(export) = release.codec_litert {
        if codec_litert_default(Some(export), false, None, false, android_litert)
            && release.files.iter().any(|f| f.role == "codec")
        {
            files.push(export);
        }
    }
    files
}

/// Whether `file`, one of [`install_files`], may be missing from an install that still loads (#818): the codec's LiteRT
/// export, without which the codec decodes on ggml.
pub fn is_optional_install(file: &Pinned) -> bool {
    file.sha256 == QWEN3_TTS_CODEC_LITERT.sha256 && file.url == QWEN3_TTS_CODEC_LITERT.url
}

/// The files an update to `release` fetches, where the release it updates ([`Release::updates`]) is installed: the ones
/// of [`install_files`] that the older install does not have. A file is the same when its content and its name are,
/// which is how [`Cache::path_for`] keeps it. Empty for a release that updates none.
pub fn update_files(release: &'static Release, android_litert: bool) -> Vec<&'static Pinned> {
    let Some(older) = release.updates.and_then(|u| named(u.from)) else {
        return Vec::new();
    };
    let had = install_files(older, android_litert);
    install_files(release, android_litert)
        .into_iter()
        .filter(|f| !had.iter().any(|h| (h.sha256, h.file_name) == (f.sha256, f.file_name)))
        .collect()
}

/// What comparing a file's content with a pin found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinCheck {
    Match,
    NoMatch,
    /// The file could not be read, and why. It says nothing about the content, so it is never remembered.
    Unreadable(String),
}

/// Whether the file at `path` is `pinned`'s: its size, then its sha256 (#818). For a codec given as a path (the
/// Android app binds its release files as descriptors), which is the release's codec when its bytes are. A file that
/// cannot be read is not.
pub fn is_pinned(path: &Path, pinned: &Pinned) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.len() == pinned.size)
        && hash_file(path).is_ok_and(|(size, hash)| size == pinned.size && hash == pinned.sha256)
}

/// [`is_pinned`], hashed once per file (#827), in [`check_pinned`]'s memory.
pub fn is_pinned_remembered(path: &Path, pinned: &Pinned, memo_dir: Option<&Path>) -> bool {
    check_pinned(path, pinned, memo_dir) == PinCheck::Match
}

/// [`is_pinned_remembered`] without its in-process memory: only the record under `memo_dir` (none: always hashed).
#[doc(hidden)]
pub fn is_pinned_on_record(path: &Path, pinned: &Pinned, memo_dir: Option<&Path>) -> bool {
    compare(path, pinned, |meta| hash_on_record(path, meta, memo_dir, true)) == PinCheck::Match
}

/// Compares the file at `path` with `pinned`, hashing it once per file (#827). The hash is remembered against the file's
/// identity (its size, modified time and, on Unix, device and inode, so an Android descriptor path like
/// `/proc/self/fd/N` still matches) for this process, and in a small record under `memo_dir` across runs. A changed
/// file, or a record that is missing, unreadable or for another identity, is hashed again; a file whose size is not the
/// pin's is never hashed.
pub fn check_pinned(path: &Path, pinned: &Pinned, memo_dir: Option<&Path>) -> PinCheck {
    compare(path, pinned, |meta| hash_remembered(path, meta, memo_dir, true))
}

fn compare(
    path: &Path,
    pinned: &Pinned,
    hash: impl FnOnce(&fs::Metadata) -> Option<Result<String, String>>,
) -> PinCheck {
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) => return PinCheck::Unreadable(format!("{}: {e}", path.display())),
    };
    if meta.len() != pinned.size {
        return PinCheck::NoMatch;
    }
    match hash(&meta) {
        Some(Ok(sha256)) if sha256 == pinned.sha256 => PinCheck::Match,
        Some(Err(why)) => PinCheck::Unreadable(why),
        _ => PinCheck::NoMatch,
    }
}

/// The sha256 of the file at `path`, from this process's memory or [`hash_on_record`]. `None` when it is not remembered
/// and `may_hash` is false.
fn hash_remembered(
    path: &Path,
    meta: &fs::Metadata,
    memo_dir: Option<&Path>,
    may_hash: bool,
) -> Option<Result<String, String>> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static SEEN: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    let seen = || {
        SEEN.get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    };
    let id = file_identity(path, meta);
    if let Some(hash) = id.as_ref().and_then(|id| seen().get(id).cloned()) {
        return Some(Ok(hash));
    }
    let found = hash_on_record(path, meta, memo_dir, may_hash);
    if let (Some(id), Some(Ok(hash))) = (id, &found) {
        seen().insert(id, hash.clone());
    }
    found
}

/// The record's format. It is part of the record's name too, so a record of another format is never found: earlier
/// builds recorded a yes or a no for each pin, and a file they could not open was recorded as a no.
const HASH_RECORD: &str = "ggtts-file-hash/1";

/// [`hash_remembered`] from the record under `memo_dir` alone. A hash that could not be made is not recorded.
fn hash_on_record(
    path: &Path,
    meta: &fs::Metadata,
    memo_dir: Option<&Path>,
    may_hash: bool,
) -> Option<Result<String, String>> {
    let id = file_identity(path, meta);
    let record = memo_dir.zip(id.as_deref()).map(|(dir, id)| {
        let name = Sha256::digest(format!("{HASH_RECORD} {id}").as_bytes());
        dir.join("pinned-checks").join(format!("{name:x}.json"))
    });
    let recorded = record
        .as_deref()
        .and_then(|r| fs::read(r).ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .filter(|v| v["format"] == HASH_RECORD && v["file"].as_str() == id.as_deref())
        .and_then(|v| v["sha256"].as_str().map(String::from));
    if let Some(hash) = recorded {
        return Some(Ok(hash));
    }
    if !may_hash {
        return None;
    }
    let hashed = hash_file(path).map(|(_, hash)| hash);
    if let (Some(record), Ok(hash)) = (record.as_deref(), &hashed) {
        let _ = write_record(
            record,
            &serde_json::json!({"format": HASH_RECORD, "file": id, "sha256": hash}),
        );
    }
    Some(hashed)
}

/// Which of `releases` the talker at `path` is, for what the catalogue says of its languages. Its size picks the
/// releases it could be, and its content decides: a file in the cache under `cache_root` was verified when it arrived, a
/// file compared before is remembered ([`check_pinned`]), and any other is read whole only when `may_hash` is true.
pub fn identify(path: &Path, releases: &[&'static Release], cache_root: Option<&Path>, may_hash: bool) -> Identity {
    let Ok(meta) = fs::metadata(path) else {
        return Identity::Unknown;
    };
    let like: Vec<(Known, &Pinned)> = releases
        .iter()
        .filter_map(|r| Some((r.known(), r.talker()?)))
        .filter(|(_, talker)| talker.size == meta.len())
        .collect();
    if like.is_empty() {
        return Identity::Unknown;
    }
    let cache = cache_root.map(|root| Cache::new(root.to_path_buf()));
    let verified = like.iter().find(|(_, talker)| {
        cache
            .as_ref()
            .is_some_and(|c| c.path_for(talker) == path && Cache::sidecar_matches(path, &meta, talker))
    });
    if let Some((known, _)) = verified {
        return Identity::Release(*known);
    }
    let all = || like.iter().map(|(known, _)| *known).collect();
    match hash_remembered(path, &meta, cache_root, may_hash) {
        None => Identity::Unchecked(all()),
        Some(Err(why)) => Identity::Unreadable { like: all(), why },
        Some(Ok(hash)) => like
            .iter()
            .find(|(_, talker)| talker.sha256 == hash)
            .map_or(Identity::Unknown, |(known, _)| Identity::Release(*known)),
    }
}

fn file_identity(path: &Path, meta: &std::fs::Metadata) -> Option<String> {
    let modified = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = path;
        Some(format!(
            "dev{} ino{} size{} mtime{modified}",
            meta.dev(),
            meta.ino(),
            meta.len()
        ))
    }
    #[cfg(not(unix))]
    {
        let full = std::fs::canonicalize(path).ok()?;
        Some(format!("{} size{} mtime{modified}", full.display(), meta.len()))
    }
}

fn write_record(path: &Path, value: &serde_json::Value) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("json.{}.part", std::process::id()));
    std::fs::write(&tmp, value.to_string())?;
    std::fs::rename(&tmp, path)
}

/// One pinned file a load can go without (#818): its cached path, downloaded first unless `offline`. Not in the cache
/// and `offline`, or a download that fails, is `None` with a notice through `say`, and the load goes on without it.
pub fn resolve_optional(
    pinned: &Pinned,
    cache: &Cache,
    offline: bool,
    fetch: &dyn Fetch,
    say: &mut dyn FnMut(&str),
) -> Option<ModelFile> {
    cache.remove_abandoned_partials(pinned);
    let cached = match cache.check(pinned, say) {
        Ok(c) => c,
        Err(e) => {
            say(&format!(
                "{} {}: {e}; going on without it",
                pinned.role, pinned.file_name
            ));
            return None;
        }
    };
    if !cached {
        if offline {
            say(&format!(
                "{} {} is not in the cache and offline mode does not download it; going on without it",
                pinned.role, pinned.file_name
            ));
            return None;
        }
        say(&format!(
            "downloading {} {}, {}, from {} to {}",
            pinned.role,
            pinned.file_name,
            human(pinned.size),
            pinned.url,
            cache.path_for(pinned).display()
        ));
        if let Err(e) = cache.download(pinned, fetch, say) {
            say(&format!(
                "{} {}: {e}; going on without it",
                pinned.role, pinned.file_name
            ));
            return None;
        }
    }
    Some(ModelFile {
        role: pinned.role.to_string(),
        path: cache.path_for(pinned),
        source: Source::Cache,
        sha256: Some(pinned.sha256.to_string()),
        url: Some(pinned.url.to_string()),
    })
}

/// [`QWEN3_TTS`]'s release with its 8-bit (q8_0) talker: 1.9 GB of talker weights instead of 1.2, for anyone who wants
/// the release's own numerics. The codec is the same file.
pub const QWEN3_TTS_Q8: Release = Release {
    name: "hk-cantonese-1.7b-q8",
    title: "Qwen3-TTS 1.7B",
    edition: Some(Edition {
        version: "v0.0.6",
        bits: 8,
        // https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF#asking-for-a-language
        listed_languages: &["yue", "cmn", "en", "ko", "de", "fr", "ru", "es", "ja", "pt", "it"],
    }),
    description: "The 8-bit talker · larger, slower",
    requires_voice: false,
    engine: "qwen3-tts",
    release: "jmtl/hk-cantonese-cc0-qwen3-tts-GGUF v0.0.6 (8-bit talker)",
    files: &[
        Pinned {
            role: "talker",
            file_name: "qwen-talker-hk-cantonese-cc0-v0.0.6-q8_0.gguf",
            url: "https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF/resolve/17283d54d7b3f454f1f61c77d3d5c2a5ea966a08/qwen-talker-hk-cantonese-cc0-v0.0.6-q8_0.gguf",
            size: 2_042_834_176,
            sha256: "4f79ab9abdc9a1b89a117c98c6331ca274420b1ed1c03a08117c1504777f8407",
            licence: "Apache-2.0",
        },
        QWEN3_TTS_CODEC,
    ],
    speakers: &["hk_voice_343", "hk_voice_777"],
    default_speaker: Some("hk_voice_343"),
    memory: Some(3_043_393_536),
    codec_litert: Some(&QWEN3_TTS_CODEC_LITERT),
    languages: Some(HK_CANTONESE_AND_MANDARIN),
    updates: Some(Update {
        from: "hk-cantonese-1.7b-v0.0.5-q8",
        adds: "Mandarin",
    }),
};

/// [`QWEN3_TTS_V005`]'s release with its 8-bit (q8_0) talker, which `hk-cantonese-1.7b-q8` named until v0.0.6.
pub const QWEN3_TTS_V005_Q8: Release = Release {
    name: "hk-cantonese-1.7b-v0.0.5-q8",
    title: "Qwen3-TTS 1.7B",
    edition: Some(Edition {
        version: "v0.0.5",
        bits: 8,
        listed_languages: &[],
    }),
    description: "The previous version, 8-bit · no Mandarin",
    requires_voice: false,
    engine: "qwen3-tts",
    release: "jmtl/hk-cantonese-cc0-qwen3-tts-GGUF v0.0.5 (8-bit talker)",
    files: &[
        Pinned {
            role: "talker",
            file_name: "qwen-talker-hk-cantonese-cc0-v0.0.5-q8_0.gguf",
            url: "https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF/resolve/e6a823291c0189031086865033d0f5e4ad02a8ac/qwen-talker-hk-cantonese-cc0-v0.0.5-q8_0.gguf",
            size: 2_042_834_144,
            sha256: "4eb27e5a3434d15ca818814b8e4f0f1941716654afb8543866732b62f9227041",
            licence: "Apache-2.0",
        },
        QWEN3_TTS_CODEC,
    ],
    speakers: &["hk_voice_343", "hk_voice_777"],
    default_speaker: Some("hk_voice_343"),
    memory: Some(3_043_393_536),
    codec_litert: Some(&QWEN3_TTS_CODEC_LITERT),
    languages: Some(HK_CANTONESE),
    updates: None,
};

/// Smaller pre-release Cantonese model, v0.0.1. It has a single baked speaker and has not passed the 1.7B
/// release's quality gate. The codec is bit-identical to the one used by the 1.7B release.
pub const QWEN3_TTS_06: Release = Release {
    edition: None,
    name: "hk-cantonese-0.6b",
    title: "Hong Kong Cantonese · Qwen3-TTS 0.6B",
    description: "Smaller pre-release · more reading errors",
    requires_voice: false,
    engine: "qwen3-tts",
    release: "jmtl/hk-cantonese-cc0-qwen3-tts-0.6B-GGUF v0.0.1 (pre-release)",
    files: &[
        Pinned {
            role: "talker",
            file_name: "qwen-talker-hk-cantonese-cc0-0.6B-v0.0.1-q8_0.gguf",
            url: "https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-0.6B-GGUF/resolve/bfa29a905295edf621ae914c2c8a77638bafa7b4/qwen-talker-hk-cantonese-cc0-0.6B-v0.0.1-q8_0.gguf",
            size: 968_588_352,
            sha256: "e5644315b510765a7b9eb18bc92d8e45b3c9927a101a4f45f385b9aebcacbf7b",
            licence: "Apache-2.0",
        },
        Pinned {
            role: "codec",
            file_name: "qwen-tokenizer-12hz-q8_0.gguf",
            url: "https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-0.6B-GGUF/resolve/bfa29a905295edf621ae914c2c8a77638bafa7b4/qwen-tokenizer-12hz-q8_0.gguf",
            size: 291_150_624,
            sha256: "7771c653aea5d26cdbf461cf00279b78e6c97af5f313da3a8cb3d2b61b837824",
            licence: "Apache-2.0",
        },
    ],
    speakers: &["hk_voice_343"],
    default_speaker: Some("hk_voice_343"),
    memory: Some(2_022_322_176),
    codec_litert: Some(&QWEN3_TTS_CODEC_LITERT),
    languages: Some(HK_CANTONESE),
    updates: None,
};

/// Every named release this build can download, by [`Release::name`]. A new release is one more entry here, pinned
/// like the others; it changes no engine's default unless [`ALL`] names it too.
/// Cantonese Kitten-TTS 2 QAT TQ1_0 release. It needs a prepared reference voice.
pub const KITTEN_CANTONESE: Release = Release {
    edition: None,
    name: "hk-cantonese-kitten-tq1",
    title: "Hong Kong Cantonese · Kitten-TTS 2",
    description: "Ternary · requires a prepared reference voice",
    requires_voice: true,
    engine: "kitten-tts-2",
    release: "jmtl/hk-cantonese-cc0-kitten-tts-2-qat-GGUF",
    files: &[
        Pinned {
            role: "model",
            file_name: "kitten-cantonese-qat-tq1_0.gguf",
            url: "https://huggingface.co/jmtl/hk-cantonese-cc0-kitten-tts-2-qat-GGUF/resolve/05ff6998a062181fd2b37d55558ed8003d64b8bf/kitten-cantonese-qat-tq1_0.gguf",
            size: 1_260_087_264,
            sha256: "11555aa314f8bd229da03292ad1db3743855a59b47ba7e3dfc002b1824641380",
            licence: "Stellon Labs Community License",
        },
        Pinned {
            role: "codec",
            file_name: "kitten-s3gen.gguf",
            url: "https://huggingface.co/jmtl/hk-cantonese-cc0-kitten-tts-2-qat-GGUF/resolve/05ff6998a062181fd2b37d55558ed8003d64b8bf/kitten-s3gen.gguf",
            size: 1_082_121_824,
            sha256: "54ad2c36c0b322788a55f79dcd0207e3d9114bb6370b6e3f2800ac9b8e362321",
            licence: "MIT",
        },
    ],
    speakers: &[],
    default_speaker: None,
    memory: Some(3_632_164_864),
    codec_litert: None,
    languages: None,
    updates: None,
};

/// VoxCPM2 (2B), 4-bit: one file of [`bluryar/VoxCPM-GGUF`](https://huggingface.co/bluryar/VoxCPM-GGUF) at commit
/// `7a16c13bad65c5505e38df153d69e02f96eb3960`, converted from `openbmb/VoxCPM2` (Apache-2.0). The file holds the
/// language models, the flow head and the VAE, and renders at 48 kHz. It has no named speakers: its voice is its
/// own, or a clip's (`load.voice`). It is the voxcpm engine's default.
pub const VOXCPM2: Release = Release {
    edition: None,
    name: "voxcpm2-2b-q4k",
    title: "Multilingual · VoxCPM2 2B",
    description: "48 kHz · clones a voice from a clip",
    requires_voice: false,
    engine: "voxcpm",
    release: "bluryar/VoxCPM-GGUF (voxcpm2, q4_k)",
    files: &[Pinned {
        role: "model",
        file_name: "voxcpm2-q4_k.gguf",
        url: "https://huggingface.co/bluryar/VoxCPM-GGUF/resolve/7a16c13bad65c5505e38df153d69e02f96eb3960/voxcpm2-q4_k.gguf",
        size: 1_517_531_200,
        sha256: "2cadf3a26b32085366407c1bf8434268d33e78af094dc1fd0b1c25576eb4f15b",
        licence: "Apache-2.0",
    }],
    speakers: &[],
    default_speaker: None,
    memory: Some(1_601_155_072),
    codec_litert: None,
    languages: None,
    updates: None,
};

/// VoxCPM 1.5 (0.8B), 4-bit, from the same repository and commit as [`VOXCPM2`], converted from
/// `openbmb/VoxCPM1.5` (Apache-2.0). Chinese and English, 44.1 kHz. It clones a voice only from a clip with its
/// transcript.
pub const VOXCPM_1_5: Release = Release {
    edition: None,
    name: "voxcpm-1.5-0.8b-q4k",
    title: "Chinese and English · VoxCPM 1.5 0.8B",
    description: "44.1 kHz · smaller · clones a voice from a clip with its transcript",
    requires_voice: false,
    engine: "voxcpm",
    release: "bluryar/VoxCPM-GGUF (voxcpm1.5, q4_k)",
    files: &[Pinned {
        role: "model",
        file_name: "voxcpm1.5-q4_k.gguf",
        url: "https://huggingface.co/bluryar/VoxCPM-GGUF/resolve/7a16c13bad65c5505e38df153d69e02f96eb3960/voxcpm1.5-q4_k.gguf",
        size: 610_029_088,
        sha256: "d3004553fb6512f193d60ec8de98b1aa0378eff47c347481ce009a43a1804397",
        licence: "Apache-2.0",
    }],
    speakers: &[],
    default_speaker: None,
    memory: Some(691_400_704),
    codec_litert: None,
    languages: None,
    updates: None,
};

pub const RELEASES: &[&Release] = &[
    &QWEN3_TTS,
    &QWEN3_TTS_Q8,
    &QWEN3_TTS_V005,
    &QWEN3_TTS_V005_Q8,
    &QWEN3_TTS_06,
    &KITTEN_CANTONESE,
    &VOXCPM2,
    &VOXCPM_1_5,
];

/// Every engine that has default files: the release a render of that engine uses when it names no model. An engine
/// left out renders only from given paths or a named release. The order matters: the first entry is the release a
/// model picker starts on ([`is_picker_default`]).
pub const ALL: &[&Defaults] = &[&QWEN3_TTS, &VOXCPM2];

/// The default files of `engine`, if it has any.
pub fn defaults_for(engine: &str) -> Option<&'static Defaults> {
    ALL.iter().copied().find(|d| d.engine == engine)
}

/// The release named `name`, if this build knows it.
pub fn named(name: &str) -> Option<&'static Release> {
    RELEASES.iter().copied().find(|r| r.name == name)
}

/// Whether `release` is its engine's default.
pub fn is_default(release: &Release) -> bool {
    defaults_for(release.engine).is_some_and(|d| d.name == release.name)
}

/// Whether `release` is the one a model picker starts on: the default of the first engine that has one, which is
/// what a load naming neither an engine nor a model renders with. Exactly one release is.
pub fn is_picker_default(release: &Release) -> bool {
    ALL.first().is_some_and(|d| d.name == release.name)
}

/// Every release name, in table order, joined with `, `: what a refusal of an unknown name lists.
pub fn known_names() -> String {
    RELEASES.iter().map(|r| r.name).collect::<Vec<_>>().join(", ")
}

/// Whether `text` reads as a release name rather than a file: no path separator, no drive or scheme colon, and no
/// `.gguf` or `.json` ending.
fn looks_like_a_name(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    !text.is_empty() && !text.contains(['/', '\\', ':']) && !lower.ends_with(".gguf") && !lower.ends_with(".json")
}

/// What a model setting (`load.model`, `--model`) selects, for an engine (`auto` for any): `Ok(Some(release))` when
/// it names a release, `Ok(None)` when it is a file path or not given. This is the one rule every front end applies:
///
/// * a value equal to a release's name is that release (a local file of that name is given as `./<name>`);
/// * a name of another engine's release is refused, naming both engines;
/// * a value that reads as a name (no path separator, no `.gguf` or `.json` ending), is no release, and is no
///   existing file is refused, listing the known names;
/// * anything else is a path, used as it is.
///
/// The refusal is the message alone; each front end prefixes it with its own spelling of the setting.
pub fn select(engine: &str, model: Option<&Path>) -> Result<Option<&'static Release>, String> {
    let Some(model) = model else {
        return Ok(None);
    };
    let Some(text) = model.to_str() else {
        return Ok(None);
    };
    if let Some(release) = named(text) {
        if engine != "auto" && engine != release.engine {
            return Err(format!(
                "{text} is a {} release, and the engine is {engine}",
                release.engine
            ));
        }
        return Ok(Some(release));
    }
    if looks_like_a_name(text) && !model.exists() {
        return Err(format!(
            "{text} is neither a known model nor a file; the known models are {}",
            known_names()
        ));
    }
    Ok(None)
}

/// One line per release for a listing (`ggtts-render --models`), tab-separated: name, engine, size, licence, whether
/// every file is in `cache` (checked as a render checks it: its verification record, else its hash), and `default`
/// for an engine's default.
pub fn listing(cache: &Cache) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    for r in RELEASES {
        let mut cached = true;
        for p in r.files {
            if !cache.check(p, &mut |_| {})? {
                cached = false;
            }
        }
        lines.push(format!(
            "{}\t{}\t{}\t{}\t{}{}",
            r.name,
            r.engine,
            human(r.size()),
            r.licences(),
            if cached { "cached" } else { "not cached" },
            if is_default(r) { "\tdefault" } else { "" }
        ));
    }
    Ok(lines)
}

/// Where a model file came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The cache, verified against the table.
    Cache,
    /// A path given on the command line, used as it is.
    Path,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Cache => "cache",
            Source::Path => "path",
        }
    }
}

/// One model file a render uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFile {
    pub role: String,
    pub path: PathBuf,
    pub source: Source,
    /// Known without reading the file: the pinned hash of a cached file. `None` for a given path until it is hashed.
    pub sha256: Option<String>,
    /// Where a cached file was fetched from.
    pub url: Option<String>,
}

impl ModelFile {
    pub fn given(role: &str, path: PathBuf) -> Self {
        ModelFile {
            role: role.to_string(),
            path,
            source: Source::Path,
            sha256: None,
            url: None,
        }
    }

    /// Hashes a given file, once: returns how long that took, or `None` when the hash was already known (a cached
    /// file's is the pinned hash it was verified against).
    pub fn ensure_sha256(&mut self) -> Result<Option<Duration>, String> {
        if self.sha256.is_some() {
            return Ok(None);
        }
        let started = std::time::Instant::now();
        self.sha256 = Some(sha256_file(&self.path)?);
        Ok(Some(started.elapsed()))
    }

    /// The file's report entry: `role`, `path`, `sha256`, `source` and `url`. A given file not yet hashed is hashed
    /// now.
    pub fn report(&self) -> Result<serde_json::Value, String> {
        let sha256 = match &self.sha256 {
            Some(h) => h.clone(),
            None => sha256_file(&self.path)?,
        };
        Ok(serde_json::json!({
            "role": self.role, "path": self.path.to_string_lossy(), "sha256": sha256,
            "source": self.source.as_str(), "url": self.url,
        }))
    }
}

/// Opens a URL for reading. The real one is [`Http`]; tests can serve their own.
pub trait Fetch {
    fn open(&self, url: &str) -> Result<Box<dyn Read>, String>;
    /// Cooperative cancellation, checked before verified file publication.
    fn cancelled(&self) -> bool {
        false
    }
}

/// HTTPS over ureq with rustls. Redirects are followed (the hub redirects to its CDN), but never out of HTTPS: every
/// hop is checked. A status other than 2xx is an error, and so is [`READ_IDLE`] without a byte.
pub struct Http {
    agent: ureq::Agent,
}

impl Default for Http {
    fn default() -> Self {
        Http::new(true, READ_IDLE)
    }
}

impl Http {
    /// `https_only` false is for tests against a local plain-HTTP server; `read_idle` is how long a read may wait.
    pub fn new(https_only: bool, read_idle: Duration) -> Self {
        let agent = ureq::Agent::config_builder()
            .https_only(https_only)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_per_read(Some(read_idle))
            .user_agent(concat!("ggtts/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Http { agent }
    }
}

impl Fetch for Http {
    fn open(&self, url: &str) -> Result<Box<dyn Read>, String> {
        let response = self.agent.get(url).call().map_err(|e| e.to_string())?;
        Ok(Box::new(response.into_body().into_reader()))
    }
}

/// The sha256 of a file, as lower-case hex.
pub fn sha256_file(path: &Path) -> Result<String, String> {
    hash_file(path).map(|(_, h)| h)
}

fn hash_file(path: &Path) -> Result<(u64, String), String> {
    // A path that names an open descriptor is read through it: reopening one can be refused where reading is not.
    let mut file = ggtts_core::fdpath::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let read = file.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
        n += read as u64;
    }
    Ok((n, format!("{:x}", hasher.finalize())))
}

/// `bytes` for a person: `2.04 GB (2042834144 bytes)`.
pub fn human(bytes: u64) -> String {
    let (value, unit) = if bytes >= 1_000_000_000 {
        (bytes as f64 / 1e9, "GB")
    } else if bytes >= 1_000_000 {
        (bytes as f64 / 1e6, "MB")
    } else {
        return format!("{bytes} bytes");
    };
    format!("{value:.2} {unit} ({bytes} bytes)")
}

fn mtime_ns(meta: &fs::Metadata) -> Option<u128> {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
}

/// A name no other download in this process or another one is using: the process id and a counter.
fn unique_suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    format!(
        "{}-{}-{nanos}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// A separate lock survives staging and the Windows close-before-rename window.
/// Its name is unique to the partial and never reused.
struct DownloadGuard {
    file: Option<File>,
    path: PathBuf,
}

fn guard_path(partial: &Path) -> PathBuf {
    let mut name = partial.file_name().unwrap_or_default().to_os_string();
    name.push(".guard");
    partial.with_file_name(name)
}

impl DownloadGuard {
    fn create(partial: &Path) -> std::io::Result<Self> {
        let path = guard_path(partial);
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        let file = options.open(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
                let error = std::io::Error::last_os_error();
                let _ = fs::remove_file(&path);
                return Err(error);
            }
        }
        Ok(Self { file: Some(file), path })
    }
}

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = fs::remove_file(&self.path);
    }
}

/// Hold the guard while deleting a partial. Old partials without a guard retain
/// the existing data-file lock check. The writer creates its guard before the
/// partial appears, so a missing guard cannot describe a new live writer.
fn remove_guarded_partial(path: &Path) -> bool {
    let mut base = path.to_path_buf();
    if path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().ends_with(".locking"))
    {
        let name = path.file_name().unwrap().to_string_lossy();
        base = path.with_file_name(name.strip_suffix(".locking").unwrap());
    }
    let guard = guard_path(&base);
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let lock = match options.open(&guard) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return remove_if_abandoned(path),
        Err(_) => return false,
    };
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return false;
        }
    }
    let removed = fs::remove_file(path).is_ok();
    drop(lock);
    // The data and its staging name share a guard. Do not remove the guard
    // while either still exists: another cleanup may be examining it.
    let mut staging = base.as_os_str().to_os_string();
    staging.push(".locking");
    if !base.exists() && !Path::new(&staging).exists() {
        let _ = fs::remove_file(guard);
    }
    removed
}

/// Creates a temporary download, locked against removal by any other process for as long as it is open.
#[cfg(unix)]
fn create_locked(path: &Path) -> std::io::Result<File> {
    use std::os::unix::io::AsRawFd;
    // Created and locked under a name no cleanup looks at, then renamed to its own: a cleanup can never find it
    // unlocked. The descriptor, and its lock, survive the rename.
    let mut staging = path.file_name().unwrap_or_default().to_os_string();
    staging.push(".locking");
    let staging = path.with_file_name(staging);
    let file = fs::OpenOptions::new().write(true).create_new(true).open(&staging)?;
    // SAFETY: flock on a file descriptor this function owns; the lock is released when the file is closed.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let e = std::io::Error::last_os_error();
        let _ = fs::remove_file(&staging);
        return Err(e);
    }
    if let Err(e) = fs::rename(&staging, path) {
        let _ = fs::remove_file(&staging);
        return Err(e);
    }
    Ok(file)
}

/// Creates a temporary download, locked against removal by any other process for as long as it is open.
#[cfg(not(unix))]
fn create_locked(path: &Path) -> std::io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ only: without FILE_SHARE_DELETE no other process can delete or rename it while it is open.
        options.share_mode(0x0000_0001);
    }
    options.open(path)
}

/// Removes `path` if no live process is writing it: on Unix when its writer's lock can be taken, on Windows when it
/// can be deleted (its writer holds it open without delete sharing).
fn remove_if_abandoned(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        let Ok(file) = File::open(path) else {
            return false;
        };
        // SAFETY: as above, on a descriptor owned here.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return false;
        }
        fs::remove_file(path).is_ok()
    }
    #[cfg(not(unix))]
    {
        fs::remove_file(path).is_ok()
    }
}

/// Removes a temporary download when it goes out of scope, whatever the reason.
struct Partial(PathBuf);

impl Drop for Partial {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// The per-user cache of downloaded model files.
#[derive(Debug, Clone)]
pub struct Cache {
    root: PathBuf,
}

impl Cache {
    pub fn new(root: PathBuf) -> Self {
        Cache { root }
    }

    /// `GGTTS_CACHE_DIR`, else the platform's per-user cache: `$XDG_CACHE_HOME/ggtts` or `~/.cache/ggtts` on Linux,
    /// `~/Library/Caches/ggtts` on macOS, `%LOCALAPPDATA%\ggtts\cache` on Windows.
    pub fn default_root() -> Result<PathBuf, String> {
        let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        if let Some(root) = var(CACHE_ENV) {
            return Ok(root);
        }
        if cfg!(windows) {
            return var("LOCALAPPDATA")
                .map(|d| d.join("ggtts").join("cache"))
                .ok_or_else(|| format!("no cache directory: set {CACHE_ENV} or LOCALAPPDATA"));
        }
        if cfg!(target_os = "macos") {
            return var("HOME")
                .map(|h| h.join("Library").join("Caches").join("ggtts"))
                .ok_or_else(|| format!("no cache directory: set {CACHE_ENV} or HOME"));
        }
        // The XDG base directory rule: a relative XDG_CACHE_HOME is ignored.
        if let Some(xdg) = var("XDG_CACHE_HOME").filter(|p| p.is_absolute()) {
            return Ok(xdg.join("ggtts"));
        }
        var("HOME")
            .map(|h| h.join(".cache").join("ggtts"))
            .ok_or_else(|| format!("no cache directory: set {CACHE_ENV}, XDG_CACHE_HOME or HOME"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where `pinned` lives in the cache, present or not.
    pub fn path_for(&self, pinned: &Pinned) -> PathBuf {
        self.root.join("models").join(pinned.sha256).join(pinned.file_name)
    }

    fn sidecar(path: &Path) -> PathBuf {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".verified");
        path.with_file_name(name)
    }

    fn sidecar_matches(path: &Path, meta: &fs::Metadata, pinned: &Pinned) -> bool {
        let Ok(text) = fs::read_to_string(Self::sidecar(path)) else {
            return false;
        };
        let Ok(record) = serde_json::from_str::<serde_json::Value>(&text) else {
            return false;
        };
        record["sha256"] == pinned.sha256
            && record["size"] == pinned.size
            && meta.len() == pinned.size
            && mtime_ns(meta).is_some_and(|m| record["mtime_ns"].as_str() == Some(m.to_string().as_str()))
    }

    fn write_sidecar(path: &Path, pinned: &Pinned) -> Result<(), String> {
        let meta = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let Some(mtime) = mtime_ns(&meta) else {
            // No modification time on this filesystem: no sidecar, so every run hashes the file again.
            return Ok(());
        };
        let record = serde_json::json!({
            "format": "ggtts-cache-entry/1", "file": pinned.file_name, "sha256": pinned.sha256,
            "size": meta.len(), "mtime_ns": mtime.to_string(),
        });
        let sidecar = Self::sidecar(path);
        let tmp = sidecar.with_extension(format!("verified.tmp-{}", unique_suffix()));
        fs::write(&tmp, format!("{record}\n")).map_err(|e| format!("{}: {e}", tmp.display()))?;
        fs::rename(&tmp, &sidecar).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("{}: {e}", sidecar.display())
        })
    }

    /// Whether `pinned` is in the cache and matches the table. A file that does not match is removed, so it is
    /// downloaded again.
    pub fn check(&self, pinned: &Pinned, say: &mut dyn FnMut(&str)) -> Result<bool, String> {
        let path = self.path_for(pinned);
        let meta = match fs::metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        if Self::sidecar_matches(&path, &meta, pinned) {
            return Ok(true);
        }
        say(&format!(
            "verifying {} ({}): no record of an earlier check matches it",
            path.display(),
            human(meta.len())
        ));
        let (size, hash) = hash_file(&path)?;
        if size == pinned.size && hash == pinned.sha256 {
            Self::write_sidecar(&path, pinned)?;
            return Ok(true);
        }
        say(&format!(
            "{}: {size} bytes with sha256 {hash}, expected {} bytes with sha256 {}; removing it",
            path.display(),
            pinned.size,
            pinned.sha256
        ));
        let _ = fs::remove_file(Self::sidecar(&path));
        fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(false)
    }

    /// Removes the temporary downloads of `pinned` whose writer has exited (see `create_locked`); returns how many.
    /// A live download is never touched, however old.
    pub fn remove_abandoned_partials(&self, pinned: &Pinned) -> usize {
        let path = self.path_for(pinned);
        let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
            return 0;
        };
        let prefix = format!("{}.partial-", name.to_string_lossy());
        let Ok(entries) = fs::read_dir(dir) else {
            return 0;
        };
        entries
            .flatten()
            .filter(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                name.starts_with(&prefix) && !name.ends_with(".guard")
            })
            .filter(|e| remove_guarded_partial(&e.path()))
            .count()
    }

    /// Downloads `pinned` into the cache, verifies it and moves it into place.
    pub fn download(&self, pinned: &Pinned, fetch: &dyn Fetch, say: &mut dyn FnMut(&str)) -> Result<PathBuf, String> {
        let path = self.path_for(pinned);
        let dir = path.parent().expect("a cache path has a directory");
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        self.remove_abandoned_partials(pinned);
        let tmp = dir.join(format!("{}.partial-{}", pinned.file_name, unique_suffix()));
        let _guard = DownloadGuard::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let partial = Partial(tmp.clone());
        let mut out = Some(create_locked(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?);
        let name = pinned.file_name;
        let mut body = fetch
            .open(pinned.url)
            .map_err(|e| format!("{name}: downloading {} failed: {e}", pinned.url))?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        let mut n = 0u64;
        let started = std::time::Instant::now();
        let mut last_report = started;
        loop {
            let read = body.read(&mut buf).map_err(|e| {
                format!(
                    "{name}: download interrupted after {n} of {} bytes from {}: {e}; the partial file was removed",
                    pinned.size, pinned.url
                )
            })?;
            if read == 0 {
                break;
            }
            n += read as u64;
            if n > pinned.size {
                return Err(format!(
                    "{name}: {} sent more than the pinned {} bytes; the partial file was removed",
                    pinned.url, pinned.size
                ));
            }
            hasher.update(&buf[..read]);
            out.as_mut()
                .expect("open until the rename")
                .write_all(&buf[..read])
                .map_err(|e| format!("{}: {e}", tmp.display()))?;
            if last_report.elapsed() >= PROGRESS_EVERY {
                last_report = std::time::Instant::now();
                let seconds = started.elapsed().as_secs_f64().max(1e-3);
                say(&format!(
                    "{name}: {:.0} of {:.0} MB ({}%), {:.1} MB/s",
                    n as f64 / 1e6,
                    pinned.size as f64 / 1e6,
                    n * 100 / pinned.size.max(1),
                    n as f64 / 1e6 / seconds
                ));
            }
        }
        if n != pinned.size {
            return Err(format!(
                "{name}: download interrupted after {n} of {} bytes from {}; the partial file was removed",
                pinned.size, pinned.url
            ));
        }
        if fetch.cancelled() {
            return Err(format!("{name}: download cancelled; the partial file was removed"));
        }
        out.as_ref()
            .expect("open until the rename")
            .sync_all()
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        let got = format!("{:x}", hasher.finalize());
        if got != pinned.sha256 {
            return Err(format!(
                "{name}: sha256 mismatch: expected {}, got {got}; the download from {} was refused and removed",
                pinned.sha256, pinned.url
            ));
        }
        // On Windows a file open without delete sharing cannot be renamed, even by its own process, so it is closed
        // first; on Unix it stays open, and locked, through the rename.
        if cfg!(windows) {
            out = None;
        }
        if fetch.cancelled() {
            return Err(format!("{name}: download cancelled; the partial file was removed"));
        }
        let renamed = fs::rename(&tmp, &path);
        drop(out);
        if let Err(e) = renamed {
            // Another process may have put a verified copy there first (on Windows a file in use cannot be replaced).
            if !self.check(pinned, say)? {
                return Err(format!("{}: {e}", path.display()));
            }
        }
        drop(partial);
        Self::write_sidecar(&path, pinned)?;
        say(&format!(
            "{name}: verified sha256 {}, stored at {}",
            pinned.sha256,
            path.display()
        ));
        Ok(path)
    }
}

// ── files named by URL ──

/// The most a file named by URL may hold. A steering preset is a few kilobytes to a few megabytes; this stops a wrong
/// URL from filling the disk.
pub const URL_FILE_MAX: u64 = 256 << 20;

/// A file named by an `https://` URL, or by the Hugging Face Hub shorthand `hf://<owner>/<repo>[@<revision>]/<path>`
/// (the Hub's `resolve` URL, at `main` unless a revision is given), with an optional pin: `...#sha256=<64 hex>`. A
/// revision is one path segment (a commit, a tag, or a branch with no `/`): the shorthand is split at the first two
/// slashes, so a revision such as `refs/pr/3` needs the full `https://` URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlSpec {
    /// The URL without the pin.
    pub url: String,
    /// The pinned sha256, lower-case hex.
    pub sha256: Option<String>,
}

impl UrlSpec {
    /// `Some` when `text` names a URL: `https://...` or `hf://owner/repo[@revision]/path`, optionally ending in
    /// `#sha256=<64 hex>`. `http://` is refused, as every download here is HTTPS; any other text is `None` (a path).
    pub fn parse(text: &str) -> Option<Result<UrlSpec, String>> {
        let lower = text.to_ascii_lowercase();
        if lower.starts_with("hf://") {
            return Some(Self::hub(text));
        }
        if lower.starts_with("http://") {
            return Some(Err(format!("{text}: only https:// URLs are downloaded")));
        }
        if !lower.starts_with("https://") {
            return None;
        }
        let (url, fragment) = match text.split_once('#') {
            Some((u, f)) => (u, Some(f)),
            None => (text, None),
        };
        let sha256 = match fragment {
            None => None,
            Some(f) => {
                let hex = f.strip_prefix("sha256=").unwrap_or("");
                if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Some(Err(format!("{text}: a pin is #sha256= and 64 hex digits, not #{f}")));
                }
                Some(hex.to_ascii_lowercase())
            }
        };
        Some(Ok(UrlSpec {
            url: url.to_string(),
            sha256,
        }))
    }

    /// `hf://owner/repo[@revision]/path[#sha256=...]` as the Hub's `resolve` URL.
    fn hub(text: &str) -> Result<UrlSpec, String> {
        let (body, fragment) = match text[5..].split_once('#') {
            Some((b, f)) => (b, Some(f)),
            None => (&text[5..], None),
        };
        let mut parts = body.splitn(3, '/');
        let (owner, repo, path) = match (parts.next(), parts.next(), parts.next()) {
            (Some(o), Some(r), Some(p)) if !o.is_empty() && !r.is_empty() && !p.is_empty() => (o, r, p),
            _ => return Err(format!("{text}: a hub file is hf://<owner>/<repo>[@<revision>]/<path>")),
        };
        let (repo, revision) = repo.split_once('@').unwrap_or((repo, "main"));
        if repo.is_empty() || revision.is_empty() {
            return Err(format!("{text}: a hub file is hf://<owner>/<repo>[@<revision>]/<path>"));
        }
        let url = format!("https://huggingface.co/{owner}/{repo}/resolve/{revision}/{path}");
        let full = match fragment {
            Some(f) => format!("{url}#{f}"),
            None => url,
        };
        match Self::parse(&full) {
            Some(r) => r,
            None => unreachable!("an https:// URL parses"),
        }
    }

    /// The file name the URL ends in, or `file` when it ends in none.
    fn file_name(&self) -> String {
        let path = self.url.split(['?', '#']).next().unwrap_or("");
        let name = path.rsplit('/').next().unwrap_or("");
        if name.is_empty() || name.contains(['\\', ':']) || name == "." || name == ".." {
            "file".to_string()
        } else {
            name.to_string()
        }
    }
}

/// A file a URL named, in the cache: where it is and its sha256.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlFile {
    pub path: PathBuf,
    pub sha256: String,
    /// Whether this call downloaded it (false: it was already in the cache).
    pub downloaded: bool,
}

impl Cache {
    /// Where a URL's file lives in the cache, present or not: `urls/<sha256 of the URL>/<file name>`, so one URL is
    /// one entry, whatever it serves.
    pub fn path_for_url(&self, spec: &UrlSpec) -> PathBuf {
        let key = format!("{:x}", Sha256::digest(spec.url.as_bytes()));
        self.root.join("urls").join(key).join(spec.file_name())
    }

    /// The sha256 of a cached URL file. With a sidecar that names this URL: its recorded sha256 when the size and
    /// modification time are the ones recorded, and otherwise the file is hashed again and must still be that
    /// sha256 (a cached copy that changed since it was downloaded is refused, never served as the URL's). With no
    /// sidecar for this URL, the file is hashed and the result recorded.
    fn url_entry(&self, spec: &UrlSpec, path: &Path) -> Result<Option<String>, String> {
        let meta = match fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let record = fs::read_to_string(Self::sidecar(path))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .filter(|r| r["url"] == spec.url.as_str());
        let Some(record) = record else {
            let (_, sha) = hash_file(path)?;
            Self::write_url_sidecar(path, spec, &sha)?;
            return Ok(Some(sha));
        };
        let recorded = record["sha256"].as_str().unwrap_or("").to_string();
        let unchanged = record["size"] == meta.len()
            && mtime_ns(&meta).is_some_and(|m| record["mtime_ns"].as_str() == Some(m.to_string().as_str()));
        if unchanged {
            return Ok(Some(recorded));
        }
        let (_, sha) = hash_file(path)?;
        if sha != recorded {
            return Err(format!(
                "{}: the cached copy at {} changed since it was downloaded (sha256 {sha}, recorded {recorded}); \
                 delete it to download again",
                spec.url,
                path.display()
            ));
        }
        Self::write_url_sidecar(path, spec, &sha)?;
        Ok(Some(sha))
    }

    fn write_url_sidecar(path: &Path, spec: &UrlSpec, sha256: &str) -> Result<(), String> {
        let meta = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let Some(mtime) = mtime_ns(&meta) else {
            return Ok(());
        };
        let record = serde_json::json!({
            "format": "ggtts-cache-url/1", "url": spec.url, "sha256": sha256,
            "size": meta.len(), "mtime_ns": mtime.to_string(),
        });
        let sidecar = Self::sidecar(path);
        let tmp = sidecar.with_extension(format!("verified.tmp-{}", unique_suffix()));
        fs::write(&tmp, format!("{record}\n")).map_err(|e| format!("{}: {e}", tmp.display()))?;
        fs::rename(&tmp, &sidecar).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("{}: {e}", sidecar.display())
        })
    }

    /// The file `spec` names, from the cache, downloading it first when it is not there (never when `offline`: then
    /// a missing file is an error naming the URL and where it would be). A URL is downloaded once and the cached file
    /// reused; a pin refuses a file whose sha256 differs, cached or downloaded, and a downloaded file that differs
    /// is removed. `say` gets what is downloaded and the sha256 either way.
    pub fn fetch_url(
        &self,
        spec: &UrlSpec,
        offline: bool,
        fetch: &dyn Fetch,
        say: &mut dyn FnMut(&str),
    ) -> Result<UrlFile, String> {
        let path = self.path_for_url(spec);
        let pinned = |sha: &str| match &spec.sha256 {
            Some(want) if want != sha => Err(format!("{}: sha256 {sha}, not the pinned {want}", spec.url)),
            _ => Ok(()),
        };
        if let Some(sha) = self.url_entry(spec, &path)? {
            pinned(&sha).map_err(|e| {
                format!(
                    "{e} (the cached copy at {}; delete it to download again)",
                    path.display()
                )
            })?;
            say(&format!("{}: sha256 {sha}, cached at {}", spec.url, path.display()));
            return Ok(UrlFile {
                path,
                sha256: sha,
                downloaded: false,
            });
        }
        if offline {
            return Err(format!(
                "{} is not in the cache ({}) and offline mode does not download it",
                spec.url,
                path.display()
            ));
        }
        let dir = path.parent().expect("a cache path has a directory");
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = spec.file_name();
        let tmp = dir.join(format!("{name}.partial-{}", unique_suffix()));
        let _guard = DownloadGuard::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let partial = Partial(tmp.clone());
        let mut out = Some(create_locked(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?);
        say(&format!("downloading {} into {}", spec.url, path.display()));
        let mut body = fetch
            .open(&spec.url)
            .map_err(|e| format!("downloading {} failed: {e}", spec.url))?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut n = 0u64;
        loop {
            let read = body
                .read(&mut buf)
                .map_err(|e| format!("{}: download interrupted after {n} bytes: {e}", spec.url))?;
            if read == 0 {
                break;
            }
            n += read as u64;
            if n > URL_FILE_MAX {
                return Err(format!(
                    "{}: more than {} bytes; refused",
                    spec.url,
                    human(URL_FILE_MAX)
                ));
            }
            hasher.update(&buf[..read]);
            out.as_mut()
                .expect("open until the rename")
                .write_all(&buf[..read])
                .map_err(|e| format!("{}: {e}", tmp.display()))?;
        }
        out.as_ref()
            .expect("open until the rename")
            .sync_all()
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        let sha = format!("{:x}", hasher.finalize());
        pinned(&sha).map_err(|e| format!("{e}; the download was refused and removed"))?;
        if cfg!(windows) {
            out = None;
        }
        let renamed = fs::rename(&tmp, &path);
        drop(out);
        let sha = match renamed {
            Ok(()) => {
                Self::write_url_sidecar(&path, spec, &sha)?;
                sha
            }
            // Another process may have put its copy there first (on Windows a file in use cannot be replaced).
            Err(e) => match self.url_entry(spec, &path)? {
                Some(theirs) => {
                    pinned(&theirs)?;
                    theirs
                }
                None => return Err(format!("{}: {e}", path.display())),
            },
        };
        drop(partial);
        say(&format!(
            "{}: {}, sha256 {sha}, stored at {}",
            spec.url,
            human(n),
            path.display()
        ));
        Ok(UrlFile {
            path,
            sha256: sha,
            downloaded: true,
        })
    }
}

/// The files a render uses: `given[i]` when it is a path, else `defaults.files[i]` from the cache, downloading what
/// is missing first. `given` is in the order of `defaults.files`. Offline, a missing file is an error naming it and
/// its URL, and the older release that can be loaded now, if the cache has one ([`Release::updates`]). `say` receives
/// what is about to be downloaded, from where, how much and where it goes, before it starts.
pub fn resolve(
    defaults: &Defaults,
    given: &[Option<PathBuf>],
    cache: &Cache,
    offline: bool,
    fetch: &dyn Fetch,
    say: &mut dyn FnMut(&str),
) -> Result<Vec<ModelFile>, String> {
    if given.len() != defaults.files.len() {
        return Err(format!(
            "{}: {} paths for {} default files",
            defaults.engine,
            given.len(),
            defaults.files.len()
        ));
    }
    let mut missing = Vec::new();
    for (pinned, path) in defaults.files.iter().zip(given) {
        if path.is_some() {
            continue;
        }
        cache.remove_abandoned_partials(pinned);
        if !cache.check(pinned, say)? {
            missing.push(pinned);
        }
    }
    if !missing.is_empty() {
        if offline {
            let list: Vec<String> = missing
                .iter()
                .map(|p| {
                    format!(
                        "{} {} is not in the cache ({}) and offline mode does not download it from {}",
                        p.role,
                        p.file_name,
                        cache.path_for(p).display(),
                        p.url
                    )
                })
                .collect();
            let refusal = list.join("; ");
            return Err(match older_in_cache(defaults, given, cache, say) {
                Some(older) => format!(
                    "{older} is in the cache and can be loaded now; {} needs a download: {refusal}",
                    defaults.name
                ),
                None => refusal,
            });
        }
        let total: u64 = missing.iter().map(|p| p.size).sum();
        say(&format!(
            "downloading {} file(s) of {}, {} in all, into {}",
            missing.len(),
            defaults.release,
            human(total),
            cache.root().display()
        ));
        for p in &missing {
            say(&format!(
                "  {} {}, {}, from {} to {}",
                p.role,
                p.file_name,
                human(p.size),
                p.url,
                cache.path_for(p).display()
            ));
        }
        for p in missing {
            cache.download(p, fetch, say)?;
        }
    }
    Ok(defaults
        .files
        .iter()
        .zip(given)
        .map(|(pinned, path)| match path {
            Some(path) => ModelFile::given(pinned.role, path.clone()),
            None => ModelFile {
                role: pinned.role.to_string(),
                path: cache.path_for(pinned),
                source: Source::Cache,
                sha256: Some(pinned.sha256.to_string()),
                url: Some(pinned.url.to_string()),
            },
        })
        .collect())
}

/// The name of the release `release` updates, when every file of it that `given` does not replace is in the cache, so
/// that a load by that name needs no download.
fn older_in_cache(
    release: &Release,
    given: &[Option<PathBuf>],
    cache: &Cache,
    say: &mut dyn FnMut(&str),
) -> Option<&'static str> {
    let older = named(release.updates?.from)?;
    let here = |(pinned, path): (&Pinned, &Option<PathBuf>)| path.is_some() || cache.check(pinned, say) == Ok(true);
    older.files.iter().zip(given).all(here).then_some(older.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #818: installing a Qwen3-TTS release with a codec fetches the codec's LiteRT export too, on an Android LiteRT
    /// build only, so the Android app's offline load has it.
    #[test]
    fn installing_a_release_fetches_the_litert_export_only_on_an_android_litert_build() {
        let roles =
            |r: &'static Release, android: bool| install_files(r, android).iter().map(|p| p.role).collect::<Vec<_>>();
        assert_eq!(
            roles(&QWEN3_TTS, false),
            ["talker", "codec"],
            "a desktop build fetches the release as published"
        );
        assert_eq!(roles(&QWEN3_TTS, true), ["talker", "codec", "codec_litert"]);
        assert_eq!(
            install_files(&QWEN3_TTS, true).last().unwrap().sha256,
            QWEN3_TTS_CODEC_LITERT.sha256
        );
        let optional: Vec<_> = install_files(&QWEN3_TTS, true)
            .into_iter()
            .filter(|f| is_optional_install(f))
            .collect();
        assert_eq!(optional.len(), 1, "only the export is optional");
        assert!(
            QWEN3_TTS.files.iter().all(|f| !is_optional_install(f)),
            "the release's own files are required"
        );
        for r in RELEASES {
            let with = install_files(r, true);
            let takes = r.codec_litert.is_some() && r.files.iter().any(|f| f.role == "codec");
            assert_eq!(with.len(), r.files.len() + usize::from(takes), "{}", r.name);
            assert_eq!(install_files(r, false).len(), r.files.len(), "{}", r.name);
        }
        assert_eq!(
            roles(&KITTEN_CANTONESE, true),
            roles(&KITTEN_CANTONESE, false),
            "not a Qwen3-TTS release"
        );
    }

    /// #818: the default codec's LiteRT export is taken only on an Android build with LiteRT, for Qwen3-TTS, when no
    /// LiteRT file is given, the codec runtime is unset or a GPU one, and the talker is not on CUDA. Each condition
    /// alone turns it off. (Whether the codec is the release's is `is_pinned`'s, tested in `tests/cache.rs`.)
    #[test]
    fn the_default_codec_brings_its_litert_export_only_where_it_can_decode_on_the_gpu() {
        let yes = codec_litert_default;
        let export = QWEN3_TTS.codec_litert;
        for runtime in [None, Some("auto"), Some("litert-gpu-fp16"), Some("litert-gpu")] {
            assert!(yes(export, false, runtime, false, true), "{runtime:?}");
        }
        assert!(!yes(export, false, None, false, false), "not an Android LiteRT build");
        assert!(
            !yes(KITTEN_CANTONESE.codec_litert, false, None, false, true),
            "a release whose codec has no export"
        );
        assert!(!yes(export, true, None, false, true), "a given LiteRT file");
        assert!(!yes(export, false, None, true, true), "a CUDA talker");
        for runtime in ["ggml", "litert-cpu"] {
            assert!(!yes(export, false, Some(runtime), false, true), "{runtime}");
        }
        // Which releases bring it is data: every Qwen3-TTS release, and no other.
        for r in RELEASES {
            assert_eq!(r.codec_litert.is_some(), r.engine == "qwen3-tts", "{}", r.name);
        }
        let p = QWEN3_TTS_CODEC_LITERT;
        assert_eq!((p.role, p.size, p.sha256.len()), ("codec_litert", 228_517_136, 64));
        assert!(
            p.url.starts_with("https://") && p.url.ends_with(p.file_name),
            "{}",
            p.url
        );
    }

    #[test]
    fn every_release_has_a_unique_name_that_is_no_file_name_and_every_default_is_a_release() {
        let mut names: Vec<&str> = RELEASES.iter().map(|r| r.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), RELEASES.len(), "two releases share a name");
        for r in RELEASES {
            assert!(looks_like_a_name(r.name), "{} reads as a file", r.name);
            assert_eq!(named(r.name).map(|n| n.name), Some(r.name));
            assert!(
                !r.files.is_empty() && r.size() > 0 && !r.licences().is_empty(),
                "{}",
                r.name
            );
        }
        for d in ALL {
            assert!(
                named(d.name).is_some(),
                "{}: a default that is not a named release",
                d.engine
            );
            assert!(is_default(d));
        }
        assert_eq!(defaults_for("qwen3-tts").map(|d| d.name), Some("hk-cantonese-1.7b"));
    }

    /// #1428: the plain names are v0.0.6, and v0.0.5 keeps its files under names of its own. Each talker by its file, size,
    /// hash and commit.
    #[test]
    fn the_plain_names_are_the_newest_release_and_the_one_before_it_keeps_a_name_of_its_own() {
        let talker = |r: &Release| *r.files.iter().find(|p| p.role == "talker").unwrap();
        let codec = |r: &Release| *r.files.iter().find(|p| p.role == "codec").unwrap();
        let (v006, v005) = (
            "17283d54d7b3f454f1f61c77d3d5c2a5ea966a08",
            "3fc8293176c9208354759510817cfccc161dabbb",
        );
        let default = defaults_for("qwen3-tts").unwrap();
        assert_eq!(default.name, "hk-cantonese-1.7b");
        for (name, file_name, size, sha256, commit) in [
            (
                "hk-cantonese-1.7b",
                "qwen-talker-hk-cantonese-cc0-v0.0.6-q4_0.gguf",
                1_298_869_504,
                "132d0566167ce5b2a9ac8244e41d86417010f2b078645e8b9499a25abbd6b011",
                v006,
            ),
            (
                "hk-cantonese-1.7b-q8",
                "qwen-talker-hk-cantonese-cc0-v0.0.6-q8_0.gguf",
                2_042_834_176,
                "4f79ab9abdc9a1b89a117c98c6331ca274420b1ed1c03a08117c1504777f8407",
                v006,
            ),
            (
                "hk-cantonese-1.7b-v0.0.5",
                "qwen-talker-hk-cantonese-cc0-v0.0.5-q4_0.gguf",
                1_298_869_472,
                "90ab4088135cd5337aaffee4addcde5437b33bcdc3d542cda225d4908c4b762f",
                v005,
            ),
            (
                "hk-cantonese-1.7b-v0.0.5-q8",
                "qwen-talker-hk-cantonese-cc0-v0.0.5-q8_0.gguf",
                2_042_834_144,
                "4eb27e5a3434d15ca818814b8e4f0f1941716654afb8543866732b62f9227041",
                "e6a823291c0189031086865033d0f5e4ad02a8ac",
            ),
        ] {
            let r = named(name).unwrap_or_else(|| panic!("{name} is not in the catalogue"));
            let pin = talker(r);
            assert_eq!(
                (pin.file_name, pin.size, pin.sha256),
                (file_name, size, sha256),
                "{name}"
            );
            assert!(pin.url.contains(&format!("/resolve/{commit}/")), "{}", pin.url);
            assert!(pin.url.ends_with(pin.file_name), "{}", pin.url);
            // One codec for all of them, by one pin, and one LiteRT export of it.
            let shared = codec(r);
            assert_eq!(shared, codec(default), "{name}");
            assert_eq!(
                (shared.url, shared.size, shared.sha256),
                (
                    "https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-GGUF/resolve/3fc8293176c9208354759510817cfccc161dabbb/qwen-tokenizer-12hz-q8_0.gguf",
                    291_150_624,
                    "7771c653aea5d26cdbf461cf00279b78e6c97af5f313da3a8cb3d2b61b837824"
                ),
                "{name}"
            );
            assert_eq!(r.codec_litert, default.codec_litert, "{name}");
            assert_eq!(
                (r.speakers, r.default_speaker),
                (default.speakers, default.default_speaker),
                "{name}"
            );
            assert_eq!(is_default(r), name == "hk-cantonese-1.7b");
        }
    }

    #[test]
    fn select_takes_a_name_a_path_or_nothing_and_refuses_the_rest_by_name() {
        let p = |s: &str| PathBuf::from(s);
        let name = |engine: &str, model: &str| select(engine, Some(&p(model))).map(|r| r.map(|r| r.name));
        assert!(matches!(select("auto", None), Ok(None)));
        for engine in ["auto", "qwen3-tts"] {
            let r = select(engine, Some(&p("hk-cantonese-1.7b"))).unwrap().unwrap();
            assert_eq!(r.name, "hk-cantonese-1.7b");
            let compact = select(engine, Some(&p("hk-cantonese-0.6b"))).unwrap().unwrap();
            assert_eq!(compact.name, "hk-cantonese-0.6b");
            assert_eq!(compact.default_speaker, Some("hk_voice_343"));
        }
        let other = select("kitten-tts-2", Some(&p("hk-cantonese-1.7b"))).unwrap_err();
        assert!(
            other.contains("is a qwen3-tts release") && other.contains("kitten-tts-2"),
            "{other}"
        );
        // Paths, existing or not, are paths: a separator, a .gguf or .json ending, or a drive.
        for path in [
            "./hk-cantonese-1.7b",
            "talker.gguf",
            "TALKER.GGUF",
            "voice.json",
            "C:x",
            "/no/such/m",
        ] {
            assert_eq!(name("auto", path), Ok(None), "{path}");
        }
        let unknown = select("auto", Some(&p("hk-cantonese-9b"))).unwrap_err();
        assert!(
            unknown.contains("hk-cantonese-9b") && unknown.contains(&known_names()),
            "{unknown}"
        );
        // An existing file with a name-like name is that file: the test runs in the crate's directory.
        assert!(Path::new("Cargo.toml").is_file());
        assert_eq!(name("auto", "Cargo.toml"), Ok(None));
    }

    #[test]
    fn the_listing_names_each_release_its_size_licence_cache_state_and_the_default() {
        let root = std::env::temp_dir().join(format!("ggtts-listing-{}", unique_suffix()));
        let lines = listing(&Cache::new(root.clone())).unwrap();
        assert_eq!(lines.len(), RELEASES.len());
        let first: Vec<&str> = lines[0].split('\t').collect();
        assert_eq!(
            first,
            [
                "hk-cantonese-1.7b",
                "qwen3-tts",
                "1.59 GB (1590020128 bytes)",
                "Apache-2.0",
                "not cached",
                "default"
            ]
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cantonese_releases_share_the_same_cached_codec() {
        let cache = Cache::new(PathBuf::from("unused-cache"));
        let large_codec = &QWEN3_TTS.files[1];
        for other in [&QWEN3_TTS_Q8, &QWEN3_TTS_V005, &QWEN3_TTS_V005_Q8, &QWEN3_TTS_06] {
            let codec = &other.files[1];
            assert_eq!(large_codec.size, codec.size, "{}", other.name);
            assert_eq!(large_codec.sha256, codec.sha256, "{}", other.name);
            assert_eq!(cache.path_for(large_codec), cache.path_for(codec), "{}", other.name);
        }
    }

    #[test]
    fn every_pinned_file_is_at_a_fixed_commit_with_a_full_hash() {
        for defaults in RELEASES {
            assert!(!defaults.files.is_empty(), "{}", defaults.engine);
            for p in defaults.files {
                let revision = p.url.split("/resolve/").nth(1).and_then(|r| r.split('/').next());
                let revision = revision.unwrap_or_else(|| panic!("{}: no revision in {}", p.file_name, p.url));
                assert!(
                    revision.len() == 40 && revision.bytes().all(|b| b.is_ascii_hexdigit()),
                    "{}: {revision} is not a commit",
                    p.file_name
                );
                assert!(p.url.starts_with("https://"), "{}", p.url);
                assert!(p.url.ends_with(&format!("/{}", p.file_name)), "{}", p.url);
                assert!(
                    p.sha256.len() == 64 && p.sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
                    "{}",
                    p.file_name
                );
                assert!(p.size > 0 && !p.licence.is_empty() && !p.role.is_empty());
            }
            if let Some(speaker) = defaults.default_speaker {
                assert!(defaults.speakers.contains(&speaker), "{}", defaults.engine);
            }
        }
        assert_eq!(defaults_for("qwen3-tts").map(|d| d.files.len()), Some(2));
        assert!(defaults_for("kitten-tts-2").is_none());
    }

    /// Subprocess participant: hold the guard while both the pre-lock staging
    /// name and a closed data file exist, simulating both vulnerable windows.
    #[test]
    fn guarded_partial_child() {
        let Ok(root) = std::env::var("GGTTS_TEST_GUARD_ROOT") else {
            return;
        };
        let root = PathBuf::from(root);
        let partial = root.join("model.gguf.partial-child");
        let _guard = DownloadGuard::create(&partial).unwrap();
        fs::write(root.join("model.gguf.partial-child.locking"), b"staging").unwrap();
        fs::write(&partial, b"closed but publishing").unwrap();
        fs::write(root.join("ready"), b"1").unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !root.join("release").exists() {
            assert!(std::time::Instant::now() < deadline, "parent did not release child");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn cleanup_cannot_remove_live_staging_or_closed_partial_in_another_process() {
        let root = std::env::temp_dir().join(format!("ggtts-guard-{}", unique_suffix()));
        let cache = Cache::new(root.clone());
        let pinned = Pinned {
            role: "test",
            file_name: "model.gguf",
            url: "unused",
            size: 1,
            sha256: "test-hash",
            licence: "test",
        };
        let dir = cache.path_for(&pinned).parent().unwrap().to_path_buf();
        fs::create_dir_all(&dir).unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::guarded_partial_child", "--nocapture"])
            .env("GGTTS_TEST_GUARD_ROOT", &dir)
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while !dir.join("ready").exists() {
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("child did not acquire its guard");
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let partial = dir.join("model.gguf.partial-child");
        let stage = dir.join("model.gguf.partial-child.locking");
        let removed = cache.remove_abandoned_partials(&pinned);
        fs::write(dir.join("release"), b"1").unwrap();
        assert!(child.wait().unwrap().success());
        assert!(removed == 0, "cleanup removed a live writer's file");
        assert!(stage.exists() && partial.exists());
        assert_eq!(cache.remove_abandoned_partials(&pinned), 2);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn human_sizes() {
        assert_eq!(human(512), "512 bytes");
        assert_eq!(human(291_150_624), "291.15 MB (291150624 bytes)");
        assert_eq!(human(2_042_834_144), "2.04 GB (2042834144 bytes)");
    }
}
