//! Text in scripts with spaces between words is split between words (#1390).
use ggtts_core::engines::{KITTEN_TTS_2_PROFILE, QWEN3_TTS_PROFILE, VOXCPM_PROFILE};
use ggtts_core::profile::Profile;
use ggtts_core::rolling_text::RollingText;
use ggtts_core::text::{chunk, plan};

const ENGLISH: &str = "The harbour was quiet when the first ferry left, and nobody on the pier noticed the old man \
with the camera. He had walked from Mr. Lam's shop at 5.30 a.m. and carried one roll of film. By the time the sun \
rose, he had taken 36 pictures; only one of them was sharp.";

fn texts(profile: &Profile, text: &str, ceiling: usize) -> Vec<String> {
    chunk(profile, text, ceiling)
        .unwrap()
        .into_iter()
        .map(|(body, mark)| format!("{body}{mark}"))
        .collect()
}

#[test]
fn the_sentence_a_phone_cut_inside_a_word_is_one_piece() {
    let text = "This is a test of the ggtts android application in English.";
    assert_eq!(texts(&QWEN3_TTS_PROFILE, text, 45), [text]);
}

#[test]
fn every_piece_is_whole_words_of_the_text_at_any_ceiling() {
    let russian = "Гавань была тихой, когда ушёл первый паром, и никто на пристани не заметил старика с камерой. \
        Он пришёл из магазина в пять тридцать утра и нёс одну катушку плёнки.";
    let korean = "첫 배가 떠날 때 항구는 조용했고, 부두에 있던 누구도 카메라를 든 노인을 알아보지 못했다. 그는 필름 한 통을 들고 \
        새벽에 가게에서 걸어왔다.";
    for profile in [QWEN3_TTS_PROFILE, VOXCPM_PROFILE, KITTEN_TTS_2_PROFILE] {
        for text in [ENGLISH, russian, korean] {
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            for ceiling in 8..=80 {
                let pieces = texts(&profile, &text, ceiling);
                assert_eq!(pieces.join(" "), text, "at {ceiling}");
                // About ten seconds of speech at most.
                assert!(
                    pieces.iter().all(|p| p.chars().count() <= 120),
                    "at {ceiling}: {pieces:?}"
                );
            }
        }
    }
}

#[test]
fn a_sentence_end_wins_over_a_comma_and_a_comma_over_a_space() {
    let pieces = texts(&QWEN3_TTS_PROFILE, ENGLISH, 45);
    assert_eq!(
        pieces,
        [
            "The harbour was quiet when the first ferry left, and nobody on the pier noticed the old man with the camera.",
            "He had walked from Mr. Lam's shop at 5.30 a.m. and carried one roll of film.",
            "By the time the sun rose, he had taken 36 pictures; only one of them was sharp.",
        ]
    );
    let german = "Als die erste Faehre den Hafen verliess und niemand am Pier den alten Mann mit der Kamera \
                  bemerkte, ging er langsam zurueck zu dem kleinen Laden, in dem er seit vielen Jahren arbeitete.";
    let pieces = texts(&QWEN3_TTS_PROFILE, german, 45);
    assert_eq!(pieces.len(), 2);
    assert!(pieces[0].ends_with("bemerkte,"), "{pieces:?}");
}

#[test]
fn marks_end_their_chunk_and_pause_like_the_full_width_ones() {
    let chunks = plan(&QWEN3_TTS_PROFILE, &[ENGLISH.into()], 45).unwrap();
    assert_eq!(
        chunks.iter().map(|c| c.punct.as_str()).collect::<Vec<_>>(),
        [".", ".", "."]
    );
    assert!(chunks.iter().all(|c| c.boundary(&QWEN3_TTS_PROFILE).sentence_end));
    for (ascii, wide) in [
        (".", "。"),
        ("!", "！"),
        ("?", "？"),
        (",", "，"),
        (";", "；"),
        (":", "："),
        (".\"", "。"),
    ] {
        assert_eq!(
            QWEN3_TTS_PROFILE.pause_s(ascii),
            QWEN3_TTS_PROFILE.pause_s(wide),
            "{ascii}"
        );
    }
}

