//! The tokenizer against the reference implementation's ids, on a released model file.
//!
//! The vocabulary lives in the model file, which CI does not have: set `GGTTS_VOXCPM_MODEL` to a VoxCPM GGUF to
//! run it. Unset, the test reports that it was skipped.

use std::path::Path;

#[test]
fn the_tokenizer_reads_every_fixture_text_as_the_reference_does() {
    let Some(model) = std::env::var_os("GGTTS_VOXCPM_MODEL") else {
        println!("skipped: set GGTTS_VOXCPM_MODEL to a VoxCPM GGUF to compare with the reference ids");
        return;
    };
    let header = ggtts_core::gguf_meta::header(Path::new(&model)).expect("the model file's header");
    let tokenizer = ggtts_voxcpm::tokenizer::Tokenizer::from_header(&header).expect("the model file's tokenizer");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/tokens");
    let texts = std::fs::read_to_string(fixtures.join("texts.txt")).unwrap();
    let reference = std::fs::read_to_string(fixtures.join("reference-ids.jsonl")).unwrap();
    let texts: Vec<&str> = texts.split('\n').collect();
    let reference: Vec<&str> = reference.lines().collect();
    // The file ends with a newline, so the split leaves one empty piece after the last text.
    assert_eq!(texts.len() - 1, reference.len(), "one reference line a text");
    let mut ids_checked = 0;
    for (i, (text, want)) in texts.iter().zip(&reference).enumerate() {
        let want: Vec<u32> = want
            .trim_matches(['[', ']'])
            .split(',')
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().parse().unwrap())
            .collect();
        assert_eq!(tokenizer.encode(text), want, "text {} ({text:?})", i + 1);
        ids_checked += want.len();
    }
    // The comparison is of thousands of ids, not of a handful: an empty fixture cannot pass.
    assert!(
        reference.len() == 37 && ids_checked > 2000,
        "{} texts, {ids_checked} ids",
        reference.len()
    );
}
