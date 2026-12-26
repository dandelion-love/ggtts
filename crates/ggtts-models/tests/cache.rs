//! The cache and the download, against a local HTTP server serving a small fake model. Nothing here touches the
//! network beyond 127.0.0.1.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ggtts_models::{
    is_pinned, is_pinned_on_record, is_pinned_remembered, resolve, resolve_optional, sha256_file, Cache, Defaults,
    Http, Pinned, Source,
};
use sha2::{Digest, Sha256};

const MODEL: &[u8] = b"a small fake model, standing in for a GGUF talker of two gigabytes";
const CODEC: &[u8] = b"a smaller fake codec";

/// A local HTTP/1.1 server. `/model` and `/codec` serve the fake files, `/wrong` serves bytes of the model's length
/// that are not the model, `/cut` promises the model's length and closes after half of it, `/stall` sends half and
/// then nothing for 5 s, `/slow` sends the model a few bytes at a time over about 3 s, and `/redirect` redirects to
/// `/model`. Every request is counted by path.
struct Server {
    base: String,
    hits: Arc<Mutex<HashMap<String, usize>>>,
}

impl Server {
    fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(Mutex::new(HashMap::new()));
        let counter = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let counter = counter.clone();
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut request = String::new();
                    if reader.read_line(&mut request).is_err() {
                        return;
                    }
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                            break;
                        }
                    }
                    let path = request.split_whitespace().nth(1).unwrap_or("").to_string();
                    *counter.lock().unwrap().entry(path.clone()).or_default() += 1;
                    let wrong = vec![b'x'; MODEL.len()];
                    let (status, declared, body): (&str, usize, &[u8]) = match path.as_str() {
                        "/model" | "/slow" => ("200 OK", MODEL.len(), MODEL),
                        "/codec" => ("200 OK", CODEC.len(), CODEC),
                        "/wrong" => ("200 OK", wrong.len(), &wrong),
                        "/cut" | "/stall" => ("200 OK", MODEL.len(), &MODEL[..MODEL.len() / 2]),
                        "/redirect" => ("302 Found", 0, b""),
                        _ => ("404 Not Found", 0, b""),
                    };
                    let location = if path == "/redirect" {
                        "Location: /model\r\n"
                    } else {
                        ""
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\n{location}Content-Length: {declared}\r\nConnection: close\r\n\r\n"
                    );
                    if path == "/slow" {
                        for piece in body.chunks(3) {
                            let _ = stream.write_all(piece);
                            let _ = stream.flush();
                            std::thread::sleep(std::time::Duration::from_millis(130));
                        }
                    } else {
                        let _ = stream.write_all(body);
                        let _ = stream.flush();
                    }
                    if path == "/stall" {
                        std::thread::sleep(std::time::Duration::from_secs(5));
                    }
                });
            }
        });
        Server { base, hits }
    }

    fn url(&self, path: &str) -> &'static str {
        Box::leak(format!("{}{path}", self.base).into_boxed_str())
    }

    fn hits(&self, path: &str) -> usize {
        self.hits.lock().unwrap().get(path).copied().unwrap_or(0)
    }
}

fn sha(bytes: &[u8]) -> &'static str {
    Box::leak(format!("{:x}", Sha256::digest(bytes)).into_boxed_str())
}

fn pinned(role: &'static str, file_name: &'static str, url: &'static str, content: &[u8]) -> Pinned {
    Pinned {
        role,
        file_name,
        url,
        size: content.len() as u64,
        sha256: sha(content),
        licence: "test",
    }
}

fn defaults(files: Vec<Pinned>) -> &'static Defaults {
    Box::leak(Box::new(Defaults {
        name: "test-release",
        title: "Test release",
        description: "Test fixture",
        requires_voice: false,
        engine: "test",
        release: "a test release",
        files: Box::leak(files.into_boxed_slice()),
        speakers: &[],
        default_speaker: None,
        memory: None,
        codec_litert: None,
        languages: None,
        edition: None,
        updates: None,
    }))
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ggtts-models-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Every file under `dir`, relative to it.
fn files_under(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            if e.path().is_dir() {
                stack.push(e.path());
            } else {
                out.push(e.path().strip_prefix(dir).unwrap().to_string_lossy().into_owned());
            }
        }
    }
    out.sort();
    out
}

