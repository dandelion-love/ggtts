//! The readers of each front end's option spellings, from its source: `ggtts-render`'s flags, the Python binding's
//! `ggtts.load` and render methods, the C ABI's `ggtts.h`, and Kotlin's `Ggtts.kt`. Shared by `options_surfaces.rs`
//! (every spelling is a row of the options table) and `ggtts-cli`'s conformance test (the binding surface snapshots),
//! which includes this file by path.

#![allow(dead_code)]

use std::path::Path;

use ggtts_core::options::Descriptor;

pub fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

/// A source file with LF line ends: a Windows checkout may hold CRLF (core.autocrlf), and the readers below split on
/// `\n`.
pub fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path))
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .replace("\r\n", "\n")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    Flag,
    Python,
    C,
    Kotlin,
    Dart,
}

/// Spellings that are not options: commands, callbacks, out-parameters and handles.
pub const NOT_OPTIONS: &[(Surface, &str, &str)] = &[
    (Surface::Flag, "--version", "a command: prints the version"),
    (Surface::Flag, "--help", "a command: prints the usage"),
    (
        Surface::Flag,
        "--models",
        "a command: lists the released models a --model name can select",
    ),
    (Surface::Flag, "-h", "a command: prints the usage"),
    (
        Surface::Flag,
        "--configure",
        "a command: sets the install up for the device and saves the profile (#830)",
    ),
    (
        Surface::Flag,
        "--benchmark",
        "a command: measures this computer's render speed and prints a report to share (#1477)",
    ),
    (
        Surface::Python,
        "progress",
        "a callback for download messages, not a value",
    ),
    (Surface::Python, "on_chunk", "the stream's callback, not a value"),
    (
        Surface::Python,
        "options",
        "the options document: every option, by its schema key",
    ),
    (
        Surface::Kotlin,
        "options",
        "the options document: every option, by its schema key",
    ),
    (Surface::Kotlin, "handle", "the loaded engine handle"),
    (
        Surface::Kotlin,
        "optionsJson",
        "the options document: every option, by its schema key",
    ),
    (Surface::Kotlin, "seedGiven", "whether the caller supplied a seed"),
    (
        Surface::Kotlin,
        "listener",
        "the evidence stream's callback, not an option",
    ),
    (Surface::C, "callback", "a synchronous callback, not an option"),
    (Surface::C, "context", "the callback context pointer"),
    (Surface::Dart, "notice", "a synchronous load progress callback"),
    (Surface::C, "out", "the cancellation token out-parameter"),
    (
        Surface::C,
        "token",
        "an opaque cancellation handle, not a render option",
    ),
    (Surface::C, "size", "the struct's own size, its version"),
    (Surface::C, "settings", "the struct the settings are in"),
    (Surface::C, "handle", "the engine handle"),
    (
        Surface::C,
        "options_json",
        "the options document: every option, by its schema key",
    ),
    (Surface::C, "pcm", "an out-parameter"),
    (Surface::C, "on_piece", "the stream's callback, not a value"),
    (
        Surface::C,
        "on_timing",
        "the timing trace callback, not a render option",
    ),
    (Surface::C, "timing_user", "the timing callback context pointer"),
    (Surface::C, "piece_user", "the PCM callback context pointer"),
    (Surface::Dart, "onPiece", "the stream's callback, not a value"),
    (
        Surface::Dart,
        "onBoundary",
        "the stream's boundary callback, not a value",
    ),
    (
        Surface::Dart,
        "onEventEntry",
        "the stream's event-entry callback, not a value",
    ),
    (
        Surface::Dart,
        "onEventExit",
        "the stream's event-exit callback, not a value",
    ),
    (
        Surface::Dart,
        "onTiming",
        "an optional pipeline timing observer, not a render option",
    ),
    (
        Surface::Dart,
        "cancellationToken",
        "an opaque cancellation handle, not a render option",
    ),
    (Surface::Dart, "text", "the content to render, not an option"),
    (Surface::C, "user", "the callback's own pointer, passed through"),
    (Surface::C, "len", "an out-parameter"),
    (Surface::C, "rate", "an out-parameter"),
    (Surface::C, "json", "an out-parameter: the capability statement"),
    (Surface::C, "s", "the string to free"),
];

