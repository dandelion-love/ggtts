//! `resolve_steer`: a steering file named by URL is swapped for its cached copy, which the options then read as any
//! steering file; a path is left as it is; offline and a pin refuse as `render.steer`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use ggtts_core::options::Options;
use ggtts_models::{Cache, Fetch, Http};

struct Served(Vec<u8>, AtomicUsize);
impl Fetch for Served {
    fn open(&self, _url: &str) -> Result<Box<dyn Read>, String> {
        self.1.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(std::io::Cursor::new(self.0.clone())))
    }
}

const URL: &str = "https://huggingface.co/someone/presets/resolve/main/presets/calm.safetensors";

struct CaptureFetch {
    bytes: Vec<u8>,
    urls: Mutex<Vec<String>>,
}

struct OwnedTestDirectory(PathBuf);
impl Drop for OwnedTestDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl Fetch for CaptureFetch {
    fn open(&self, url: &str) -> Result<Box<dyn Read>, String> {
        self.urls.lock().unwrap().push(url.to_string());
        Ok(Box::new(std::io::Cursor::new(self.bytes.clone())))
    }
}

fn options(steer: &str, root: &Path, offline: bool) -> Options {
    let mut o = Options::default();
    o.render.steer = Some(PathBuf::from(steer));
    o.load.cache_dir = Some(root.to_path_buf());
    o.load.offline = offline;
    o
}

