//! Versioned render timing events shared with native bindings and playback clients.
//!
//! This contract is separate from `ggtts-trace`, which records model and replay
//! events. Timing events contain no input text, paths, or audio samples.

use serde_json::{json, Value};
use std::time::Instant;

pub const FORMAT: &str = "ggtts-read-timing/1";

use crate::pipeline::{Read, StageSpan};
use crate::profile::Profile;
use crate::text::PlannedChunk;

/// Exact sample interval in the delivered read, half open: `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleRange {
    pub kind: &'static str,
    pub start: usize,
    pub end: usize,
}

impl SampleRange {
    pub fn checked_len(self) -> Option<usize> {
        self.end.checked_sub(self.start)
    }
}

/// Check an ordered set of sample ranges against one delivered sample count.
/// Empty categories are omitted. Every delivered sample belongs to exactly one
/// category, and no category overlaps another.
pub fn validate_ranges(ranges: &[SampleRange], delivered_samples: usize) -> Result<(), String> {
    let mut next = 0usize;
    for range in ranges {
        if range.start != next {
            return Err(format!("sample range starts at {}, expected {next}", range.start));
        }
        let len = range
            .checked_len()
            .ok_or_else(|| "sample range end precedes start".to_string())?;
        if len == 0 {
            return Err("empty sample ranges must be omitted".into());
        }
        next = range.end;
    }
    if next != delivered_samples {
        return Err(format!(
            "sample ranges cover {next} samples, delivered {delivered_samples}"
        ));
    }
    Ok(())
}

/// Match every planned rendered chunk forward against the source text. Spans are
/// Unicode scalar offsets, half open. Only skipped whitespace is tolerated
/// between exact chunk strings; any mismatch makes the whole plan unsupported.
pub fn source_spans(source: &str, chunks: &[PlannedChunk]) -> Option<Vec<(usize, usize)>> {
    let input: Vec<char> = source.chars().collect();
    let mut cursor = 0usize;
    let mut spans = Vec::with_capacity(chunks.len());
    for chunk in chunks {
        while input.get(cursor).is_some_and(|c| c.is_whitespace()) {
            cursor += 1;
        }
        let start = cursor;
        for expected in chunk.text.chars() {
            if input.get(cursor) != Some(&expected) {
                return None;
            }
            cursor += 1;
        }
        if start == cursor {
            return None;
        }
        spans.push((start, cursor));
    }
    while input.get(cursor).is_some_and(|c| c.is_whitespace()) {
        cursor += 1;
    }
    (cursor == input.len()).then_some(spans)
}

/// Bindings capture callback boundaries on the same monotonic clock as the pipeline.
/// Each return offset belongs to the callback identified by the same delivery index.
pub struct ObservedBoundaries<'a> {
    pub origin: Instant,
    pub callback_end_ms: &'a [u64],
}

/// Build a completed timing trace from delivery offsets and legacy durations.
pub fn events_for_read(
    read_id: impl Into<String>,
    read: &Read,
    chunks: &[PlannedChunk],
    source_text: &str,
    profile: &Profile,
    delivery_offsets_ms: &[u64],
) -> Result<Vec<Event>, String> {
    events_for_observed_read(read_id, read, chunks, source_text, profile, delivery_offsets_ms, None)
}

