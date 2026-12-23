//! The VoxCPM profile judges silence against an absolute floor (`Profile::silence_floor`) as well as by the speech
//! span. The span is measured against the draw's own loudest frame, so a draw that is quiet from end to end reads as
//! speech throughout, and a long one as a runaway. Such a chunk is never used as the voice anchor.

use ggtts_core::audio::{judge, seconds_above, Judgement, Verdict};
use ggtts_core::engine::Stop;
use ggtts_core::engines::{QWEN3_TTS_PROFILE, VOXCPM_PROFILE};
use ggtts_core::pipeline::{anchor_of, DrawRecord, KeptChunk};

const SR: u32 = 48_000;
/// 33 characters, as the chunk that ran 47.7 s.
const TEXT: &str = "到咗碼頭我哋租咗一隻小艇出海海水清到見到底有幾條細魚喺船邊游嚟游去";

/// A 220 Hz tone whose RMS is `dbfs`.
fn tone(seconds: f64, dbfs: f64) -> Vec<f64> {
    let a = 2f64.sqrt() * 10f64.powf(dbfs / 20.0);
    (0..(seconds * f64::from(SR)) as usize)
        .map(|i| a * (2.0 * std::f64::consts::PI * 220.0 * i as f64 / f64::from(SR)).sin())
        .collect()
}

#[test]
fn a_long_draw_of_constant_low_noise_is_silent_under_the_voxcpm_floor() {
    let y = tone(47.7, -84.0);
    assert_eq!(judge(&VOXCPM_PROFILE, &y, SR, TEXT).verdict, Some(Verdict::Silent));
    // The span alone reads the same draw as 47.7 s of speech: a runaway. Other profiles keep that reading.
    assert_eq!(judge(&QWEN3_TTS_PROFILE, &y, SR, TEXT).verdict, Some(Verdict::Runaway));
}

#[test]
fn a_short_quiet_draw_is_silent_under_the_voxcpm_floor() {
    // 2.2 s on a 7-character chunk is a normal span; at -75 dBFS it holds nothing.
    let y = tone(2.2, -75.0);
    assert_eq!(
        judge(&VOXCPM_PROFILE, &y, SR, "然後返屋企。").verdict,
        Some(Verdict::Silent)
    );
    assert_eq!(judge(&QWEN3_TTS_PROFILE, &y, SR, "然後返屋企。").verdict, None);
}

#[test]
fn quiet_speech_above_the_floor_is_kept() {
    // The quietest spoken chunks measured sat near -45 dBFS before levelling.
    let y = tone(6.6, -45.0);
    assert_eq!(judge(&VOXCPM_PROFILE, &y, SR, TEXT).verdict, None);
}

#[test]
fn a_draw_with_a_little_speech_in_a_long_silence_is_silent() {
    // 0.2 s above the floor on 33 characters is 0.006 s a character, under the floor's 0.01.
    let mut y = tone(0.2, -30.0);
    y.extend(tone(9.0, -90.0));
    assert!((seconds_above(&y, SR, -60.0) - 0.2).abs() < 0.011);
    assert_eq!(judge(&VOXCPM_PROFILE, &y, SR, TEXT).verdict, Some(Verdict::Silent));
}

fn kept(verdict: Option<Verdict>) -> KeptChunk {
    let samples: Vec<f32> = tone(3.0, -20.0).into_iter().map(|x| x as f32).collect();
    KeptChunk {
        decoded_samples: samples.len(),
        samples,
        sample_rate: SR,
        trim_lead_samples: 0,
        trim_tail_samples: 0,
        trim_applied: true,
        draws: vec![DrawRecord {
            draw: 0,
            seed: 1,
            judgement: Judgement {
                verdict,
                s_per_char: 0.2,
            },
            frames: 75,
            stop: Stop::Eos,
        }],
        readings: Vec::new(),
        timings: None,
        stage_timings: None,
    }
}

#[test]
fn a_chunk_kept_silent_does_not_set_the_voice_anchor() {
    assert!(anchor_of(&kept(Some(Verdict::Silent))).is_none());
    assert!(anchor_of(&kept(None)).is_some());
    // A runaway still speaks, by this judge, and may anchor as before.
    assert!(anchor_of(&kept(Some(Verdict::Runaway))).is_some());
}
