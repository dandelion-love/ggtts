use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use ggtts_core::engine::{ChunkRequest, Codes, Engine, EngineError, EngineInfo, Generated, Pcm, Stop};
use ggtts_core::hooks::Hooks;
use ggtts_core::pipeline::{
    render_plan, DurationJudge, Observers, Output, ReadClock, ReadProgress, RenderOptions, StorySeeds, StreamMode,
};
use ggtts_core::planning::{predict_playback, LiveHolds, Piece, StreamRate};
use ggtts_core::profile::Profile;
use ggtts_core::seed::sha256;
use ggtts_core::text::PlannedChunk;
use ggtts_core::trace::NullEvents;
use serde_json::{json, Value};

const RATE: u32 = 24_000;
const HOLD_SAMPLES: usize = 12_000;
const PLANTED_S: f64 = 1.5;
const PROFILE: Profile = Profile {
    hold_sentence_s: 0.5,
    hold_clause_s: 0.5,
    stream_rate: StreamRate {
        frames_per_char: 1.0,
        frame_s: 0.1,
        solo_step_s: 0.12,
        pass_step_s: 0.12,
        ..StreamRate::UNKNOWN
    },
    ..ggtts_qwen3_tts::PROFILE
};

struct Fixture {
    info: EngineInfo,
    clock: Arc<Mutex<f64>>,
    ready: [f64; 2],
    lengths: [usize; 2],
}

impl Engine for Fixture {
    fn info(&self) -> &EngineInfo {
        &self.info
    }

    fn profile(&self) -> &Profile {
        &PROFILE
    }

    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        let i = req.chunk as usize;
        assert_eq!(req.draw, 0);
        *self.clock.lock().unwrap() = self.ready[i] + if i == 1 { PLANTED_S } else { 0.0 };
        Ok(Generated {
            codes: Codes { codebooks: 1, frames: vec![i as u16] },
            stop: Stop::Eos,
        })
    }

    fn decode(&mut self, codes: &Codes) -> Result<Pcm, EngineError> {
        let i = usize::from(codes.frames[0]);
        // A constant nonzero sample permits exact speech and silence checks.
        Ok(Pcm {
            samples: vec![if i == 0 { 0.25 } else { -0.25 }; self.lengths[i]],
            sample_rate: RATE,
        })
    }
}

fn millis(seconds: f64) -> u64 {
    (seconds * 1000.0).round() as u64
}