/// Build a completed timing trace, optionally including read-local observed boundaries.
pub fn events_for_observed_read(
    read_id: impl Into<String>,
    read: &Read,
    chunks: &[PlannedChunk],
    source_text: &str,
    profile: &Profile,
    delivery_offsets_ms: &[u64],
    observed: Option<ObservedBoundaries<'_>>,
) -> Result<Vec<Event>, String> {
    let read_id = read_id.into();
    if observed
        .as_ref()
        .is_some_and(|o| o.callback_end_ms.len() != chunks.len())
    {
        return Err("callback ends must have the same piece count as the plan".into());
    }
    let origin = observed.as_ref().map(|o| o.origin);
    let offset = |time: Instant| {
        origin
            .and_then(|start| time.checked_duration_since(start))
            .map(|elapsed| elapsed.as_millis().min(u64::MAX as u128) as u64)
    };
    let interval = |span: StageSpan| {
        let start = offset(span.start)?;
        let end = offset(span.end)?;
        Some((start, end.checked_sub(start)?))
    };
    if read.chunks.len() != chunks.len() || delivery_offsets_ms.len() != chunks.len() {
        return Err("read, plan, and delivery offsets must have the same piece count".into());
    }
    let mut events = vec![Event::ReadStart {
        read_id: read_id.clone(),
        offset_ms: 0,
    }];
    let source_spans = source_spans(source_text, chunks);
    for i in 0..chunks.len() {
        let prediction = read.planned_ready_s.as_ref().and_then(|times| times.get(i)).copied();
        events.push(Event::PiecePlan {
            read_id: read_id.clone(),
            piece_id: format!("{i}"),
            order: i as u32,
            chars: crate::planning::spoken_chars(profile, &chunks[i].text) as u64,
            source_span: source_spans.as_ref().map(|spans| spans[i]),
            planned_arrival: prediction.map_or_else(
                || json!({ "kind": "unsupported" }),
                |s| json!({ "kind": "estimated", "offset_ms": (s * 1000.0).round().max(0.0) as u64 }),
            ),
        });
    }
    let mut piece_start = 0usize;
    for (i, (record, plan)) in read.chunks.iter().zip(chunks).enumerate() {
        let piece_end = read.chunks.get(i + 1).map_or(read.samples.len(), |next| next.span.0);
        let (audio_start, audio_end) = record.span;
        if audio_start < piece_start || audio_end < audio_start || piece_end < audio_end {
            return Err(format!("piece {i} has inconsistent read sample spans"));
        }
        let delivered_samples = piece_end - piece_start;
        let gap_samples = piece_end - audio_end;
        let punctuation = if i + 1 < chunks.len() {
            crate::pipeline::gap_samples(profile, &plan.punct, plan.last_in_para, read.sample_rate).min(gap_samples)
        } else {
            0
        };
        let mut ranges = Vec::new();
        let mut push = |kind, start, end| {
            if start < end {
                ranges.push(SampleRange { kind, start, end });
            }
        };
        push("lead", 0, audio_start - piece_start);
        push("retained", audio_start - piece_start, audio_end - piece_start);
        let punct_start = audio_end - piece_start;
        push("normal_punctuation", punct_start, punct_start + punctuation);
        push("extra_hold", punct_start + punctuation, delivered_samples);
        validate_ranges(&ranges, delivered_samples)?;
        let pid = format!("{i}");
        let timings = record.stage_timings;
        let boundaries = timings.map(|t| t.boundaries).unwrap_or_default();
        let mut push_stage = |stage, offset_ms: Option<u64>, duration_ms: Option<u64>, not_applicable| {
            let status = if not_applicable {
                "not_applicable"
            } else if offset_ms.is_some() || duration_ms.is_some() {
                "observed"
            } else {
                "unsupported"
            };
            events.push(Event::PieceStage {
                read_id: read_id.clone(),
                piece_id: pid.clone(),
                order: i as u32,
                stage,
                status,
                offset_ms,
                duration_ms,
            });
        };
        push_stage(
            "row_completion",
            boundaries.row_completion.and_then(offset),
            None,
            false,
        );
        for (stage, span, duration_ns, not_applicable) in [
            ("generate", None, timings.and_then(|t| t.generate_ns), false),
            ("decode", boundaries.decode, timings.and_then(|t| t.decode_ns), false),
            ("judge", boundaries.judge, timings.and_then(|t| t.judge_ns), false),
            ("trim", None, timings.and_then(|t| t.trim_ns), !record.trim_applied),
            ("ordered_wait", boundaries.ordered_wait, None, false),
        ] {
            if let Some((start, duration)) = span.and_then(interval) {
                push_stage(stage, Some(start), Some(duration), false);
            } else {
                let duration = duration_ns
                    .filter(|_| !not_applicable)
                    .map(|ns| (ns / 1_000_000).min(u64::MAX as u128) as u64);
                push_stage(stage, None, duration, not_applicable);
            }
        }
        push_stage("piece_ready", boundaries.ready.and_then(offset), None, false);
        let callback_start = delivery_offsets_ms[i];
        if let Some(bounds) = &observed {
            let duration = bounds.callback_end_ms[i]
                .checked_sub(callback_start)
                .ok_or_else(|| format!("piece {i} callback ended before it started"))?;
            push_stage("callback", Some(callback_start), Some(duration), false);
        } else {
            push_stage("callback", None, None, false);
        }
        push_stage("delivery", Some(callback_start), None, false);
        events.push(Event::PieceDelivery {
            read_id: read_id.clone(),
            piece_id: pid,
            order: i as u32,
            offset_ms: delivery_offsets_ms[i],
            frames: Some(record.frames_generated),
            stop: Some(match record.stop {
                crate::engine::Stop::Eos => "eos",
                crate::engine::Stop::Cap => "cap",
                crate::engine::Stop::Abort => "abort",
            }),
            decoded_samples: record.decoded_samples,
            decoded_sample_rate: record.decoded_sample_rate,
            trim_lead_samples: record.trim_lead_samples,
            trim_tail_samples: record.trim_tail_samples,
            // `StreamPiece` uses the read's delivery rate (the first chunk's).
            // Preserve the decoder rate separately above; later chunks are not
            // resampled or checked by this pipeline.
            sample_rate: read.sample_rate,
            delivered_samples,
            ranges,
        });
        piece_start = piece_end;
    }
    events.push(Event::ReadEnd {
        read_id,
        status: "completed",
        delivered_samples: Some(read.samples.len()),
        generation_ms: read
            .timings
            .map(|timings| (timings.generate_ns / 1_000_000).min(u64::MAX as u128) as u64),
    });
    Ok(events)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    ReadStart {
        read_id: String,
        offset_ms: u64,
    },
    PiecePlan {
        read_id: String,
        piece_id: String,
        order: u32,
        chars: u64,
        source_span: Option<(usize, usize)>,
        planned_arrival: Value,
    },
    PieceStage {
        read_id: String,
        piece_id: String,
        order: u32,
        stage: &'static str,
        status: &'static str,
        offset_ms: Option<u64>,
        duration_ms: Option<u64>,
    },
    PieceDelivery {
        read_id: String,
        piece_id: String,
        order: u32,
        offset_ms: u64,
        frames: Option<u64>,
        stop: Option<&'static str>,
        decoded_samples: usize,
        decoded_sample_rate: u32,
        trim_lead_samples: usize,
        trim_tail_samples: usize,
        sample_rate: u32,
        delivered_samples: usize,
        ranges: Vec<SampleRange>,
    },
    ReadEnd {
        read_id: String,
        status: &'static str,
        delivered_samples: Option<usize>,
        generation_ms: Option<u64>,
    },
}