/// A client for the local plain-HTTP server; the real one refuses anything but HTTPS.
fn local() -> Http {
    Http::new(false, std::time::Duration::from_secs(5))
}

fn run(
    d: &Defaults,
    given: &[Option<PathBuf>],
    cache: &Cache,
    offline: bool,
) -> (Result<Vec<ggtts_models::ModelFile>, String>, Vec<String>) {
    let mut said = Vec::new();
    let r = resolve(d, given, cache, offline, &local(), &mut |m| said.push(m.to_string()));
    (r, said)
}

#[test]
fn first_run_downloads_and_verifies_and_a_second_run_downloads_nothing() {
    let server = Server::start();
    let dir = scratch("first");
    let cache = Cache::new(dir.join("cache"));
    let d = defaults(vec![pinned("talker", "model.gguf", server.url("/model"), MODEL)]);
    let (r, said) = run(d, &[None], &cache, false);
    let files = r.unwrap();
    assert_eq!(server.hits("/model"), 1);
    assert_eq!(std::fs::read(&files[0].path).unwrap(), MODEL);
    assert_eq!(files[0].source, Source::Cache);
    assert_eq!(files[0].sha256.as_deref(), Some(sha(MODEL)));
    // Said before it started: what, from where, how large, and where it goes.
    let announce = said
        .iter()
        .position(|m| m.starts_with("downloading 1 file(s)"))
        .unwrap();
    let detail = &said[announce + 1];
    assert!(
        detail.contains("model.gguf") && detail.contains(server.url("/model")),
        "{detail}"
    );
    assert!(detail.contains(&format!("{} bytes", MODEL.len())), "{detail}");
    assert!(detail.contains(&files[0].path.display().to_string()), "{detail}");
    assert!(said.iter().any(|m| m.contains("verified sha256")), "{said:?}");

    let (r, said) = run(d, &[None], &cache, false);
    assert_eq!(r.unwrap()[0].path, files[0].path);
    assert_eq!(server.hits("/model"), 1, "the second run downloaded again");
    assert!(said.is_empty(), "the second run should be silent: {said:?}");

    // Without its sidecar the file is hashed again, kept, and still not downloaded.
    let sidecar = files_under(&dir)
        .into_iter()
        .find(|f| f.ends_with(".verified"))
        .unwrap();
    std::fs::remove_file(dir.join(&sidecar)).unwrap();
    let (r, said) = run(d, &[None], &cache, false);
    r.unwrap();
    assert!(said.iter().any(|m| m.starts_with("verifying")), "{said:?}");
    assert!(dir.join(&sidecar).exists());
    assert_eq!(server.hits("/model"), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_wrong_hash_is_refused_naming_the_file_and_both_hashes_and_nothing_is_left() {
    let server = Server::start();
    let dir = scratch("wrong");
    let cache = Cache::new(dir.join("cache"));
    // The pin is the model's; the server sends other bytes of the same length.
    let d = defaults(vec![pinned("talker", "model.gguf", server.url("/wrong"), MODEL)]);
    let (r, _) = run(d, &[None], &cache, false);
    let err = r.unwrap_err();
    assert!(err.contains("model.gguf"), "{err}");
    assert!(err.contains("sha256 mismatch"), "{err}");
    assert!(err.contains(sha(MODEL)), "{err}");
    assert!(err.contains(sha(&vec![b'x'; MODEL.len()])), "{err}");
    assert_eq!(files_under(&dir), Vec::<String>::new(), "a refused download left files");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_interrupted_download_leaves_the_cache_clean() {
    let server = Server::start();
    let dir = scratch("cut");
    let cache = Cache::new(dir.join("cache"));
    let d = defaults(vec![pinned("talker", "model.gguf", server.url("/cut"), MODEL)]);
    let (r, _) = run(d, &[None], &cache, false);
    let err = r.unwrap_err();
    assert!(err.contains("model.gguf") && err.contains("interrupted"), "{err}");
    assert_eq!(
        files_under(&dir),
        Vec::<String>::new(),
        "an interrupted download left files"
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn offline_refuses_to_download_and_names_the_file_and_its_url() {
    let server = Server::start();
    let dir = scratch("offline");
    let cache = Cache::new(dir.join("cache"));
    let d = defaults(vec![pinned("talker", "model.gguf", server.url("/model"), MODEL)]);
    let (r, _) = run(d, &[None], &cache, true);
    let err = r.unwrap_err();
    assert!(
        err.contains("model.gguf") && err.contains(server.url("/model")),
        "{err}"
    );
    assert_eq!(server.hits("/model"), 0);
    assert_eq!(files_under(&dir), Vec::<String>::new());
    // Offline with the file in the cache is fine.
    run(d, &[None], &cache, false).0.unwrap();
    run(d, &[None], &cache, true).0.unwrap();
    assert_eq!(server.hits("/model"), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_given_path_wins_and_is_not_held_to_the_table() {
    let server = Server::start();
    let dir = scratch("given");
    let cache = Cache::new(dir.join("cache"));
    let d = defaults(vec![pinned("talker", "model.gguf", server.url("/model"), MODEL)]);
    let mine = dir.join("my-unreleased-talker.gguf");
    std::fs::write(&mine, b"not the pinned model at all").unwrap();
    let (r, said) = run(d, &[Some(mine.clone())], &cache, true);
    let files = r.unwrap();
    assert_eq!(files[0].path, mine);
    assert_eq!(files[0].source, Source::Path);
    assert_eq!(files[0].sha256, None, "a given path was hashed against the table");
    assert_eq!(server.hits("/model"), 0);
    assert!(said.is_empty(), "{said:?}");
    assert!(!dir.join("cache").exists(), "a given path touched the cache");
    // Its own hash goes in the report.
    let entry = files[0].report().unwrap();
    assert_eq!(entry["sha256"], sha256_file(&mine).unwrap());
    assert_eq!(entry["source"], "path");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_given_talker_mixes_with_the_default_codec() {
    let server = Server::start();
    let dir = scratch("mixed");
    let cache = Cache::new(dir.join("cache"));
    let d = defaults(vec![
        pinned("talker", "model.gguf", server.url("/model"), MODEL),
        pinned("codec", "codec.gguf", server.url("/codec"), CODEC),
    ]);
    let mine = dir.join("local-talker.gguf");
    std::fs::write(&mine, b"local").unwrap();
    let (r, said) = run(d, &[Some(mine.clone()), None], &cache, false);
    let files = r.unwrap();
    assert_eq!((server.hits("/model"), server.hits("/codec")), (0, 1));
    assert!(said.iter().any(|m| m.starts_with("downloading 1 file(s)")), "{said:?}");
    assert_eq!((files[0].source, files[0].path.clone()), (Source::Path, mine));
    assert_eq!(files[1].source, Source::Cache);
    assert_eq!(std::fs::read(&files[1].path).unwrap(), CODEC);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_cached_file_that_no_longer_matches_is_downloaded_again() {
    let server = Server::start();
    let dir = scratch("damaged");
    let cache = Cache::new(dir.join("cache"));
    let d = defaults(vec![pinned("talker", "model.gguf", server.url("/model"), MODEL)]);
    let path = run(d, &[None], &cache, false).0.unwrap()[0].path.clone();
    std::fs::write(&path, b"damaged").unwrap();
    // Offline, the damaged file is found, removed, and reported missing.
    let (r, said) = run(d, &[None], &cache, true);
    assert!(r.unwrap_err().contains("not in the cache"));
    assert!(said.iter().any(|m| m.contains("removing it")), "{said:?}");
    assert!(!path.exists());
    run(d, &[None], &cache, false).0.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), MODEL);
    assert_eq!(server.hits("/model"), 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn two_processes_starting_at_once_leave_one_good_file() {
    let server = Server::start();
    let dir = scratch("race");
    let d = defaults(vec![pinned("talker", "model.gguf", server.url("/model"), MODEL)]);
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let cache = Cache::new(dir.join("cache"));
            std::thread::spawn(move || resolve(d, &[None], &cache, false, &local(), &mut |_| {}))
        })
        .collect();
    for t in threads {
        let files = t.join().unwrap().unwrap();
        assert_eq!(std::fs::read(&files[0].path).unwrap(), MODEL);
    }
    let left = files_under(&dir);
    assert_eq!(left.len(), 2, "only the file and its sidecar: {left:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn concurrent_resolves_repeat_without_losing_a_live_partial() {
    let server = Server::start();
    let d = defaults(vec![pinned("talker", "model.gguf", server.url("/model"), MODEL)]);
    for _ in 0..200 {
        let dir = scratch("race-repeat");
        let start = std::sync::Arc::new(std::sync::Barrier::new(4));
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let cache = Cache::new(dir.join("cache"));
                let start = start.clone();
                std::thread::spawn(move || {
                    start.wait();
                    resolve(d, &[None], &cache, false, &local(), &mut |_| {})
                })
            })
            .collect();
        for thread in threads {
            let files = thread.join().unwrap().unwrap();
            assert_eq!(std::fs::read(&files[0].path).unwrap(), MODEL);
        }
        let left = files_under(&dir);
        assert_eq!(left.len(), 2, "only the file and its sidecar: {left:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn the_cache_root_follows_the_override() {
    // The only test that reads the environment variable, so no other test races it.
    let dir = scratch("root");
    std::env::set_var(ggtts_models::CACHE_ENV, &dir);
    assert_eq!(Cache::default_root().unwrap(), dir);
    std::env::remove_var(ggtts_models::CACHE_ENV);
    let root = Cache::default_root().unwrap();
    assert!(root.is_absolute(), "{}", root.display());
    assert!(root.to_string_lossy().contains("ggtts"), "{}", root.display());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_stalled_download_fails_after_the_idle_timeout_and_leaves_nothing() {
    let server = Server::start();
    let dir = scratch("stall");
    let cache = Cache::new(dir.join("cache"));
    let d = defaults(vec![pinned("talker", "model.gguf", server.url("/stall"), MODEL)]);
    let started = std::time::Instant::now();
    let fetch = Http::new(false, std::time::Duration::from_secs(1));
    let err = resolve(d, &[None], &cache, false, &fetch, &mut |_| {}).unwrap_err();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(4),
        "the idle timeout did not fire"
    );
    let half = MODEL.len() / 2;
    assert!(
        err.contains("model.gguf") && err.contains(&format!("after {half} of {}", MODEL.len())),
        "{err}"
    );
    assert_eq!(files_under(&dir), Vec::<String>::new(), "a stalled download left files");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_real_client_refuses_plain_http_at_every_hop_and_follows_redirects() {
    let server = Server::start();
    let dir = scratch("https");
    let cache = Cache::new(dir.join("cache"));
    let d = defaults(vec![pinned("talker", "model.gguf", server.url("/redirect"), MODEL)]);
    // The default client is HTTPS-only: ureq checks the scheme on every hop, the first included, before connecting.
    let err = resolve(d, &[None], &cache, false, &Http::default(), &mut |_| {}).unwrap_err();
    assert!(err.to_lowercase().contains("https"), "{err}");
    assert_eq!(
        server.hits("/redirect") + server.hits("/model"),
        0,
        "a plain-HTTP request was sent"
    );
    // The same client without the restriction follows the redirect, so the refusal above is the restriction's.
    let files = resolve(d, &[None], &cache, false, &local(), &mut |_| {}).unwrap();
    assert_eq!((server.hits("/redirect"), server.hits("/model")), (1, 1));
    assert_eq!(std::fs::read(&files[0].path).unwrap(), MODEL);
    let _ = std::fs::remove_dir_all(dir);
}

const CHILD_URL: &str = "GGTTS_MODELS_TEST_CHILD_URL";
const CHILD_CACHE: &str = "GGTTS_MODELS_TEST_CHILD_CACHE";

/// Not a test on its own: the downloader the multi-process tests start as a separate process. Without its
/// environment it does nothing.
#[test]
fn child_downloader() {
    let (Ok(url), Ok(cache)) = (std::env::var(CHILD_URL), std::env::var(CHILD_CACHE)) else {
        return;
    };
    let url: &'static str = Box::leak(url.into_boxed_str());
    let d = defaults(vec![pinned("talker", "model.gguf", url, MODEL)]);
    let files = resolve(d, &[None], &Cache::new(cache.into()), false, &local(), &mut |_| {}).unwrap();
    assert_eq!(std::fs::read(&files[0].path).unwrap(), MODEL);
}

fn spawn_child(url: &str, cache: &Path) -> std::process::Child {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_downloader", "--test-threads=1", "--quiet"])
        .env(CHILD_URL, url)
        .env(CHILD_CACHE, cache)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

/// Waits for a partial download to appear under `dir`.
fn wait_for_partial(dir: &Path) -> String {
    for _ in 0..200 {
        if let Some(p) = files_under(dir).into_iter().find(|f| f.contains(".partial-")) {
            return p;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no partial download appeared");
}

#[test]
fn two_processes_at_once_each_finish_and_leave_one_good_file() {
    let server = Server::start();
    let dir = scratch("two-processes");
    let cache = dir.join("cache");
    let children: Vec<_> = (0..2).map(|_| spawn_child(server.url("/slow"), &cache)).collect();
    for mut child in children {
        assert!(child.wait().unwrap().success(), "a downloader process failed");
    }
    let left = files_under(&dir);
    assert_eq!(left.len(), 2, "only the file and its sidecar: {left:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_live_download_in_another_process_is_never_removed_and_a_killed_one_is() {
    let server = Server::start();
    let dir = scratch("live-partial");
    let cache_dir = dir.join("cache");
    let cache = Cache::new(cache_dir.clone());
    let d = defaults(vec![pinned("talker", "model.gguf", server.url("/slow"), MODEL)]);

    // Another process is mid-download: its partial file is locked, so a cleanup leaves it, whatever its age.
    let mut child = spawn_child(server.url("/slow"), &cache_dir);
    let partial = wait_for_partial(&dir);
    assert_eq!(cache.remove_abandoned_partials(&d.files[0]), 0);
    assert!(dir.join(&partial).exists(), "a live download was removed");
    assert!(child.wait().unwrap().success(), "the live download failed");
    assert_eq!(files_under(&dir).len(), 2);

    // A process killed mid-download (as Ctrl-C would) leaves its partial file; its lock died with it, so the next
    // cleanup removes it at once.
    let other = scratch("killed-partial");
    let cache = Cache::new(other.join("cache"));
    let mut child = spawn_child(server.url("/slow"), &other.join("cache"));
    let partial = wait_for_partial(&other);
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(
        other.join(&partial).exists(),
        "the killed process's partial file is expected to remain until cleanup"
    );
    assert_eq!(cache.remove_abandoned_partials(&d.files[0]), 1);
    assert_eq!(files_under(&other), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(other);
}

#[test]
fn cancelled_before_rename_removes_only_own_partial_and_retry_succeeds() {
    use ggtts_models::Fetch;
    use std::cell::Cell;
    struct BeforeRename {
        checks: Cell<u32>,
    }
    impl Fetch for BeforeRename {
        fn open(&self, _: &str) -> Result<Box<dyn std::io::Read>, String> {
            Ok(Box::new(std::io::Cursor::new(MODEL.to_vec())))
        }
        fn cancelled(&self) -> bool {
            let n = self.checks.get() + 1;
            self.checks.set(n);
            n == 2
        }
    }
    struct Retry;
    impl Fetch for Retry {
        fn open(&self, _: &str) -> Result<Box<dyn std::io::Read>, String> {
            Ok(Box::new(std::io::Cursor::new(MODEL.to_vec())))
        }
    }
    let root = scratch("cancel-before-rename");
    std::fs::write(root.join("other-writer-file"), b"keep").unwrap();
    let cache = Cache::new(root.clone());
    let pin = pinned("model", "model.gguf", "https://example.invalid/model", MODEL);
    let fetch = BeforeRename { checks: Cell::new(0) };
    assert!(cache.download(&pin, &fetch, &mut |_| {}).is_err());
    assert_eq!(fetch.checks.get(), 2);
    assert!(!cache.path_for(&pin).exists());
    assert_eq!(files_under(&root), vec!["other-writer-file"]);
    assert_eq!(std::fs::read(root.join("other-writer-file")).unwrap(), b"keep");
    assert!(cache.download(&pin, &Retry, &mut |_| {}).unwrap().is_file());
    std::fs::remove_dir_all(root).unwrap();
}

/// #818: an optional file (the default codec's LiteRT export) is downloaded and verified like a default one, and when
/// it cannot be had (offline and not cached, a wrong hash, a server error) the load goes on without it: `None`, a
/// notice naming the file, and nothing left in the cache.
#[test]
fn an_optional_file_is_fetched_when_it_can_be_and_skipped_with_a_notice_when_not() {
    let server = Server::start();
    let root = scratch("optional");
    let cache = Cache::new(root.clone());
    let good = pinned("codec_litert", "codec.tflite", server.url("/codec"), CODEC);

    let mut said = Vec::new();
    let none = resolve_optional(&good, &cache, true, &local(), &mut |m| said.push(m.to_string()));
    assert!(none.is_none(), "offline and not cached");
    assert!(
        said.iter().any(|m| m.contains("codec.tflite") && m.contains("offline")),
        "{said:?}"
    );
    assert!(files_under(&root).is_empty(), "{:?}", files_under(&root));

    let got = resolve_optional(&good, &cache, false, &local(), &mut |_| {}).expect("downloaded");
    assert_eq!((got.role.as_str(), got.source), ("codec_litert", Source::Cache));
    assert_eq!(std::fs::read(&got.path).unwrap(), CODEC);
    assert_eq!(got.sha256.as_deref(), Some(sha(CODEC)));
    // Cached: offline now finds it.
    assert!(resolve_optional(&good, &cache, true, &local(), &mut |_| {}).is_some());

    for (path, name) in [("/wrong", "wrong.tflite"), ("/missing", "missing.tflite")] {
        let bad = pinned("codec_litert", name, server.url(path), MODEL);
        let mut said = Vec::new();
        assert!(
            resolve_optional(&bad, &cache, false, &local(), &mut |m| said.push(m.to_string())).is_none(),
            "{path}"
        );
        assert!(
            said.iter()
                .any(|m| m.contains(name) && m.contains("going on without it")),
            "{path}: {said:?}"
        );
        assert!(
            !files_under(&root).iter().any(|f| f.contains(name)),
            "{path}: {:?}",
            files_under(&root)
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// #818: a file given as a path is the pinned one only when both its size and its sha256 are; a missing file is not.
#[test]
fn a_given_file_is_the_pinned_one_only_by_its_bytes() {
    let root = scratch("is-pinned");
    std::fs::create_dir_all(&root).unwrap();
    let pin = pinned("codec", "codec.gguf", "https://example.invalid/codec", CODEC);
    let path = root.join("given.gguf");
    std::fs::write(&path, CODEC).unwrap();
    assert!(is_pinned(&path, &pin), "the same bytes");
    let mut other = CODEC.to_vec();
    let last = other.len() - 1;
    other[last] ^= 1;
    std::fs::write(&path, &other).unwrap();
    assert!(!is_pinned(&path, &pin), "the same size, another sha256");
    std::fs::write(&path, &CODEC[1..]).unwrap();
    assert!(!is_pinned(&path, &pin), "another size");
    assert!(!is_pinned(&root.join("missing.gguf"), &pin), "no file");
    let _ = std::fs::remove_dir_all(&root);
}

/// #827: the release check is remembered by the file's identity, so a second load does not hash the codec again; a
/// changed file is hashed again, and a corrupt or foreign record is ignored. Each case proves which way it went by
/// changing the bytes behind the identity: a remembered verdict cannot see the change, a fresh hash does.
#[test]
fn a_given_file_is_hashed_once_and_again_when_it_changes() {
    let root = scratch("pinned-remembered");
    let memo = root.join("memo");
    std::fs::create_dir_all(&root).unwrap();
    let pin = pinned("codec", "codec.gguf", "https://example.invalid/codec", CODEC);
    let mut other = CODEC.to_vec();
    let last = other.len() - 1;
    other[last] ^= 1;
    let write_keeping_mtime = |path: &Path, bytes: &[u8]| {
        let mtime = std::fs::metadata(path).unwrap().modified().unwrap();
        std::fs::write(path, bytes).unwrap();
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    };

    // Remembered on record: the second check does not hash (it cannot see same-size bytes changed under the same
    // modified time), and the record is one small file.
    let path = root.join("given.gguf");
    std::fs::write(&path, CODEC).unwrap();
    assert!(is_pinned_on_record(&path, &pin, Some(&memo)), "first check hashes");
    assert_eq!(std::fs::read_dir(memo.join("pinned-checks")).unwrap().count(), 1);
    write_keeping_mtime(&path, &other);
    assert!(
        is_pinned_on_record(&path, &pin, Some(&memo)),
        "second check is the record's, not a hash"
    );
    // Planted: without a record the same file is hashed, and is not the pin's.
    assert!(!is_pinned_on_record(&path, &pin, None), "no record: hashed");

    // A changed modified time is a changed file: hashed again.
    std::fs::write(&path, CODEC).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(later)
        .unwrap();
    assert!(
        is_pinned_on_record(&path, &pin, Some(&memo)),
        "new identity: hashed, matches"
    );
    write_keeping_mtime(&path, &other);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(later + std::time::Duration::from_secs(60))
        .unwrap();
    assert!(
        !is_pinned_on_record(&path, &pin, Some(&memo)),
        "changed again: hashed, does not match"
    );

    // A corrupt record, or one for another identity, is ignored and rewritten.
    let corrupt = root.join("corrupt.gguf");
    std::fs::write(&corrupt, &other).unwrap();
    assert!(!is_pinned_on_record(&corrupt, &pin, Some(&memo)));
    for entry in std::fs::read_dir(memo.join("pinned-checks")).unwrap() {
        std::fs::write(entry.unwrap().path(), b"{ not json").unwrap();
    }
    assert!(
        !is_pinned_on_record(&corrupt, &pin, Some(&memo)),
        "corrupt record: hashed, and a mismatch is never taken"
    );
    for entry in std::fs::read_dir(memo.join("pinned-checks")).unwrap() {
        std::fs::write(entry.unwrap().path(), br#"{"key":"another file","matches":true}"#).unwrap();
    }
    assert!(
        !is_pinned_on_record(&corrupt, &pin, Some(&memo)),
        "foreign record: hashed"
    );

    // In-process memory: the same identity is answered without a hash, even with no record.
    let mem = root.join("memory.gguf");
    std::fs::write(&mem, CODEC).unwrap();
    assert!(is_pinned_remembered(&mem, &pin, None));
    write_keeping_mtime(&mem, &other);
    assert!(is_pinned_remembered(&mem, &pin, None), "remembered in this process");
    // Another size is never the pin's and is never remembered as it.
    std::fs::write(&mem, &CODEC[1..]).unwrap();
    assert!(!is_pinned_remembered(&mem, &pin, None));
    assert!(!is_pinned_remembered(&root.join("missing.gguf"), &pin, Some(&memo)));
    let _ = std::fs::remove_dir_all(&root);
}
