//! #1391: a book exported through the C ABI records the language its engine was loaded with, so a book stopped under one
//! language and continued under another renders again instead of mixing the two. On the latent test engine, which draws
//! other audio for each language.

#[path = "../../ggtts-book/tests/common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::ffi::CString;
use std::path::Path;

use ggtts_ffi::*;
use serde_json::{json, Value};

fn c(s: &str) -> CString {
    CString::new(s).unwrap()
}

/// Loads the engine with these load settings and renders the book into `out`: each chapter's manifest, and each audio
/// file's bytes, by name.
fn export(book: &Path, out: &Path, load: Value) -> (Vec<Value>, BTreeMap<String, Vec<u8>>) {
    let mut h = 0u64;
    let doc = json!({ "load": load }).to_string();
    let code = unsafe { ggtts_load_opts(c(&doc).as_ptr(), &mut h) };
    assert_eq!(code, GGTTS_OK, "{doc}: {}", last_error());
    let mut token = 0;
    assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
    let code = unsafe {
        ggtts_book_render_offline_cancellable(
            h,
            c(book.to_str().unwrap()).as_ptr(),
            c(out.to_str().unwrap()).as_ptr(),
            std::ptr::null(),
            token,
        )
    };
    assert_eq!(code, GGTTS_OK, "{doc}: {}", last_error());
    assert_eq!(ggtts_cancel_free(token), GGTTS_OK);
    assert_eq!(ggtts_free(h), GGTTS_OK);
    let (mut manifests, mut audio) = (Vec::new(), BTreeMap::new());
    for entry in std::fs::read_dir(out).unwrap() {
        let path = entry.unwrap().path();
        let manifest = path.join("manifest.json");
        if manifest.is_file() {
            manifests.push(serde_json::from_slice(&std::fs::read(manifest).unwrap()).unwrap());
        } else if path.extension().is_some_and(|e| e == "flac") {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            audio.insert(name, std::fs::read(path).unwrap());
        }
    }
    assert!(!manifests.is_empty() && !audio.is_empty());
    (manifests, audio)
}

#[test]
fn a_book_continued_in_another_language_is_rendered_again() {
    let root = std::env::temp_dir().join(format!("ggtts-ffi-book-language-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let book = common::nested().write_temp("ffi-book-language");
    // A load's files are part of its identity, and this engine reads none: any file does.
    let model = root.join("model.gguf");
    std::fs::write(&model, b"GGUF").unwrap();
    let load = |settings: Value| {
        let mut load = json!({"engine": "fake-latent", "model": model});
        load.as_object_mut()
            .unwrap()
            .extend(settings.as_object().unwrap().clone());
        load
    };
    let alone = |settings: Value, name: &str| export(&book, &root.join(name), load(settings)).1;
    let (cantonese, mandarin) = (
        alone(json!({"language": "yue"}), "yue"),
        alone(json!({"language": "cmn"}), "cmn"),
    );
    assert_ne!(cantonese, mandarin, "the engine speaks each language differently");

    // One folder: a whole book in Cantonese, then the same folder in Mandarin holds only Mandarin.
    let out = root.join("continued");
    let (manifests, audio) = export(&book, &out, load(json!({"language": "yue"})));
    assert_eq!(audio, cantonese);
    for m in &manifests {
        assert_eq!(m["manifest"]["render"]["sampling"], json!({"language": "yue"}), "{m}");
    }
    let (manifests, audio) = export(&book, &out, load(json!({"language": "cmn"})));
    assert!(audio == mandarin, "a chapter kept its Cantonese audio");
    for m in &manifests {
        assert_eq!(m["manifest"]["render"]["sampling"], json!({"language": "cmn"}), "{m}");
    }

    // The other settings that change the audio are recorded beside it. The threads are not, and neither is anything of a
    // load that sets none, so its manifest is what it was before.
    let settings = json!({"language": "cmn", "max_frames": 40, "flow_steps": 3});
    let (manifests, _) = export(&book, &root.join("settings"), load(settings.clone()));
    assert!(manifests
        .iter()
        .all(|m| m["manifest"]["render"]["sampling"] == settings));
    let (manifests, _) = export(&book, &root.join("unset"), load(json!({"threads": 1})));
    for m in &manifests {
        assert_eq!(m["manifest"].get("render").unwrap_or(&Value::Null), &Value::Null, "{m}");
    }
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::remove_dir_all(book.parent().unwrap()).ok();
}
