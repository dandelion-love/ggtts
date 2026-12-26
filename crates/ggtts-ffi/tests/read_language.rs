//! #1391 AC6: `render.read_language` through the C ABI. One handle reads each text in the language its own document asks
//! for, by every call that takes a render document, and a read that asks for none is in the language of the load. The
//! latent test engine draws other audio for each language.

use std::ffi::{c_void, CString};
use std::ptr;

use ggtts_core::capabilities::Capabilities;
use ggtts_core::engine::{
    ChunkRequest, DecodeContract, DecodeRequest, Engine, EngineError, EngineInfo, Generated, Pcm, Split, UnitFormat,
};
use ggtts_core::profile::Profile;
use ggtts_fake::latent::LatentFake;
use ggtts_ffi::*;
use serde_json::{json, Value};

const TEXT: &str = "今日天氣好好，我哋去海邊行下。\n行完之後，去食飯。";

fn c(s: &str) -> CString {
    CString::new(s).unwrap()
}

fn load(doc: Value) -> u64 {
    let mut h = 0u64;
    let code = unsafe { ggtts_load_opts(c(&doc.to_string()).as_ptr(), &mut h) };
    assert_eq!(code, GGTTS_OK, "{doc}: {}", last_error());
    h
}

fn latent(language: Option<&str>) -> u64 {
    let mut doc = json!({"load": {"engine": "fake-latent"}});
    if let Some(l) = language {
        doc["load"]["language"] = l.into();
    }
    load(doc)
}

fn document(language: Option<&str>, stream: bool) -> CString {
    let mut doc = json!({"render": {"seed_salt": "7"}});
    if let Some(l) = language {
        doc["render"]["read_language"] = l.into();
    }
    if stream {
        doc["output"] = json!({"stream": "raw"});
    }
    c(&doc.to_string())
}

/// The refusal of the last call: its message and the option it names.
fn refusal() -> (String, String) {
    let key = ggtts_last_error_key();
    assert!(!key.is_null(), "no option named: {}", last_error());
    let key = unsafe { std::ffi::CStr::from_ptr(key) };
    (last_error(), key.to_string_lossy().into_owned())
}

extern "C" fn collect(user: *mut c_void, samples: *const f32, len: usize, _: u32) -> i32 {
    let out = unsafe { &mut *(user as *mut Vec<f32>) };
    out.extend_from_slice(unsafe { std::slice::from_raw_parts(samples, len) });
    0
}

extern "C" fn quiet(_: *mut c_void, _: u32, _: u64, _: u64, _: u32) {}

/// The whole read.
fn whole(h: u64, language: Option<&str>) -> Result<Vec<f32>, i32> {
    let (text, doc) = (c(TEXT), document(language, false));
    let (mut p, mut n, mut r) = (ptr::null_mut(), 0usize, 0u32);
    let null = ptr::null_mut();
    let code = unsafe { ggtts_render_opts(h, text.as_ptr(), doc.as_ptr(), None, null, &mut p, &mut n, &mut r) };
    if code != GGTTS_OK {
        assert!(p.is_null(), "a refused read handed out samples");
        return Err(code);
    }
    let out = unsafe { std::slice::from_raw_parts(p, n) }.to_vec();
    unsafe { ggtts_pcm_free(p, n) };
    Ok(out)
}

/// The pieces of a stream joined, or the code that `call` returned with none delivered.
fn joined(call: impl FnOnce(*mut c_void) -> i32) -> Result<Vec<f32>, i32> {
    let mut out: Vec<f32> = Vec::new();
    let code = call(&mut out as *mut Vec<f32> as *mut c_void);
    if code != GGTTS_OK {
        assert!(out.is_empty(), "a refused read streamed samples");
        return Err(code);
    }
    Ok(out)
}

/// The raw stream.
fn streamed(h: u64, language: Option<&str>) -> Result<Vec<f32>, i32> {
    let (text, doc, null) = (c(TEXT), document(language, true), ptr::null_mut());
    joined(|user| unsafe {
        let (p, n, r) = (ptr::null_mut(), ptr::null_mut(), null);
        ggtts_render_opts(h, text.as_ptr(), doc.as_ptr(), Some(collect), user, p, n, r)
    })
}

/// The raw stream with a cancellation token.
fn stoppable(h: u64, language: Option<&str>) -> Result<Vec<f32>, i32> {
    let (text, doc, mut token) = (c(TEXT), document(language, true), 0);
    assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
    let out = joined(|user| unsafe {
        ggtts_render_opts_cancellable(h, text.as_ptr(), doc.as_ptr(), token, Some(collect), user)
    });
    // Freeing a token is a call that succeeds, so it would clear the refusal the test reads.
    if out.is_ok() {
        ggtts_cancel_free(token);
    }
    out
}

/// The raw stream with progress, the call the adaptive players use.
fn progress(h: u64, language: Option<&str>) -> Result<Vec<f32>, i32> {
    let (text, doc, null) = (c(TEXT), document(language, true), ptr::null_mut());
    joined(|user| unsafe {
        let (t, d) = (text.as_ptr(), doc.as_ptr());
        ggtts_render_opts_progress_cancellable(h, t, d, 0, None, null, Some(collect), user, Some(quiet), null)
    })
}