#[test]
fn dots_inside_a_sentence_do_not_end_it() {
    // As a cloned voice reads: a chunk for every sentence.
    let close = Profile {
        split_at_sentence_end: true,
        ..QWEN3_TTS_PROFILE
    };
    for whole in [
        "1. Buy milk today.",
        "The U.S. Army base is near.",
        "Some cities, e.g. London, are old.",
        "At 5.30 a.m. Lam left.",
    ] {
        assert_eq!(texts(&close, whole, 45), [whole]);
    }
    assert_eq!(
        texts(&close, "It was 1997. We left. 2. Buy milk.", 45),
        ["It was 1997.", "We left.", "2. Buy milk."]
    );
}

#[test]
fn a_word_longer_than_the_ceiling_and_marks_alone_still_plan() {
    let long = format!("see {} now", "a".repeat(400));
    assert_eq!(
        texts(&QWEN3_TTS_PROFILE, &long, 45).concat().replace(' ', ""),
        long.replace(' ', "")
    );
    let dots = format!("{ENGLISH} . . .");
    assert!(texts(&QWEN3_TTS_PROFILE, &dots, 45)
        .last()
        .unwrap()
        .ends_with("sharp. . . ."));
}

#[test]
fn an_english_word_in_a_chinese_sentence_is_not_cut() {
    let text = "我哋今日喺寫字樓開會嗰陣討論咗好耐關於點樣喺手機上面安裝同埋設定呢個Application嘅問題";
    let pieces = texts(&QWEN3_TTS_PROFILE, text, 40);
    assert_eq!(pieces.concat(), text);
    assert!(pieces.iter().any(|p| p.contains("Application")), "{pieces:?}");
}

#[test]
fn the_live_planners_split_between_words_too() {
    let text = ENGLISH.split_whitespace().collect::<Vec<_>>().join(" ");
    for opening in [None, Some(8), Some(20)] {
        for ceiling in [12, 20, 45] {
            let mut cursor = RollingText::new(QWEN3_TTS_PROFILE, &text);
            let mut pieces = Vec::new();
            while let Some(chunk) = cursor.next(ceiling, opening).unwrap() {
                pieces.push(chunk);
            }
            assert_eq!(
                pieces.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" "),
                text
            );
            assert_eq!(pieces.iter().filter(|c| c.last_in_para).count(), 1);
            if opening.is_none() {
                let whole = texts(&QWEN3_TTS_PROFILE, &text, ceiling);
                assert_eq!(pieces.iter().map(|c| c.text.clone()).collect::<Vec<_>>(), whole);
            }
        }
    }
    // A paragraph that fits one chunk has no opening to cut.
    let short = ["Hello, this is a short test.".to_string()];
    let mut rolling = RollingText::new(QWEN3_TTS_PROFILE, &short[0]);
    let only = rolling.next(45, Some(4)).unwrap().unwrap();
    assert_eq!((only.text.as_str(), only.last_in_para), (short[0].as_str(), true));
    // A phone's rate: the plan opens early, at a mark.
    let live = Profile {
        balance_rows: 4,
        balance_opening: 12,
        stream_rate: ggtts_qwen3_tts::BATCH_STREAM_RATE,
        ..QWEN3_TTS_PROFILE
    };
    let chunks = plan(&live, &[text.clone(), text.clone()], 45).unwrap();
    let first: Vec<_> = chunks.iter().filter(|c| c.para == 0).map(|c| c.text.as_str()).collect();
    assert_eq!(first.join(" "), text);
    assert!(
        first.len() > 1 && first.iter().all(|c| c.ends_with(['.', ',', ';'])),
        "{first:?}"
    );
}