impl Event {
    pub fn to_json(&self) -> Value {
        match self {
            Self::ReadStart { read_id, offset_ms } => json!({
                "format": FORMAT, "ev": "read_start", "read_id": read_id,
                "origin": "read_start", "offset_ms": offset_ms
            }),
            Self::PiecePlan {
                read_id,
                piece_id,
                order,
                chars,
                source_span,
                planned_arrival,
            } => {
                let mut value = json!({
                    "format": FORMAT, "ev": "piece_plan", "read_id": read_id,
                    "piece_id": piece_id, "order": order, "chars": chars, "planned_arrival": planned_arrival
                });
                if let Some((start_char, end_char)) = source_span {
                    value["source_span"] = json!({ "start_char": start_char, "end_char": end_char });
                }
                value
            }
            Self::PieceStage {
                read_id,
                piece_id,
                order,
                stage,
                status,
                offset_ms,
                duration_ms,
            } => {
                let mut value = json!({ "format": FORMAT, "ev": "piece_stage", "read_id": read_id,
                    "piece_id": piece_id, "order": order, "stage": stage, "status": status });
                if let Some(ms) = offset_ms {
                    value["offset_ms"] = json!(ms);
                }
                if let Some(ms) = duration_ms {
                    value["duration_ms"] = json!(ms);
                }
                value
            }
            Self::PieceDelivery {
                read_id,
                piece_id,
                order,
                offset_ms,
                frames,
                stop,
                decoded_samples,
                decoded_sample_rate,
                trim_lead_samples,
                trim_tail_samples,
                sample_rate,
                delivered_samples,
                ranges,
            } => json!({
                "format": FORMAT, "ev": "piece_delivery", "read_id": read_id,
                "piece_id": piece_id, "order": order, "offset_ms": offset_ms, "frames": frames, "stop": stop,
                "decoded_samples": decoded_samples, "decoded_sample_rate": decoded_sample_rate,
                "trim_lead_samples": trim_lead_samples, "trim_tail_samples": trim_tail_samples,
                "sample_rate": sample_rate, "delivered_samples": delivered_samples,
                "ranges": ranges.iter().map(|r| json!({ "kind": r.kind, "start": r.start, "end": r.end })).collect::<Vec<_>>()
            }),
            Self::ReadEnd {
                read_id,
                status,
                delivered_samples,
                generation_ms,
            } => {
                let mut value = json!({
                    "format": FORMAT, "ev": "read_end", "read_id": read_id,
                    "status": status, "delivered_samples": delivered_samples
                });
                if let Some(ms) = generation_ms {
                    value["generation_ms"] = json!(ms);
                }
                value
            }
        }
    }

