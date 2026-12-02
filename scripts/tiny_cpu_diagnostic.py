#!/usr/bin/env python3
"""Narrow one isolated job's copy of the tiny-model test, retaining assertions.

The normal CI test and its full eight-text cases are never changed. The diagnostic
job runs in its own checkout, verifies fixtures separately, then applies this
selection before building. Fail closed if the source shape drifts.
"""
from pathlib import Path

PATH = Path('crates/ggtts-qwen3-tts/tests/tiny_model.rs')
START = 'fn stream_cases() -> Vec<StreamCase> {'
END = '\n/// The largest difference'
LOOP = '    for (name, text) in texts() {\n        let codes = tiny_codes(&mut engine, &text);'
DEFAULT = '(Context::Prefix, DEFAULT_EVERY, DEFAULT_HOLD, Expect::Identical)'
ASSERTION = 'assert!(failures.is_empty(), "{}", failures.join("\\n"));'
TEST_START = 'fn the_stream_is_the_batch_decode_on_the_tiny_model() {'
TEST_END = "/// The carried stream's tolerance on the 8 CPU golden fixtures"
CASES = '''fn stream_cases() -> Vec<StreamCase> {
    use ggtts_qwen3_tts::stream::{Context, DEFAULT_EVERY, DEFAULT_HOLD};
    vec![
        (Context::Prefix, DEFAULT_EVERY, DEFAULT_HOLD, Expect::Identical),
        (Context::Prefix, DEFAULT_EVERY, 8, Expect::Beyond(0)),
        (Context::NewFramesOnly, DEFAULT_EVERY, DEFAULT_HOLD, Expect::Beyond(0)),
    ]
}
'''

def select(source):
    if any(source.count(x) != 1 for x in (START, END, LOOP, DEFAULT)) or source.count(ASSERTION) < 1:
        raise ValueError('unexpected tiny-model source; refusing diagnostic')
    if source.count(TEST_START) != 1 or source.count(TEST_END) != 1:
        raise ValueError('unexpected identity test boundaries')
    body = source[source.index(TEST_START):source.index(TEST_END)]
    if body.count(LOOP) != 1 or body.count(ASSERTION) != 1:
        raise ValueError('identity test assertion changed')
    begin = source.index(START)
    end = source.index(END, begin)
    selected = source[:begin] + CASES + source[end:]
    chosen_loop = ('    let wanted = std::env::var("GGTTS_TINY_DIAGNOSTIC_TEXT").unwrap_or_else(|_| "bus".into());\n'
                   '    let mut selected_texts = 0;\n'
                   '    for (name, text) in texts() {\n'
                   '        if name != wanted { continue; }\n'
                   '        selected_texts += 1;\n'
                   '        let codes = tiny_codes(&mut engine, &text);')
    selected = selected.replace(LOOP, chosen_loop, 1)
    start = selected.index(TEST_START)
    end = selected.index(TEST_END, start)
    body = selected[start:end].replace(ASSERTION, 'assert_eq!(selected_texts, 1, "no diagnostic fixture matched exactly once");\n    ' + ASSERTION, 1)
    return selected[:start] + body + selected[end:]

if __name__ == '__main__':
    original = PATH.read_text(encoding='utf-8')
    PATH.write_text(select(original), encoding='utf-8')
