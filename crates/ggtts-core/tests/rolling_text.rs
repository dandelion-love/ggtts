use ggtts_core::rolling_text::RollingText;
use ggtts_core::text::{chunk, PlannedChunk};

fn collect(text: &str, ceiling: usize) -> Vec<PlannedChunk> {
    let mut cursor = RollingText::new(ggtts_qwen3_tts::PROFILE, text);
    let mut out = Vec::new();
    while cursor.has_more() {
        out.push(cursor.next(ceiling, None).unwrap().unwrap());
    }
    out
}

#[test]
fn fixed_ceiling_matches_established_chunker_on_representative_text() {
    let profile = ggtts_qwen3_tts::PROFILE;
    for text in [
        "今日天氣好好，我哋出去行下。然後返屋企。",
        "One, two, three, four.",
        "甲，乙，，丙。",
        "一段好長好長好長好長好長好長嘅文字",
        "𠮷野家，e\u{301}lan。👩🏽‍💻說話。",
    ] {
        for ceiling in [5, 12, 45] {
            let expected = chunk(&profile, text, ceiling).unwrap();
            let actual: Vec<_> = collect(text, ceiling).into_iter().map(|c| (c.text, c.punct)).collect();
            let expected: Vec<_> = expected
                .into_iter()
                .map(|(body, mark)| (format!("{body}{mark}"), mark))
                .collect();
            assert_eq!(actual, expected, "text={text:?} ceiling={ceiling}");
        }
    }
}

#[test]
fn cursor_handles_large_unbroken_text_without_planning_it_all() {
    let text = "字".repeat(1_000_000);
    let mut cursor = RollingText::new(ggtts_qwen3_tts::PROFILE, &text);
    let first = cursor.next(12, None).unwrap().unwrap();
    assert_eq!(first.text.chars().count(), 12);
    assert!(!first.last_in_para && cursor.has_more());
    let next = cursor.next(5, None).unwrap().unwrap();
    assert_eq!(next.text.chars().count(), 5);
}

#[test]
fn paragraph_boundaries_and_leading_punctuation_are_preserved() {
    let chunks = collect("（你好）！\n世界。", 45);
    assert_eq!(
        chunks.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(),
        ["（你好）！", "世界。"]
    );
    assert_eq!(
        chunks.iter().map(|x| (x.para, x.last_in_para)).collect::<Vec<_>>(),
        [(0, true), (1, true)]
    );
}

#[test]
fn small_adversarial_inputs_match_existing_chunker() {
    let alphabet = ['甲', '乙', '，', '。', '！', ' ', ','];
    for sentence_split in [false, true] {
        let mut profile = ggtts_qwen3_tts::PROFILE;
        profile.split_at_sentence_end = sentence_split;
        for len in 1..=5u32 {
            for mut k in 0..alphabet.len().pow(len) {
                let mut text = String::new();
                for _ in 0..len {
                    text.push(alphabet[k % alphabet.len()]);
                    k /= alphabet.len();
                }
                for ceiling in [1, 2, 3, 5] {
                    let expected = chunk(&profile, &text, ceiling)
                        .map(|v| v.into_iter().map(|(b, m)| (format!("{b}{m}"), m)).collect::<Vec<_>>());
                    let mut cursor = RollingText::new(profile, &text);
                    let mut actual = Vec::new();
                    let mut failure = None;
                    loop {
                        match cursor.next(ceiling, None) {
                            Ok(Some(c)) => actual.push((c.text, c.punct)),
                            Ok(None) => break,
                            Err(e) => {
                                failure = Some(e);
                                break;
                            }
                        }
                    }
                    match expected {
                        Ok(ref expected) => assert!(failure.is_none() && &actual == expected, "text={text:?} ceiling={ceiling} split={sentence_split} actual={actual:?} err={failure:?} expected={expected:?}"),
                        Err(_) => assert!(failure.is_some(), "text={text:?} ceiling={ceiling} split={sentence_split} actual={actual:?}"),
                    }
                }
            }
        }
    }
}