// The clock's calls are exported to C and not public in Rust.
extern "C" {
    fn ggtts_adaptive_clock_new(out: *mut u64) -> i32;
    fn ggtts_adaptive_clock_free(id: u64) -> i32;
}

extern "C" fn collect_boundary(user: *mut c_void, event: *const BoundaryEvent) -> i32 {
    let event = unsafe { &*event };
    if event.kind != 0 {
        return 0;
    }
    collect(user, event.samples, event.len, event.rate)
}

extern "C" fn collect_evidence(user: *mut c_void, event: *const StreamEvidence) -> i32 {
    let event = unsafe { &*event };
    collect(user, event.samples, event.len, event.rate)
}

/// The raw stream with the events between its chunks.
fn boundaries(h: u64, language: Option<&str>) -> Result<Vec<f32>, i32> {
    let (text, doc, mut token) = (c(TEXT), document(language, true), 0);
    assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
    let out = joined(|user| unsafe {
        let (t, d) = (text.as_ptr(), doc.as_ptr());
        ggtts_render_opts_boundaries_cancellable(h, t, d, token, Some(collect_boundary), user)
    });
    if out.is_ok() {
        ggtts_cancel_free(token);
    }
    out
}

/// The raw stream that plans against the player's clock.
fn adaptive(h: u64, language: Option<&str>) -> Result<Vec<f32>, i32> {
    let (text, doc, mut token, mut clock) = (c(TEXT), document(language, true), 0, 0);
    assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
    assert_eq!(unsafe { ggtts_adaptive_clock_new(&mut clock) }, GGTTS_OK);
    let out = joined(|user| unsafe {
        let (t, d) = (text.as_ptr(), doc.as_ptr());
        ggtts_render_opts_adaptive_cancellable(h, t, d, token, clock, 0, Some(collect_boundary), user)
    });
    if out.is_ok() {
        unsafe { ggtts_adaptive_clock_free(clock) };
        ggtts_cancel_free(token);
    }
    out
}

/// The raw stream with each piece's kept draw.
fn evidence(h: u64, language: Option<&str>) -> Result<Vec<f32>, i32> {
    let (text, doc, mut token) = (c(TEXT), document(language, true), 0);
    assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
    let out = joined(|user| unsafe {
        let (t, d) = (text.as_ptr(), doc.as_ptr());
        ggtts_render_document_evidence_cancellable(h, t, d, token, Some(collect_evidence), user)
    });
    if out.is_ok() {
        ggtts_cancel_free(token);
    }
    out
}

type Call = fn(u64, Option<&str>) -> Result<Vec<f32>, i32>;
const CALLS: [(&str, Call); 7] = [
    ("whole", whole),
    ("streamed", streamed),
    ("stoppable", stoppable),
    ("progress", progress),
    ("boundaries", boundaries),
    ("adaptive", adaptive),
    ("evidence", evidence),
];

fn read(call: Call, h: u64, language: Option<&str>) -> Vec<f32> {
    call(h, language).unwrap_or_else(|code| panic!("{language:?}: {code} {}", last_error()))
}

#[test]
fn one_handle_reads_each_text_in_its_own_language() {
    assert_eq!(ggtts_abi_version(), 22, "the option is a document key: no call changed");
    for (name, call) in CALLS {
        let fresh = |language| {
            let h = latent(language);
            let out = read(call, h, None);
            ggtts_free(h);
            out
        };
        let (cantonese, mandarin, english) = (fresh(None), fresh(Some("cmn")), fresh(Some("en")));
        assert!(cantonese != mandarin && mandarin != english && cantonese != english);
        for (own, native) in [(None, &cantonese), (Some("en"), &english)] {
            let h = latent(own);
            for (asked, want) in [
                (Some("cmn"), &mandarin),
                (None, native),
                (Some("en"), &english),
                (Some("zh"), &cantonese),
                (None, native),
            ] {
                assert!(
                    read(call, h, asked) == *want,
                    "{name}: loaded in {own:?}, a read in {asked:?}"
                );
            }
            // The calls with no document have no language to give.
            read(call, h, Some("cmn"));
            let mut old: Vec<f32> = Vec::new();
            let user = &mut old as *mut Vec<f32> as *mut c_void;
            let code = unsafe { ggtts_render_stream(h, c(TEXT).as_ptr(), 7, Some(collect), user) };
            assert_eq!(code, GGTTS_OK, "{}", last_error());
            assert!(
                old == streamed(h, None).unwrap(),
                "{name}: loaded in {own:?}, the old stream"
            );
            ggtts_free(h);
        }
    }
}

/// A load document's render section is the default of every read, this option's value too, and a read's own wins.
#[test]
fn a_load_documents_read_language_is_a_default() {
    let mandarin = {
        let h = latent(Some("cmn"));
        whole(h, None).unwrap()
    };
    let (cantonese, h) = (
        whole(latent(None), None).unwrap(),
        load(json!({"load": {"engine": "fake-latent"}, "render": {"read_language": "cmn"}})),
    );
    assert!(whole(h, None).unwrap() == mandarin);
    assert!(whole(h, Some("yue")).unwrap() != mandarin);
    assert!(whole(h, Some("zh")).unwrap() == cantonese);
    assert!(whole(h, None).unwrap() == mandarin);
}