pub fn spellings(d: &Descriptor, s: Surface) -> &'static [&'static str] {
    match s {
        Surface::Flag => d.flags,
        Surface::Python => d.python,
        Surface::C => d.c,
        Surface::Kotlin => d.kotlin,
        Surface::Dart => d.c,
    }
}

/// Whether `name` on `surface` is spelled by a row of `table` or listed as not an option.
pub fn known(table: &[Descriptor], surface: Surface, name: &str) -> bool {
    (surface == Surface::Dart && ["lib", "handle", "options"].contains(&name))
        || NOT_OPTIONS.iter().any(|(s, n, _)| *s == surface && *n == name)
        || table.iter().any(|d| spellings(d, surface).contains(&name))
}

/// Standalone cache-operation parameters are not render/load options.
/// Scope them to the exact function so other surfaces retain option coverage.
pub fn operation_parameter(surface: Surface, item: &str, name: &str) -> bool {
    match (surface, item) {
        (Surface::C, "ggtts_prefetch_steer") => ["url", "cache_dir", "offline", "path"].contains(&name),
        (Surface::Dart, "prefetchSteer") => ["url", "cacheDir", "offline"].contains(&name),
        // `ggtts_configure` (#830) takes an options document and hands back its report.
        (Surface::C, "ggtts_configure") => name == "report",
        // Experimental adaptive planning takes an operation-scoped clock and
        // opening preference, not a shared render-document option yet.
        (Surface::C, "ggtts_render_opts_adaptive_cancellable") => {
            ["cancel_id", "clock_id", "opening_ceiling"].contains(&name)
        }
        (Surface::C, "ggtts_render_opts_timing_cancellable") => [
            "handle",
            "text",
            "options_json",
            "token",
            "on_timing",
            "timing_user",
            "on_piece",
            "piece_user",
        ]
        .contains(&name),
        (Surface::C, "ggtts_render_opts_progress_cancellable") => {
            ["on_progress", "progress_user"].contains(&name)
                || operation_parameter(Surface::C, "ggtts_render_opts_timing_cancellable", name)
        }
        (Surface::Dart, "renderStream") => name == "onProgress",
        (Surface::Dart, "renderBoundaryStream") => ["adaptiveClock", "openingCeiling"].contains(&name),
        // Book paths and cancellation handles identify this operation's inputs and output.
        (Surface::C, "ggtts_book_render_offline_cancellable") => ["epub_path", "out_dir", "cancel_id"].contains(&name),
        (Surface::C, "ggtts_book_export_cancellable") => ["work_dir", "output_path", "cancel_id"].contains(&name),
        (Surface::Dart, "renderBookOffline") => ["epubPath", "outputDirectory"].contains(&name),
        (Surface::Dart, "exportBookOffline") => ["workDirectory", "outputPath"].contains(&name),
        (Surface::C, "ggtts_adaptive_enable_boundary_prefetch") => name == "id",
        _ => false,
    }
}

#[test]
fn prefetch_exemptions_do_not_hide_other_parameters() {
    assert!(operation_parameter(Surface::C, "ggtts_prefetch_steer", "url"));
    assert!(operation_parameter(Surface::Dart, "prefetchSteer", "offline"));
    assert!(!operation_parameter(Surface::Dart, "renderEvidence", "offline"));
    assert!(!operation_parameter(Surface::Dart, "prefetchSteer", "newOption"));
    assert!(!operation_parameter(Surface::C, "ggtts_render_opts", "url"));
    assert!(operation_parameter(Surface::C, "ggtts_configure", "report"));
    assert!(!operation_parameter(Surface::C, "ggtts_configure", "threads"));
    assert!(operation_parameter(
        Surface::C,
        "ggtts_render_opts_adaptive_cancellable",
        "opening_ceiling"
    ));
    assert!(!operation_parameter(
        Surface::C,
        "ggtts_render_opts_cancellable",
        "opening_ceiling"
    ));
    for name in ["on_timing", "timing_user", "on_piece", "piece_user"] {
        assert!(operation_parameter(
            Surface::C,
            "ggtts_render_opts_timing_cancellable",
            name
        ));
    }
    assert!(!operation_parameter(
        Surface::C,
        "ggtts_render_opts_timing_cancellable",
        "invented_option"
    ));
    assert!(operation_parameter(
        Surface::C,
        "ggtts_render_opts_progress_cancellable",
        "on_progress"
    ));
    assert!(!operation_parameter(
        Surface::C,
        "ggtts_render_opts_timing_cancellable",
        "on_progress"
    ));
    assert!(operation_parameter(Surface::Dart, "renderStream", "onProgress"));
    assert!(!operation_parameter(
        Surface::Dart,
        "renderBoundaryStream",
        "onProgress"
    ));
    assert!(operation_parameter(Surface::Dart, "renderBookOffline", "epubPath"));
    assert!(!operation_parameter(Surface::Dart, "renderBookOffline", "newOption"));
}

