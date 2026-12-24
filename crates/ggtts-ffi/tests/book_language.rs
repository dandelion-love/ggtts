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

/// A book is read in the language its engine was loaded with. A render document that gives another is refused by name
/// before the book is opened, and so is a load document that sets one for every read. A read in another language on the same
/// handle does not reach the book after it.
#[test]
fn a_book_takes_no_language_but_the_loads() {
    let root = std::env::temp_dir().join(format!("ggtts-ffi-book-read-language-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let book = common::nested().write_temp("ffi-book-read-language");
    let model = root.join("model.gguf");
    std::fs::write(&model, b"GGUF").unwrap();
    let load = |render: Value| {
        let mut h = 0u64;
        let doc = json!({"load": {"engine": "fake-latent", "model": model}, "render": render}).to_string();
        let code = unsafe { ggtts_load_opts(c(&doc).as_ptr(), &mut h) };
        assert_eq!(code, GGTTS_OK, "{doc}: {}", last_error());
        h
    };
    let export = |h: u64, name: &str, doc: Option<&str>| {
        let (out, doc) = (root.join(name), doc.map(c));
        let mut token = 0;
        assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
        let code = unsafe {
            ggtts_book_render_offline_cancellable(
                h,
                c(book.to_str().unwrap()).as_ptr(),
                c(out.to_str().unwrap()).as_ptr(),
                doc.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()),
                token,
            )
        };
        let key = ggtts_last_error_key();
        let key = (!key.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr(key) }.to_str().unwrap().to_string());
        let why = (last_error(), key.unwrap_or_default());
        ggtts_cancel_free(token);
        (code, out, why)
    };
    let refused = |h: u64, name: &str, doc: Option<&str>| {
        let (code, out, (message, key)) = export(h, name, doc);
        assert_eq!(code, GGTTS_ERR_ARG, "{name}");
        assert_eq!(
            message,
            "render.read_language: a book is read in one language, fixed when its engine loads: give load.language"
        );
        assert_eq!(key, "render.read_language");
        assert!(!out.exists(), "{name}: a refused book wrote to its folder");
    };
    let asks = r#"{"render": {"read_language": "cmn"}}"#;
    let h = load(json!({}));
    refused(h, "asked", Some(asks));
    let set = load(json!({"read_language": "cmn"}));
    refused(set, "set", None);

    // The same handle, just after a read in Mandarin, and a handle that has read nothing.
    let (mut pcm, mut len, mut rate) = (std::ptr::null_mut(), 0usize, 0u32);
    let text = c("今日天氣好好。");
    let null = std::ptr::null_mut();
    let code = unsafe {
        ggtts_render_opts(
            h,
            text.as_ptr(),
            c(asks).as_ptr(),
            None,
            null,
            &mut pcm,
            &mut len,
            &mut rate,
        )
    };
    assert_eq!(code, GGTTS_OK, "{}", last_error());
    unsafe { ggtts_pcm_free(pcm, len) };
    let audio = |h: u64, name: &str| {
        let (code, out, why) = export(h, name, None);
        assert_eq!(code, GGTTS_OK, "{name}: {why:?}");
        let files = std::fs::read_dir(out).unwrap().map(|e| e.unwrap().path());
        let flac = files.filter(|p| p.extension().is_some_and(|e| e == "flac"));
        flac.map(|p| (p.file_name().unwrap().to_owned(), std::fs::read(p).unwrap()))
            .collect::<BTreeMap<_, _>>()
    };
    let (after, fresh) = (audio(h, "after"), audio(load(json!({})), "fresh"));
    assert!(
        !fresh.is_empty() && after == fresh,
        "the book took the language of the read before it"
    );
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::remove_dir_all(book.parent().unwrap()).ok();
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