    pub fn to_json_line(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&self.to_json())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_ranges_require_full_contiguous_non_overlapping_coverage() {
        let ranges = [
            SampleRange {
                kind: "lead",
                start: 0,
                end: 2,
            },
            SampleRange {
                kind: "retained",
                start: 2,
                end: 8,
            },
            SampleRange {
                kind: "normal_punctuation",
                start: 8,
                end: 10,
            },
            SampleRange {
                kind: "extra_hold",
                start: 10,
                end: 13,
            },
        ];
        assert_eq!(validate_ranges(&ranges, 13), Ok(()));
        assert!(validate_ranges(&ranges, 14).is_err());
        let overlap = [ranges[0], SampleRange { start: 1, ..ranges[1] }];
        assert!(validate_ranges(&overlap, 8).is_err());
        let missing = [ranges[0], SampleRange { start: 3, ..ranges[1] }];
        assert!(validate_ranges(&missing, 8).is_err());
    }

    #[test]
    fn unsupported_stage_has_no_invented_zero_offset() {
        let line = Event::PieceStage {
            read_id: "r0".into(),
            piece_id: "p0".into(),
            order: 0,
            stage: "ordered_wait",
            status: "unsupported",
            offset_ms: None,
            duration_ms: None,
        }
        .to_json();
        assert_eq!(line["format"], FORMAT);
        assert_eq!(line["status"], "unsupported");
        assert!(line.get("offset_ms").is_none());
    }

    #[test]
    fn source_spans_require_an_exact_forward_match_for_the_whole_plan() {
        let chunks = [
            PlannedChunk {
                para: 0,
                text: "你好，".into(),
                punct: "，".into(),
                last_in_para: false,
            },
            PlannedChunk {
                para: 0,
                text: "世界。".into(),
                punct: "。".into(),
                last_in_para: true,
            },
        ];
        assert_eq!(source_spans("你好， \n世界。", &chunks), Some(vec![(0, 3), (5, 8)]));
        assert_eq!(source_spans("你好, \n世界。", &chunks), None);
        assert_eq!(source_spans("你好， \n世界。尾", &chunks), None);
    }