/// The latent engine as a model that has no Mandarin.
struct NoMandarin(LatentFake);

impl Engine for NoMandarin {
    fn info(&self) -> &EngineInfo {
        self.0.info()
    }
    fn profile(&self) -> &Profile {
        self.0.profile()
    }
    fn unit_format(&self) -> Option<UnitFormat> {
        self.0.unit_format()
    }
    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }
    fn read_in(&mut self, language: Option<&str>) -> Result<(), String> {
        match language {
            Some("cmn") => Err("cmn (Mandarin) refused: this model has none.".into()),
            other => self.0.read_in(other),
        }
    }
    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.0.generate(req)
    }
    fn supports_cancellation(&self) -> bool {
        self.0.supports_cancellation()
    }
    fn generate_cancellable(
        &mut self,
        req: &ChunkRequest<'_>,
        signal: &ggtts_core::cancel::CancelSignal,
    ) -> Result<ggtts_core::cancel::CancelOutcome<Generated>, EngineError> {
        self.0.generate_cancellable(req, signal)
    }
    fn decode(&mut self, req: &DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        self.0.decode(req)
    }
    fn decode_contract(&mut self) -> DecodeContract {
        self.0.decode_contract()
    }
    fn split(&mut self) -> Option<Split<'_>> {
        self.0.split()
    }
}

/// A language the loaded model does not have is an argument error under the option's key, hands out no audio and leaves
/// the handle as it was. So is one on an engine that takes no language, and a value the option does not have.
#[test]
fn a_refused_language_names_the_option_and_leaves_the_handle_usable() {
    let engine = NoMandarin(LatentFake::default());
    let doc = r#"{"load": {"engine": "fake-latent"}}"#;
    let h = kotlin::load_over(doc, &kotlin::LoadArgs::default(), Box::new(engine)).unwrap();
    let plain = load(json!({"load": {"engine": "fake"}}));
    for (name, call) in CALLS {
        let native = read(call, h, None);
        read(call, h, Some("en"));
        assert_eq!(call(h, Some("cmn")), Err(GGTTS_ERR_ARG), "{name}");
        assert_eq!(
            refusal(),
            (
                "render.read_language: cmn (Mandarin) refused: this model has none.".to_string(),
                "render.read_language".to_string()
            ),
            "{name}"
        );
        assert!(read(call, h, None) == native, "{name}: the read after it");

        assert_eq!(call(h, Some("klingon")), Err(GGTTS_ERR_ARG), "{name}");
        let (message, key) = refusal();
        assert_eq!(key, "render.read_language", "{name}: {message}");

        // The plain fake engine has no cancellable read to refuse.
        if ["stoppable", "boundaries", "adaptive", "evidence"].contains(&name) {
            continue;
        }
        assert_eq!(call(plain, Some("cmn")), Err(GGTTS_ERR_ARG), "{name}");
        assert_eq!(
            refusal(),
            (
                Capabilities::of("fake")
                    .unwrap()
                    .refusal("render.read_language", None)
                    .to_string(),
                "render.read_language".to_string()
            ),
            "{name}"
        );
        read(call, plain, None);
    }
    ggtts_free(h);
    ggtts_free(plain);
}

/// A read refused for its language leaves the trace file of an earlier one as it was. One that is not refused writes its
/// own.
#[test]
fn a_refused_language_leaves_the_trace_of_an_earlier_read() {
    let engine = Box::new(NoMandarin(LatentFake::default()));
    let doc = r#"{"load": {"engine": "fake-latent"}}"#;
    let h = kotlin::load_over(doc, &kotlin::LoadArgs::default(), engine).unwrap();
    let trace = std::env::temp_dir().join(format!("ggtts-ffi-refused-language-{}.jsonl", std::process::id()));
    std::fs::write(&trace, b"an earlier read").unwrap();
    let read = |language: &str| {
        let doc = c(&json!({"render": {"read_language": language}, "observe": {"trace": trace}}).to_string());
        let (text, mut p, mut n, mut r) = (c(TEXT), ptr::null_mut(), 0usize, 0u32);
        let null = ptr::null_mut();
        let code = unsafe { ggtts_render_opts(h, text.as_ptr(), doc.as_ptr(), None, null, &mut p, &mut n, &mut r) };
        if code == GGTTS_OK {
            unsafe { ggtts_pcm_free(p, n) };
        }
        code
    };
    assert_eq!(read("cmn"), GGTTS_ERR_ARG);
    assert_eq!(refusal().1, "render.read_language");
    assert_eq!(std::fs::read(&trace).unwrap(), b"an earlier read");
    assert_eq!(read("en"), GGTTS_OK, "{}", last_error());
    let now = std::fs::read_to_string(&trace).unwrap();
    assert!(now.contains(r#""read_language":"en""#), "{now}");
    std::fs::remove_file(&trace).unwrap();
    ggtts_free(h);
}
