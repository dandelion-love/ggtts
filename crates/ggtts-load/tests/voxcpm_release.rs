//! VoxCPM through `binding::open` when the caller passes a model cache, as the Kotlin and Python bindings always do.
//! VoxCPM's releases are one file, with no codec file beside the model: a load by path opens that file, and a load by
//! release name, or naming nothing, resolves the release's one file. On tiny synthetic models.

#[path = "../../ggtts-voxcpm/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};

use ggtts_load::binding::{self, Device, FileChecks, Models, Wording};
use ggtts_load::Tuning;
use ggtts_models::{Cache, Fetch, Pinned, Release};
use ggtts_voxcpm::layout::Version;

const WORDING: Wording = Wording {
    choose_speaker: "",
    device_setting: "device",
    cpu_only: |engine, _| format!("the {engine} engine runs on the CPU only"),
    no_engines_for_defaults: "",
    offline_hint: "",
    file_checks: FileChecks::InTurn,
};

/// Serves one file's bytes for any URL, as a download would.
struct Serves(PathBuf);

impl Fetch for Serves {
    fn open(&self, _: &str) -> Result<Box<dyn std::io::Read>, String> {
        Ok(Box::new(std::fs::File::open(&self.0).map_err(|e| e.to_string())?))
    }
}

/// No network: every download fails.
struct Nothing;

impl Fetch for Nothing {
    fn open(&self, url: &str) -> Result<Box<dyn std::io::Read>, String> {
        Err(format!("no network in this test: {url}"))
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ggtts-load-voxcpm-release-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn open(model: Option<&Path>, cache: &Path, offline: bool, fetch: &dyn Fetch) -> Result<binding::Opened, String> {
    open_with(model, None, cache, offline, fetch)
}

fn open_with(
    model: Option<&Path>,
    decoder: Option<&Path>,
    cache: &Path,
    offline: bool,
    fetch: &dyn Fetch,
) -> Result<binding::Opened, String> {
    let root = cache.to_path_buf();
    binding::open(
        binding::Request {
            engine: "voxcpm",
            model: model.map(Path::to_path_buf),
            codec: decoder.map(Path::to_path_buf),
            voice: None,
            speaker: None,
            instruction: None,
            device: Device::Cpu,
            threads: 1,
            models: Some(Models {
                cache: &|| Ok(Cache::new(root.clone())),
                offline,
                fetch,
            }),
            tuning: Tuning {
                flow_steps: Some(2),
                max_frames: Some(8),
                ..Tuning::default()
            },
        },
        &WORDING,
        &mut |_| {},
    )
    .map_err(|fail| fail.1)
}

#[test]
fn a_model_given_by_path_opens_with_a_cache_passed() {
    let cache = scratch("by-path");
    let model = common::roomy(Version::Two);
    let opened = open(Some(&model), &cache, true, &Nothing).unwrap();
    assert!(
        opened.held.engine().capabilities().reference.is_some(),
        "VoxCPM takes a clip"
    );
    // The one file given is the one file used: nothing is looked up, and nothing lands in the cache.
    let used: Vec<_> = opened
        .files
        .iter()
        .map(|f| (f.role.to_string(), f.path.clone()))
        .collect();
    assert_eq!(used, vec![("model".to_string(), model)]);
    assert!(std::fs::read_dir(&cache).unwrap().next().is_none());
}

#[test]
fn a_decoder_file_given_beside_the_model_is_used_with_a_cache_passed() {
    let cache = scratch("decoder-file");
    let model = common::roomy(Version::Two);
    let decoder = common::another_decoder_alone(Version::Two);
    let opened = open_with(Some(&model), Some(&decoder), &cache, true, &Nothing).unwrap();
    let used: Vec<_> = opened
        .files
        .iter()
        .map(|f| (f.role.to_string(), f.path.clone()))
        .collect();
    assert_eq!(
        used,
        vec![("model".to_string(), model.clone()), ("vae".to_string(), decoder)]
    );
    // A decoder of the other version is refused here as it is without a cache.
    let other = common::roomy(Version::One);
    let refused = open_with(Some(&model), Some(&other), &cache, true, &Nothing)
        .err()
        .expect("a decoder of another version");
    assert!(refused.contains("version"), "{refused}");
}

#[test]
fn a_release_of_one_file_resolves_to_that_file() {
    let cache = scratch("one-file");
    let model = common::roomy(Version::Two);
    let release: &'static Release = Box::leak(Box::new(Release {
        name: "tiny-voxcpm",
        title: "Tiny VoxCPM",
        description: "Test fixture",
        requires_voice: false,
        engine: "voxcpm",
        release: "a test release",
        files: Box::leak(Box::new([Pinned {
            role: "model",
            file_name: "tiny-voxcpm.gguf",
            url: "https://example.invalid/tiny-voxcpm.gguf",
            size: std::fs::metadata(&model).unwrap().len(),
            sha256: Box::leak(ggtts_models::sha256_file(&model).unwrap().into_boxed_str()),
            licence: "test",
        }])),
        speakers: &[],
        default_speaker: None,
        memory: None,
        codec_litert: None,
        languages: None,
        edition: None,
        updates: None,
    }));
    let root = cache.clone();
    let found = binding::resolve_defaults(
        release,
        None,
        None,
        &Models {
            cache: &|| Ok(Cache::new(root.clone())),
            offline: false,
            fetch: &Serves(model.clone()),
        },
        true,
        &WORDING,
        &mut |_| {},
    )
    .map_err(|fail| fail.1)
    .unwrap();
    // The file was fetched into the cache, and it stands for the codec too: a one-file engine reads only its model.
    assert!(found.model.starts_with(&cache), "{}", found.model.display());
    assert_eq!(found.codec, found.model);
    assert_eq!(found.files.len(), 1);
    assert_eq!(std::fs::read(&found.model).unwrap(), std::fs::read(&model).unwrap());
}

#[test]
fn a_release_named_or_defaulted_asks_for_its_one_file() {
    // The released files are not in this empty cache and nothing may be downloaded, so each load is refused. What it
    // is refused for is the release's one missing file, never the shape of the release.
    let cache = scratch("named");
    for (model, file) in [
        (Some("voxcpm2-2b-q4k"), "voxcpm2-q4_k.gguf"),
        (Some("voxcpm-1.5-0.8b-q4k"), "voxcpm1.5-q4_k.gguf"),
        (None, "voxcpm2-q4_k.gguf"),
    ] {
        let refused = open(model.map(Path::new), &cache, true, &Nothing)
            .err()
            .expect("nothing is cached");
        assert!(refused.contains(file), "{model:?}: {refused}");
        assert!(!refused.contains("not a model and a codec"), "{model:?}: {refused}");
    }
}