#[test]
fn natural_opening_matches_existing_planner() {
    use ggtts_core::text::first_chunks;
    let alphabet = ['甲', '乙', '，', '。', ' '];
    for len in 1..=5u32 {
        for mut k in 0..alphabet.len().pow(len) {
            let mut text = String::new();
            for _ in 0..len {
                text.push(alphabet[k % alphabet.len()]);
                k /= alphabet.len();
            }
            for (ceiling, opening) in [(3, 1), (4, 2), (5, 3)] {
                let mut profile = ggtts_qwen3_tts::PROFILE;
                profile.first_chunk_ceiling = opening;
                let expected = first_chunks(&profile, text.trim(), ceiling)
                    .map(|v| v.into_iter().map(|(b, m)| (format!("{b}{m}"), m)).collect::<Vec<_>>());
                let mut cursor = RollingText::new(profile, &text);
                let mut actual = Vec::new();
                let mut failure = false;
                loop {
                    match cursor.next(ceiling, actual.is_empty().then_some(opening)) {
                        Ok(Some(c)) => actual.push((c.text, c.punct)),
                        Ok(None) => break,
                        Err(_) => {
                            failure = true;
                            break;
                        }
                    }
                }
                match expected {
                    Ok(expected) => assert!(
                        !failure && actual == expected,
                        "{text:?} {ceiling} {opening}: {actual:?} != {expected:?}"
                    ),
                    Err(_) => assert!(failure || text.trim().is_empty()),
                }
            }
        }
    }
}

#[test]
fn punctuation_run_is_retained_without_losing_following_speech() {
    let text = format!("甲{}乙。", "，".repeat(100_000));
    let now = std::time::Instant::now();
    let chunks = collect(&text, 45);
    eprintln!("long punctuation planning: {:?}", now.elapsed());
    assert_eq!(chunks.iter().map(|c| c.text.as_str()).collect::<String>(), text);
}

#[test]
fn low_reserve_prefers_natural_boundaries_beyond_opening() {
    let mut cursor = RollingText::new(ggtts_qwen3_tts::PROFILE, "甲，甲，甲，甲，甲，甲。尾巴。");
    let mut chunks = Vec::new();
    while let Some(chunk) = cursor.next(7, Some(2)).unwrap() {
        chunks.push(chunk.text);
    }
    assert_eq!(chunks.concat(), "甲，甲，甲，甲，甲，甲。尾巴。");
    assert!(chunks.len() >= 3);
    assert!(chunks
        .iter()
        .take(chunks.len() - 1)
        .all(|text| text.ends_with('，') || text.ends_with('。')));
}

#[test]
fn changing_choices_preserve_text_and_marks() {
    let profile = ggtts_qwen3_tts::PROFILE;
    let alphabet = ['甲', '𠮷', '，', '。', ' ', '\u{301}'];
    for len in 1..=5u32 {
        for mut k in 0..alphabet.len().pow(len) {
            let mut text = String::new();
            for _ in 0..len {
                text.push(alphabet[k % alphabet.len()]);
                k /= alphabet.len();
            }
            let expected = chunk(&profile, text.trim(), 5)
                .map(|v| v.into_iter().map(|(b, m)| format!("{b}{m}")).collect::<String>());
            let mut cursor = RollingText::new(profile, &text);
            let mut actual = String::new();
            let mut failed = false;
            let mut i = 0;
            loop {
                let (ceiling, opening) = if i % 2 == 0 { (5, Some(2)) } else { (3, None) };
                match cursor.next(ceiling, opening) {
                    Ok(Some(c)) => {
                        actual.push_str(&c.text);
                        i += 1;
                    }
                    Ok(None) => break,
                    Err(_) => {
                        failed = true;
                        break;
                    }
                }
            }
            match expected {
                Ok(ref expected) => assert!(
                    !failed && &actual == expected,
                    "{text:?}: {actual:?} != {expected:?}, failed={failed}"
                ),
                Err(_) => {}
            }
        }
    }
}

#[test]
fn long_marks_with_spaces_match_existing_punctuation_rules() {
    let profile = ggtts_qwen3_tts::PROFILE;
    for text in [
        format!("甲{}乙。", "， ".repeat(2_000)),
        format!("{}甲。", "， ".repeat(2_000)),
    ] {
        let expected =
            chunk(&profile, &text, 45).map(|v| v.into_iter().map(|(b, m)| (format!("{b}{m}"), m)).collect::<Vec<_>>());
        let mut cursor = RollingText::new(profile, &text);
        let mut actual = Vec::new();
        let mut failure = false;
        loop {
            match cursor.next(45, None) {
                Ok(Some(c)) => actual.push((c.text, c.punct)),
                Ok(None) => break,
                Err(_) => {
                    failure = true;
                    break;
                }
            }
        }
        match expected {
            Ok(expected) => assert!(!failure && actual == expected),
            Err(_) => assert!(failure),
        }
    }
}