fn pcm_digest(pcm: &[f32]) -> String {
    let bytes: Vec<_> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    sha256(&bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn capture(chunks: &[PlannedChunk], ready: [f64; 2], lengths: [usize; 2], holds: bool) -> (Value, usize) {
    let clock = Arc::new(Mutex::new(0.0));
    let read_clock = Arc::clone(&clock);
    let mut engine = Fixture {
        info: EngineInfo { family: "paired-hold-fixture".into(), backend: "virtual-clock".into(), parity: "exact".into() },
        clock: Arc::clone(&clock),
        ready,
        lengths,
    };
    let mut opts = RenderOptions::for_profile(&PROFILE);
    opts.live_plan = true;
    opts.pause_holds = holds;
    opts.redraw = 0;
    opts.level = false;
    opts.trim = false;
    opts.scheduler = "sequential".into();
    opts.clock = ReadClock(Some(Arc::new(move || *read_clock.lock().unwrap())));
    let events = RefCell::new(Vec::new());
    let mut observations = Vec::new();
    let mut on_progress = |event| {
        observations.push(event);
        events.borrow_mut().push(match event {
            ReadProgress::Plan { chunks, predicted_generation_end_ms } =>
                json!({"event":"progress","kind":0,"index_or_count":chunks,
                       "value":predicted_generation_end_ms.unwrap_or(0),"rate":0}),
            ReadProgress::Piece { index, trailing_hold_samples, sample_rate } =>
                json!({"event":"progress","kind":1,"index_or_count":index,
                       "value":trailing_hold_samples,"rate":sample_rate}),
        });
    };
    let mut delivered = Vec::new();
    let mut sink = |piece: ggtts_core::pipeline::StreamPiece<'_>| -> Result<(), String> {
        let offset_ms = millis(*clock.lock().unwrap());
        events.borrow_mut().push(json!({
            "event":"pcm", "index":piece.chunk, "offset_ms":offset_ms, "rate":piece.sample_rate,
            "sample_start":piece.start, "sample_end":piece.start + piece.samples.len(),
            "f32le_sha256":pcm_digest(piece.samples),
        }));
        delivered.extend_from_slice(piece.samples);
        Ok(())
    };
    let mut trace = NullEvents;
    let mut hooks = Hooks::new();
    let mut obs = Observers::new(&mut trace, &mut hooks).with_progress(&mut on_progress);
    let read = render_plan(
        &mut engine,
        chunks,
        &StorySeeds { story_id: "native-paired-hold", salt: "" },
        &mut DurationJudge,
        &opts,
        &mut obs,
        Output::Stream { sink: &mut sink, level: StreamMode::Raw },
    ).unwrap();
    assert_eq!(read.samples, delivered);
    assert_eq!(read.chunks[0].span.0, 0, "no leading hold in this fixture");
    let expected_hold = if holds { HOLD_SAMPLES } else { 0 };
    for (index, expected) in [expected_hold, 0].into_iter().enumerate() {
        assert_eq!(observations[index + 1], ReadProgress::Piece {
            index, trailing_hold_samples: expected, sample_rate: RATE,
        });
    }
    let speech: Vec<_> = read.chunks.iter().map(|chunk| {
        let (a,b) = chunk.span;
        json!({"sample_start":a, "sample_end":b, "f32le_sha256":pcm_digest(&delivered[a..b])})
    }).collect();
    assert!(delivered[read.chunks[0].span.1..read.chunks[1].span.0].iter().all(|&v| v == 0.0));
    (
        json!({"pause_holds":holds, "events":events.into_inner(), "speech":speech,
               "sample_count":delivered.len(), "f32le_sha256":pcm_digest(&delivered)}),
        delivered.len(),
    )
}

#[test]
fn paired_raw_native_hold_trace() {
    let chunks = [
        PlannedChunk { para: 0, text: format!("{}。","甲".repeat(10)), punct:"。".into(), last_in_para:false },
        PlannedChunk { para: 0, text: "乙".repeat(30), punct:String::new(), last_in_para:true },
    ];
    let pieces = Piece::of_plan(&PROFILE, &chunks);
    let p = predict_playback(&pieces, &PROFILE.stream_rate, 0, 0);
    let ready = [p.ready_s[0], p.ready_s[1]];
    // Set the first clean PCM length so the virtual forecast needs exactly the
    // cap. The actual generation of piece 1 is delayed in both runs afterward.
    let mut planner = LiveHolds::new(&pieces, &PROFILE.stream_rate, 0, 0).unwrap();
    let (lead, hold) = planner.on_piece(0, ready[0], 0.0);
    assert_eq!(hold, 0.5);
    let speech_samples = (lead * f64::from(RATE)).round() as usize;
    let (zero, size_zero) = capture(&chunks, ready, [speech_samples, RATE as usize], false);
    let (held, size_held) = capture(&chunks, ready, [speech_samples, RATE as usize], true);
    assert_eq!(size_held - size_zero, HOLD_SAMPLES);
    for index in 0..2 {
        let event = 2 + index * 2;
        assert_eq!(zero["events"][event]["offset_ms"], held["events"][event]["offset_ms"]);
        assert_eq!(zero["speech"][index]["f32le_sha256"], held["speech"][index]["f32le_sha256"]);
    }
    let fixture = json!({
        "producer_commit": "afbe2b852c034e490ff66501225d45161ba5ad73",
        "sample_rate": RATE,
        "pcm_digest_encoding": "SHA-256 of raw little-endian f32 samples",
        "unexpected_generation_delay_ms": millis(PLANTED_S),
        "expected_delivery_offsets_ms": ready.map(millis),
        "ordinary_punctuation_gap_samples": zero["speech"][1]["sample_start"].as_u64().unwrap()
            - zero["speech"][0]["sample_end"].as_u64().unwrap(),
        "runs": [zero, held],
    });
    println!("PAIRED_HOLD_TRACE {}", fixture);
}