/// The spellings in `found` that no row of `table` has and that are not listed as not options.
pub fn missing(table: &[Descriptor], surface: Surface, found: &[String]) -> Vec<String> {
    found
        .iter()
        .filter(|name| !known(table, surface, name))
        .cloned()
        .collect()
}

/// The text between `start` and the first `end` after it.
pub fn between<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
    let i = text.find(start).unwrap_or_else(|| panic!("{start:?} not found")) + start.len();
    let j = text[i..]
        .find(end)
        .unwrap_or_else(|| panic!("{end:?} not found after {start:?}"));
    &text[i..i + j]
}

/// Every occurrence of the text between `start` and `end`.
pub fn all_between<'a>(text: &'a str, start: &str, end: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(start) {
        let after = &rest[i + start.len()..];
        let j = after
            .find(end)
            .unwrap_or_else(|| panic!("{end:?} not found after {start:?}"));
        out.push(&after[..j]);
        rest = &after[j..];
    }
    out
}

/// Splits a parameter list at the commas outside brackets.
pub fn split_params(list: &str) -> Vec<&str> {
    let (mut depth, mut start, mut out) = (0i32, 0, Vec::new());
    for (i, c) in list.char_indices() {
        match c {
            '(' | '[' | '<' | '{' => depth += 1,
            ')' | ']' | '>' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&list[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&list[start..]);
    out.into_iter().map(str::trim).filter(|p| !p.is_empty()).collect()
}

/// A parameter's name: Python and Kotlin `name: Type = default`, pyo3 `name=default`, C `type *name`.
pub fn param_name(p: &str) -> String {
    let p = p.split(['=', ':']).next().unwrap().trim();
    let last = p
        .rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
        .find(|s| !s.is_empty())
        .unwrap();
    last.to_string()
}

pub fn names(list: &str) -> Vec<String> {
    split_params(list)
        .into_iter()
        .map(param_name)
        .filter(|n| n != "self")
        .collect()
}

pub fn flags(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    for (i, _) in text.match_indices('-') {
        if i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'-') {
            continue;
        }
        let end = text[i..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .map_or(text.len(), |j| i + j);
        let token = &text[i..end];
        let long = token.starts_with("--") && token.len() > 2 && token.as_bytes()[2].is_ascii_lowercase();
        let short = token.len() == 2 && token.as_bytes()[1].is_ascii_lowercase();
        if (long || short) && !out.iter().any(|f| f == token) {
            out.push(token.to_string());
        }
    }
    out
}

pub fn render_flags() -> Vec<String> {
    let src = read("crates/ggtts-cli/src/bin/ggtts-render.rs");
    let usage = between(&src, "const USAGE: &str = \"", "\";");
    let instruments = read("crates/ggtts-instruments/src/config.rs");
    let names = between(&instruments, "pub const NAMES", "];");
    let mut out = flags(usage);
    for f in flags(names) {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    let main = between(&src, "fn main() -> ExitCode {", "\n}\n");
    for f in flags(main)
        .into_iter()
        .filter(|f| ["--version", "--help", "-h", "--models"].contains(&f.as_str()))
    {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

pub fn python_names() -> Vec<String> {
    let py = read("crates/ggtts-py/python/ggtts/__init__.py");
    let mut out = names(between(&py, "\ndef load(", ") -> TTS:"));
    for method in ["def render(", "def render_stream(", "def stream("] {
        out.extend(names(between(&py, method, ") ->")));
    }
    let native = read("crates/ggtts-py/src/python.rs");
    out.extend(names(&load_signature(&native)));
    out.sort();
    out.dedup();
    out
}

pub fn c_names() -> Vec<String> {
    let h = read("crates/ggtts-ffi/include/ggtts.h");
    let settings = between(&h, "typedef struct ggtts_settings {", "} ggtts_settings;");
    let mut out: Vec<String> = settings
        .split(';')
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .map(param_name)
        .collect();
    out.extend(names(between(&h, "int32_t ggtts_load_with(", ");")));
    out.extend(names(between(&h, "int32_t ggtts_render(", ");")));
    out.extend(names(between(&h, "int32_t ggtts_load_opts(", ");")));
    out.extend(names(between(&h, "int32_t ggtts_load_opts_with_progress(", ");")));
    out.extend(names(between(&h, "int32_t ggtts_load_opts_cancellable(", ");")));
    out.extend(names(between(&h, "int32_t ggtts_render_opts(", ");")));
    out.extend(names(between(&h, "int32_t ggtts_cancel_new(", ");")));
    out.extend(names(between(&h, "int32_t ggtts_cancel_signal(", ");")));
    out.extend(names(between(&h, "int32_t ggtts_cancel_free(", ");")));
    out.extend(names(between(&h, "int32_t ggtts_render_opts_cancellable(", ");")));
    out.extend(names(between(
        &h,
        "int32_t ggtts_render_opts_timing_cancellable(",
        ");",
    )));
    let progress = "ggtts_render_opts_progress_cancellable";
    out.extend(
        names(between(&h, &format!("int32_t {progress}("), ");"))
            .into_iter()
            .filter(|name| !operation_parameter(Surface::C, progress, name)),
    );
    out.extend(names(between(
        &h,
        "int32_t ggtts_render_opts_boundaries_cancellable(",
        ");",
    )));
    out.extend(names(between(&h, "int32_t ggtts_render_stream_evidence(", ");")));
    out.extend(names(between(&h, "int32_t ggtts_render_document_evidence(", ");")));
    out.extend(names(between(&h, "int32_t ggtts_capabilities(", ");")));
    out.extend(names(between(&h, "void ggtts_string_free(", ");")));
    out.sort();
    out.dedup();
    out
}

pub fn kotlin_names() -> Vec<String> {
    let kt = read("android/ggtts/src/main/kotlin/ggtts/Ggtts.kt");
    let class = between(&kt, "class Ggtts private constructor", "\n}\n");
    let mut out = Vec::new();
    for list in all_between(class, "fun load(", "): Ggtts") {
        out.extend(names(list));
    }
    out.extend(names(between(class, "fun render(", "): Pcm")));
    // The evidence bridge is public to binding conformance even though its arguments are JNI plumbing, not options.
    out.extend(
        kotlin_entries(&kt)
            .into_iter()
            .filter(|entry| entry.item == "renderStreamEvidence")
            .flat_map(|entry| entry.names),
    );
    out.sort();
    out.dedup();
    out
}

pub fn dart_names() -> Vec<String> {
    let mut out: Vec<String> = dart_entries(&read("apps/flutter/lib/ggtts.dart"))
        .into_iter()
        .flat_map(|entry| {
            let item = entry.item;
            entry
                .names
                .into_iter()
                .filter(move |name| !operation_parameter(Surface::Dart, &item, name))
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

pub fn surfaces() -> Vec<(Surface, Vec<String>)> {
    vec![
        (Surface::Flag, render_flags()),
        (Surface::Python, python_names()),
        (Surface::C, c_names()),
        (Surface::Kotlin, kotlin_names()),
        (Surface::Dart, dart_names()),
    ]
}

/// One line of a binding surface snapshot: the surface, the function or struct, and its parameter or field names.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub surface: Surface,
    pub item: String,
    pub names: Vec<String>,
}

impl Entry {
    pub fn line(&self) -> String {
        let s = match self.surface {
            Surface::Flag => "flag",
            Surface::Python => "python",
            Surface::C => "c",
            Surface::Kotlin => "kotlin",
            Surface::Dart => "dart",
        };
        if self.names.is_empty() {
            format!("{s} {}:", self.item)
        } else {
            format!("{s} {}: {}", self.item, self.names.join(", "))
        }
    }
}

/// `load`'s parameter list in `python.rs` (its source text): its `#[pyo3(signature = (engine...))]`, the one that
/// starts with `engine` (the render methods have signatures of their own).
pub fn load_signature(src: &str) -> String {
    format!("engine{}", between(src, "#[pyo3(signature = (engine", "))]"))
}

/// The pyo3 functions of `python.rs` (its source text): `load`'s `#[pyo3(signature = ...)]`, and the parameters of the
/// engine's `render` and `render_stream` methods (less `self` and the interpreter token `py`).
pub fn pyo3_entries(src: &str) -> Vec<Entry> {
    let mut out = vec![Entry {
        surface: Surface::Python,
        item: "load".into(),
        names: names(&load_signature(src)),
    }];
    for f in ["render", "render_stream"] {
        let params = between(src, &format!("    fn {f}"), ") ->");
        let params = &params[params.find('(').expect("a parameter list") + 1..];
        out.push(Entry {
            surface: Surface::Python,
            item: f.into(),
            names: names(params).into_iter().filter(|n| n != "py").collect(),
        });
    }
    out
}

/// `ggtts.h` (its text): the `ggtts_settings` struct's fields, then every exported function in header order.
pub fn header_entries(h: &str) -> Vec<Entry> {
    let mut text = String::new();
    let mut rest = h;
    while let Some(i) = rest.find("/*") {
        text.push_str(&rest[..i]);
        let j = rest[i..].find("*/").expect("a closed comment");
        rest = &rest[i + j + 2..];
    }
    text.push_str(rest);
    let settings = between(&text, "typedef struct ggtts_settings {", "} ggtts_settings;");
    let mut out = vec![Entry {
        surface: Surface::C,
        item: "ggtts_settings".into(),
        names: settings
            .split(';')
            .map(str::trim)
            .filter(|f| !f.is_empty())
            .map(param_name)
            .collect(),
    }];
    let body = text.replace(settings, "");
    for statement in body.split(';').map(str::trim) {
        let statement = statement
            .lines()
            .filter(|l| !l.trim_start().starts_with('#'))
            .collect::<Vec<_>>()
            .join(" ");
        let Some(open) = statement.find('(') else {
            continue;
        };
        if statement.trim_start().starts_with("typedef") || statement.contains('}') {
            continue;
        }
        let name = param_name(&statement[..open]);
        if !name.starts_with("ggtts_") {
            continue;
        }
        let close = statement.rfind(')').expect("a closed parameter list");
        let params: Vec<String> = names(&statement[open + 1..close])
            .into_iter()
            .filter(|n| n != "void")
            .collect();
        out.push(Entry {
            surface: Surface::C,
            item: name,
            names: params,
        });
    }
    out
}

/// `Ggtts.kt` (its text): every `external fun`, with its parameters.
pub fn kotlin_entries(kt: &str) -> Vec<Entry> {
    all_between(kt, "external fun ", ")")
        .into_iter()
        .map(|decl| {
            let open = decl.find('(').expect("a parameter list");
            Entry {
                surface: Surface::Kotlin,
                item: decl[..open].trim().to_string(),
                names: names(&decl[open + 1..]),
            }
        })
        .collect()
}

/// The closing parenthesis for an opening parenthesis, accounting for nested callback types.
fn matching_paren_close(src: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (offset, c) in src[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + offset);
                }
            }
            _ => {}
        }
    }
    None
}

/// Remove only the outer named-parameter braces; retain nested defaults and literals.
fn dart_parameter_names(list: &str) -> Vec<String> {
    let mut stack: Vec<char> = Vec::new();
    let mut group_start = None;
    let mut group_end = None;
    let mut quote = None;
    let mut escaped = false;
    for (i, ch) in list.char_indices() {
        if let Some(delimiter) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == delimiter {
                quote = None;
            }
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            continue;
        }
        if ch == '{' && stack.is_empty() && group_start.is_none() {
            let before = list[..i].trim_end();
            if before.is_empty() || before.ends_with(',') {
                group_start = Some(i);
            }
        }
        match ch {
            '(' | '[' | '<' | '{' => stack.push(ch),
            ')' | ']' | '>' | '}' => {
                let expected = match ch {
                    ')' => '(',
                    ']' => '[',
                    '>' => '<',
                    _ => '{',
                };
                if stack.last() == Some(&expected) {
                    stack.pop();
                    if ch == '}' && stack.is_empty() && group_start.is_some() {
                        group_end = Some(i);
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    if let (Some(start), Some(end)) = (group_start, group_end) {
        let mut flattened = list.to_owned();
        flattened.remove(end);
        flattened.remove(start);
        names(&flattened)
    } else {
        names(list)
    }
}

/// The public constructor and methods of the Dart Ggtts binding, in source order.
pub fn dart_entries(src: &str) -> Vec<Entry> {
    let class = between(src, "class Ggtts {", "\n}\n");
    let mut out = Vec::new();
    let mut lines = class.lines().peekable();
    while let Some(line) = lines.next() {
        if !line.starts_with("  ") || line.starts_with("   ") {
            continue;
        }
        let mut decl = line.trim().to_string();
        if decl.starts_with("//") || decl.starts_with("final ") {
            continue;
        }
        let Some(open) = decl.find('(') else { continue };
        while matching_paren_close(&decl, open).is_none() {
            let Some(next) = lines.next() else {
                panic!("unclosed Dart declaration: {decl}")
            };
            decl.push_str(next.trim());
        }
        let close = matching_paren_close(&decl, open).unwrap();
        let item = param_name(&decl[..open]);
        if item.starts_with('_') {
            continue;
        }
        out.push(Entry {
            surface: Surface::Dart,
            item,
            names: dart_parameter_names(&decl[open + 1..close]),
        });
    }
    out
}

#[test]
fn dart_reader_finds_named_parameters_after_nested_callbacks() {
    let src = "class Ggtts {\n  void renderBoundaryStream(\n    bool Function(Pcm, bool provisional) onPiece,\n    bool Function(Boundary) onBoundary, {\n    required int cancellationToken,\n    void Function(int frames, int? rate)? onEventEntry,\n    void Function()? onEventExit,\n  }) {}\n}\n";
    assert_eq!(
        dart_entries(src)[0].line(),
        "dart renderBoundaryStream: onPiece, onBoundary, cancellationToken, onEventEntry, onEventExit"
    );
}

#[test]
fn dart_reader_finds_named_only_and_nested_default_map_parameters() {
    let src = r#"class Ggtts {
  void namedOnly({int first = 1, Map<String, Object> options = const {'key': {'nested': 1}, 'literal': 'a,{b}'}, int last = 2}) {}
}
"#;
    assert_eq!(dart_entries(src)[0].line(), "dart namedOnly: first, options, last");
}

#[test]
fn dart_reader_keeps_nested_callback_types_inside_parameter() {
    let src = "class Ggtts {\n  void renderStream(\n    int handle,\n    String text,\n    Map<String, Object?>? options,\n    bool Function(Pcm) onPiece,\n  ) {}\n}\n";
    let entries = dart_entries(src);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].line(), "dart renderStream: handle, text, options, onPiece");
}

#[test]
fn dart_reader_finds_new_public_calls_and_parameters() {
    let src = read("apps/flutter/lib/ggtts.dart");
    let before = dart_entries(&src);
    let planted = src.replacen(
        "class Ggtts {",
        "class Ggtts {\n  int added(int handle, String text) => 0;",
        1,
    );
    assert_ne!(src, planted);
    let after = dart_entries(&planted);
    assert_eq!(after.len(), before.len() + 1);
    assert!(after.iter().any(|e| e.line() == "dart added: handle, text"));
}

#[test]
fn a_planted_c_timing_parameter_still_fails_the_operation_coverage_check() {
    let src = read("crates/ggtts-ffi/include/ggtts.h");
    let planted = src.replacen(
        "ggtts_piece_fn on_piece, void *piece_user);",
        "ggtts_piece_fn on_piece, void *piece_user, int invented_option);",
        1,
    );
    assert_ne!(src, planted, "the C timing parameter plant applies");
    let entry = header_entries(&planted)
        .into_iter()
        .find(|entry| entry.item == "ggtts_render_opts_timing_cancellable")
        .expect("the C operations reader sees the timing entry point");
    let unexplained: Vec<String> = entry
        .names
        .into_iter()
        .filter(|name| {
            !known(ggtts_core::options::TABLE, Surface::C, name)
                && !operation_parameter(Surface::C, "ggtts_render_opts_timing_cancellable", name)
        })
        .collect();
    assert_eq!(unexplained, ["invented_option"]);
}

/// The binding surfaces as they are in the tree.
pub fn binding_entries() -> Vec<Entry> {
    let mut out = pyo3_entries(&read("crates/ggtts-py/src/python.rs"));
    out.extend(header_entries(&read("crates/ggtts-ffi/include/ggtts.h")));
    out.extend(kotlin_entries(&read("android/ggtts/src/main/kotlin/ggtts/Ggtts.kt")));
    out.extend(dart_entries(&read("apps/flutter/lib/ggtts.dart")));
    out
}
