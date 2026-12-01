//! Shared chapter and plan inspection used by the command line and bindings.

use serde_json::{json, Value};

use crate::plan::{engine_profile, plan_book, SEED_KEY_VERSION};
use crate::Book;

/// Inspect an already parsed book with the engine profile and seed root used by the caller.
pub fn inspect_book(book: &Book, engine: &str, seed_root: &str) -> Result<Value, String> {
    let profile = engine_profile(engine)?;
    let plans = plan_book(&profile, book, seed_root)?;
    let mut out = book.to_json();
    out["plan"] = json!({
        "engine": engine,
        "profile": profile.name,
        "ceiling": profile.story_ceiling,
        "seed_root": seed_root,
        "seed_key": SEED_KEY_VERSION,
    });
    for (chapter, plan) in out["chapters"]
        .as_array_mut()
        .expect("chapters is an array")
        .iter_mut()
        .zip(&plans)
    {
        chapter["chunks"] = plan
            .chunks
            .iter()
            .map(|c| {
                json!({
                    "index": c.index,
                    "paragraph": c.paragraph,
                    "chunk": c.chunk,
                    "text": c.text,
                    "text_sha256": c.text_sha256,
                    "seed": c.seed,
                })
            })
            .collect();
    }
    Ok(out)
}
