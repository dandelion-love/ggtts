#[path = "../../ggtts-book/tests/common/mod.rs"]
mod common;

use ggtts_ffi::{
    ggtts_book_inspect, ggtts_cancel_free, ggtts_cancel_new, ggtts_cancel_signal, ggtts_string_free, GGTTS_ERR_ARG,
    GGTTS_ERR_HANDLE, GGTTS_ERR_STOPPED, GGTTS_OK,
};
use std::ffi::{CStr, CString};
use std::ptr;

#[test]
fn inspection_matches_shared_planner_and_refuses_bad_inputs() {
    let path = common::nested().write_temp("ffi-inspect");
    let path_c = CString::new(path.to_str().unwrap()).unwrap();
    let mut token = 0;
    assert_eq!(unsafe { ggtts_cancel_new(&mut token) }, GGTTS_OK);
    let mut out = ptr::null_mut();
    assert_eq!(
        unsafe { ggtts_book_inspect(path_c.as_ptr(), token, &mut out) },
        GGTTS_OK
    );
    assert!(!out.is_null());
    let actual: serde_json::Value = serde_json::from_str(unsafe { CStr::from_ptr(out) }.to_str().unwrap()).unwrap();
    unsafe { ggtts_string_free(out) };
    let book = ggtts_book::Book::open(&path).unwrap();
    let expected = ggtts_book::inspect::inspect_book(&book, "qwen3-tts", ggtts_book::plan::DEFAULT_SEED_ROOT).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(actual["format"], "ggtts-book-chapters/1");

    let encrypted = common::nested().bytes_encrypting("OEBPS/Text/ch1.xhtml");
    std::fs::write(&path, encrypted).unwrap();
    out = 1usize as *mut _;
    assert_eq!(
        unsafe { ggtts_book_inspect(path_c.as_ptr(), token, &mut out) },
        GGTTS_ERR_ARG
    );
    assert!(out.is_null());
    assert!(ggtts_ffi::last_error().to_lowercase().contains("drm"));

    std::fs::write(&path, b"not an epub").unwrap();
    out = 1usize as *mut _;
    assert_eq!(
        unsafe { ggtts_book_inspect(path_c.as_ptr(), token, &mut out) },
        GGTTS_ERR_ARG
    );
    assert!(out.is_null());
    out = 1usize as *mut _;
    assert_eq!(
        unsafe { ggtts_book_inspect(path_c.as_ptr(), u64::MAX, &mut out) },
        GGTTS_ERR_HANDLE
    );
    assert!(out.is_null());
    std::fs::File::create(&path)
        .unwrap()
        .set_len(32 * 1024 * 1024 + 1)
        .unwrap();
    out = 1usize as *mut _;
    assert_eq!(
        unsafe { ggtts_book_inspect(path_c.as_ptr(), token, &mut out) },
        GGTTS_ERR_ARG
    );
    assert!(out.is_null());
    let crowded = format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body>{}</body></html>",
        "<p>x</p>".repeat(10001)
    );
    std::fs::write(&path, common::nested().with("OEBPS/Text/ch1.xhtml", &crowded).bytes()).unwrap();
    out = 1usize as *mut _;
    assert_eq!(
        unsafe { ggtts_book_inspect(path_c.as_ptr(), token, &mut out) },
        GGTTS_ERR_ARG
    );
    assert!(out.is_null());
    assert!(ggtts_ffi::last_error().contains("block count exceeds"));
    assert_eq!(ggtts_cancel_signal(token), GGTTS_OK);
    out = 1usize as *mut _;
    assert_eq!(
        unsafe { ggtts_book_inspect(path_c.as_ptr(), token, &mut out) },
        GGTTS_ERR_STOPPED
    );
    assert!(out.is_null());
    assert_eq!(ggtts_cancel_free(token), GGTTS_OK);
    std::fs::remove_file(path).unwrap();
}
