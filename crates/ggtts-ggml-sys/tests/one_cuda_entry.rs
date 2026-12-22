//! Every engine opens CUDA through `cuda_backend_init` (#1332). That entry sets the process's CUDA precision
//! switches before the first CUDA backend of any engine; an engine that opened its own would let the order engines
//! load in decide another engine's precision again. A test of an engine may open one directly, to stand in for an
//! engine that does not set them; engine source may not.

use std::path::{Path, PathBuf};

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn engines_open_cuda_only_through_cuda_backend_init() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(crates).unwrap() {
        let src = entry.unwrap().path().join("src");
        if src.is_dir() {
            sources(&src, &mut files);
        }
    }
    assert!(
        files.len() > 50,
        "found only {} source files under {}",
        files.len(),
        crates.display()
    );
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let offenders: Vec<_> = files
        .iter()
        .filter(|f| !f.starts_with(&own))
        .filter(|f| {
            std::fs::read_to_string(f)
                .unwrap()
                .contains("GGML_BACKEND_DEVICE_TYPE_GPU")
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "these open a CUDA backend without ggtts_ggml_sys::cuda_backend_init: {offenders:?}"
    );
}