    #[test]
    fn event_shapes_validate_against_the_versioned_schema() {
        let schema: Value =
            serde_json::from_str(include_str!("../../../schemas/ggtts-read-timing-1.schema.json")).unwrap();
        let events = [
            Event::ReadStart {
                read_id: "r0".into(),
                offset_ms: 0,
            },
            Event::PiecePlan {
                read_id: "r0".into(),
                piece_id: "p0".into(),
                order: 0,
                chars: 4,
                source_span: Some((0, 4)),
                planned_arrival: json!({"kind":"unsupported"}),
            },
            Event::PieceStage {
                read_id: "r0".into(),
                piece_id: "p0".into(),
                stage: "decode",
                order: 0,
                status: "observed",
                offset_ms: Some(100),
                duration_ms: Some(20),
            },
            Event::PieceDelivery {
                read_id: "r0".into(),
                piece_id: "p0".into(),
                order: 0,
                offset_ms: 110,
                frames: Some(8),
                stop: Some("eos"),
                decoded_samples: 4,
                decoded_sample_rate: 24_000,
                trim_lead_samples: 0,
                trim_tail_samples: 0,
                sample_rate: 24_000,
                delivered_samples: 4,
                ranges: vec![SampleRange {
                    kind: "retained",
                    start: 0,
                    end: 4,
                }],
            },
            Event::ReadEnd {
                read_id: "r0".into(),
                status: "completed",
                delivered_samples: Some(4),
                generation_ms: Some(100),
            },
        ];
        let validator = jsonschema::validator_for(&schema).unwrap();
        for event in events {
            let value = event.to_json();
            assert!(validator.is_valid(&value), "invalid event: {value}");
        }
    }

    #[test]
    fn delivery_rate_is_the_read_callback_rate_even_when_decoder_rate_changes() {
        let profile = Profile {
            name: "test",
            protocol: "test",
            story_ceiling: 45,
            passage_ceiling: 45,
            min_chunk_chars: 1,
            split_marks: &['，', '。'],
            unmarked_joiner: '，',
            split_at_sentence_end: false,
            sentence_end_marks: &['。'],
            first_chunk_ceiling: 0,
            balance_rows: 0,
            balance_opening: 0,
            stream_rate: crate::planning::StreamRate::UNKNOWN,
            redraw: 0,
            redraw_on: None,
            edge_s: 0.0,
            top_db: 40.0,
            runaway_spc: 1.0,
            silent_spc: 0.0,
            silence_floor: None,
            pauses: &[],
            default_pause_s: 0.0,
            para_extra_s: 0.0,
            hold_clause_s: 0.0,
            hold_sentence_s: 0.0,
            objectives: crate::planning::Objectives::DEFAULT,
            target_rms_db: -20.0,
            level_floor: 0.001,
            clip: 1.0,
        };
        let plan = [
            PlannedChunk {
                para: 0,
                text: "a".into(),
                punct: "".into(),
                last_in_para: false,
            },
            PlannedChunk {
                para: 0,
                text: "b".into(),
                punct: "".into(),
                last_in_para: true,
            },
        ];
        let record = |i, decoded_sample_rate, span| crate::pipeline::ChunkRecord {
            i,
            text: plan[i].text.clone(),
            seed: i as u64,
            redraws: 0,
            decoded_samples: 2,
            decoded_sample_rate,
            frames_generated: 1,
            timings: None,
            stage_timings: None,
            trim_lead_samples: 0,
            trim_tail_samples: 0,
            trim_applied: false,
            first_draw_defect: None,
            final_defect: None,
            s_per_char: 0.1,
            first_s_per_char: 0.1,
            span,
            stop: crate::engine::Stop::Eos,
        };
        let read = crate::pipeline::Read {
            chunks: vec![record(0, 16_000, (0, 2)), record(1, 48_000, (2, 4))],
            samples: vec![0.1; 4],
            sample_rate: 16_000,
            gain: None,
            frames_generated: 2,
            timings: None,
            stream: None,
            batches: Vec::new(),
            batch_decode: None,
            planned_ready_s: None,
            anchor: None,
        };
        let events = events_for_read("r-mixed", &read, &plan, "ab", &profile, &[0, 1]).unwrap();
        let deliveries = events
            .iter()
            .filter_map(|event| match event {
                Event::PieceDelivery {
                    sample_rate,
                    decoded_sample_rate,
                    ..
                } => Some((*sample_rate, *decoded_sample_rate)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(deliveries, [(16_000, 16_000), (16_000, 48_000)]);
    }
}