#[test]
fn published_preset_resolves_and_is_reusable_offline() {
    let root = std::env::temp_dir().join(format!("ggtts-published-preset-{}", std::process::id()));
    std::fs::create_dir(&root).expect("create isolated preset test directory");
    let vector = vec![0.25f32; 8];
    let fetch = CaptureFetch {
        bytes: ggtts_core::steer::write_safetensors(&[("talker.layer.21", &vector)]),
        urls: Mutex::new(Vec::new()),
    };
    let cache = || Ok(Cache::new(root.clone()));
    let preset = "hf://jmtl/hk-cantonese-cc0-qwen3-tts-emotion-steering@v0.1.1/presets/sad.safetensors";
    let mut first = options(preset, &root, false);
    ggtts_load::resolve_steer_with(&mut first, &cache, &fetch, &mut |_| {}).unwrap();
    first.read_steering().unwrap();
    assert!(first.render.steering.is_some());
    assert_eq!(&*fetch.urls.lock().unwrap(), &["https://huggingface.co/jmtl/hk-cantonese-cc0-qwen3-tts-emotion-steering/resolve/v0.1.1/presets/sad.safetensors"]);
    let mut offline = options(preset, &root, true);
    ggtts_load::resolve_steer_with(&mut offline, &cache, &fetch, &mut |_| {}).unwrap();
    offline.read_steering().unwrap();
    assert_eq!(fetch.urls.lock().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn prefetch_allows_later_offline_render_without_a_second_download() {
    let root = std::env::temp_dir().join(format!("ggtts-prefetch-{}", std::process::id()));
    std::fs::create_dir(&root).expect("create isolated prefetch test directory");
    let _cleanup = OwnedTestDirectory(root.clone());
    let vector = vec![0.25f32; 8];
    let fetch = Served(
        ggtts_core::steer::write_safetensors(&[("talker.layer.21", &vector)]),
        AtomicUsize::new(0),
    );
    let cache = || Ok(Cache::new(root.clone()));
    let preset = "hf://jmtl/hk-cantonese-cc0-qwen3-tts-emotion-steering@v0.1.1/presets/sad.safetensors";
    let path = ggtts_load::prefetch_steer_with(preset, false, &cache, &fetch, &mut |_| {}).unwrap();
    assert!(path.starts_with(&root));
    let mut offline = options(preset, &root, true);
    ggtts_load::resolve_steer_with(&mut offline, &cache, &fetch, &mut |_| {}).unwrap();
    offline.read_steering().unwrap();
    assert_eq!(fetch.1.load(Ordering::SeqCst), 1);
    let error = ggtts_load::prefetch_steer_with("local.safetensors", false, &cache, &fetch, &mut |_| {}).unwrap_err();
    assert_eq!(error.key, "render.steer");
    assert_eq!(fetch.1.load(Ordering::SeqCst), 1);
}

/// Run explicitly with `cargo test -p ggtts-load --test steer_url -- --ignored`.
#[test]
#[ignore = "downloads public Hugging Face presets"]
fn real_published_presets_download_and_reopen_offline() {
    let root = std::env::temp_dir().join(format!("ggtts-real-presets-{}", std::process::id()));
    std::fs::create_dir(&root).expect("create isolated preset test directory");
    let _cleanup = OwnedTestDirectory(root.clone());
    let cache = || Ok(Cache::new(root.clone()));
    let fetch = Http::default();
    for (name, hash) in [
        (
            "angry",
            "e3dbf5fb02262d2061e55eefb2ba8c0bc04b24ee3db1a496714cb2c2a370334b",
        ),
        (
            "fear",
            "42f864c52d0fe00573780d22263ab7ca653ba72692349be1575b779bf5762b74",
        ),
        (
            "sad",
            "6dd269f6f60195fe6b93313d2cd49e4d0d35ee8996a84a999e7bfb18fa7bc260",
        ),
    ] {
        let preset = format!(
            "hf://jmtl/hk-cantonese-cc0-qwen3-tts-emotion-steering@v0.1.1/presets/{name}.safetensors#sha256={hash}"
        );
        let mut online = options(&preset, &root, false);
        ggtts_load::resolve_steer_with(&mut online, &cache, &fetch, &mut |_| {}).unwrap();
        online.read_steering().unwrap();
        assert!(online.render.steering.is_some());
        let mut offline = options(&preset, &root, true);
        ggtts_load::resolve_steer_with(&mut offline, &cache, &fetch, &mut |_| {}).unwrap();
        offline.read_steering().unwrap();
        assert!(offline.render.steering.is_some());
    }
}

#[test]
fn a_url_resolves_to_its_cached_copy_and_reads_as_steering() {
    let root = std::env::temp_dir().join(format!("ggtts-steer-url-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let v = vec![0.25f32; 8];
    let bytes = ggtts_core::steer::write_safetensors(&[("talker.layer.0", &v)]);
    let served = Served(bytes.clone(), AtomicUsize::new(0));
    let cache = || Ok(Cache::new(root.clone()));
    for _ in 0..2 {
        let mut o = options(URL, &root, false);
        ggtts_load::resolve_steer_with(&mut o, &cache, &served, &mut |_| {}).unwrap();
        let path = o.render.steer.clone().unwrap();
        assert!(path.starts_with(&root), "{}", path.display());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        o.read_steering().unwrap();
        assert!(o.render.steering.is_some());
    }
    assert_eq!(served.1.load(Ordering::SeqCst), 1, "downloaded twice");
    // A path is left as it is (AC3), and nothing is fetched for it.
    let mut o = options("presets/calm.safetensors", &root, true);
    ggtts_load::resolve_steer_with(&mut o, &cache, &served, &mut |_| unreachable!()).unwrap();
    assert_eq!(o.render.steer, Some(PathBuf::from("presets/calm.safetensors")));
    // Offline, an uncached URL is refused as render.steer, naming it.
    let other = "https://huggingface.co/someone/presets/resolve/main/presets/angry.safetensors";
    let mut o = options(other, &root, true);
    let r = ggtts_load::resolve_steer_with(&mut o, &cache, &served, &mut |_| {}).unwrap_err();
    assert_eq!(r.key, "render.steer");
    assert!(r.message.contains(other), "{}", r.message);
    // A pin that differs is refused as render.steer.
    let mut o = options(&format!("{URL}#sha256={}", "1".repeat(64)), &root, false);
    let r = ggtts_load::resolve_steer_with(&mut o, &cache, &served, &mut |_| {}).unwrap_err();
    assert_eq!(r.key, "render.steer");
    assert!(r.message.contains("not the pinned"), "{}", r.message);
    let _ = std::fs::remove_dir_all(root);
}
