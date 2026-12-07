use ggtts_core::engine::Engine;
use ggtts_core::hooks::Hooks;
use ggtts_core::incremental::render_incremental;
use ggtts_core::pipeline::{
    plan_story, render_story_streamed, BoundaryStreamEvent, DurationJudge, Observers, RenderError, RenderOptions,
    StorySeeds,
};
use ggtts_core::trace::NullEvents;
use ggtts_fake::FakeEngine;

fn choice(ceiling: usize) -> ggtts_core::planning::PlanningChoice {
    ggtts_core::planning::PlanningChoice {
        ceiling,
        opening_ceiling: None,
    }
}

fn engine() -> FakeEngine {
    FakeEngine::new(Default::default(), Default::default())
}

#[test]
fn incremental_matches_existing_raw_audio_and_global_boundaries() {
    let paragraphs = vec![
        "A small sentence.".to_string(),
        "Another sentence, with a clause.".to_string(),
    ];
    let text = paragraphs.join("\n");
    let mut baseline = engine();
    let plan = plan_story(baseline.profile(), &paragraphs).unwrap();
    let opts = RenderOptions::for_profile(baseline.profile());
    let mut expected = Vec::new();
    render_story_streamed(&mut baseline, "story", &plan, &opts, &mut NullEvents, &mut |piece| {
        expected.extend_from_slice(piece.samples);
        Ok(())
    })
    .unwrap();
    let mut actual = Vec::new();
    let mut boundaries = Vec::new();
    let mut speech_ranges = Vec::new();
    let mut generated = engine();
    let mut hooks = Hooks::new();
    let mut events = NullEvents;
    let mut observers = Observers::new(&mut events, &mut hooks);
    let seeds = StorySeeds {
        story_id: "story",
        salt: &opts.seed_salt,
    };
    let report = render_incremental(
        &mut generated,
        &text,
        &ggtts_qwen3_tts::PROFILE,
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut observers,
        &mut |_| choice(45),
        &mut |event| {
            match event {
                BoundaryStreamEvent::Pcm { start, samples, .. } => {
                    assert_eq!(start, actual.len());
                    actual.extend_from_slice(samples);
                }
                BoundaryStreamEvent::ChunkComplete {
                    chunk,
                    speech_end,
                    end,
                    end_of_input,
                    ..
                } => {
                    assert_eq!(end, actual.len());
                    assert!(speech_end <= end);
                    speech_ranges.push((speech_end, end));
                    boundaries.push((chunk, end_of_input));
                }
            }
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(
        actual.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
        expected.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
    );
    assert_eq!(report.samples, expected.len());
    assert_eq!(report.chunks, plan.len());
    assert_eq!(
        boundaries.iter().map(|x| x.0).collect::<Vec<_>>(),
        (0..plan.len()).collect::<Vec<_>>()
    );
    assert_eq!(boundaries.iter().filter(|x| x.1).count(), 1);
    assert!(boundaries.last().unwrap().1);
    assert!(
        speech_ranges.iter().any(|(speech_end, end)| speech_end < end),
        "the test must include a trailing gap"
    );
    assert_eq!(speech_ranges.last().unwrap().0, speech_ranges.last().unwrap().1);
}

#[test]
fn a_refused_piece_stops_before_another_paragraph_is_planned() {
    let mut generated = engine();
    let opts = RenderOptions::for_profile(generated.profile());
    let seeds = StorySeeds {
        story_id: "story",
        salt: &opts.seed_salt,
    };
    let mut hooks = Hooks::new();
    let mut events = NullEvents;
    let mut observers = Observers::new(&mut events, &mut hooks);
    let mut requests = Vec::new();
    let result = render_incremental(
        &mut generated,
        "First.\nSecond.",
        &ggtts_qwen3_tts::PROFILE,
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut observers,
        &mut |paragraph| {
            requests.push(paragraph);
            choice(45)
        },
        &mut |_| Err("stop".to_string()),
    );
    assert!(matches!(result, Err(RenderError::Sink(_))));
    assert_eq!(requests, vec![0]);
}

#[test]
fn feedback_after_a_paragraph_controls_the_next_plan() {
    use std::cell::Cell;
    let mut generated = engine();
    let opts = RenderOptions::for_profile(generated.profile());
    let seeds = StorySeeds {
        story_id: "story",
        salt: &opts.seed_salt,
    };
    let mut hooks = Hooks::new();
    let mut events = NullEvents;
    let mut observers = Observers::new(&mut events, &mut hooks);
    let first_delivered = Cell::new(false);
    let mut second_chunks = 0;
    render_incremental(
        &mut generated,
        "Opening.\nOne, two, three, four.",
        &ggtts_qwen3_tts::PROFILE,
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut observers,
        &mut |paragraph| {
            if paragraph == 0 {
                choice(45)
            } else {
                assert!(first_delivered.get());
                choice(8)
            }
        },
        &mut |event| {
            if let BoundaryStreamEvent::ChunkComplete { chunk, .. } = event {
                if chunk == 0 {
                    first_delivered.set(true);
                } else {
                    second_chunks += 1;
                }
            }
            Ok(())
        },
    )
    .unwrap();
    assert!(second_chunks > 1);
}

#[test]
fn cancellation_before_render_delivers_nothing() {
    use ggtts_core::cancel::CancelSignal;
    let mut generated = engine();
    let opts = RenderOptions::for_profile(generated.profile());
    let seeds = StorySeeds {
        story_id: "story",
        salt: &opts.seed_salt,
    };
    let mut hooks = Hooks::new();
    let mut events = NullEvents;
    let signal = CancelSignal::new();
    signal.cancel();
    let mut observers = Observers::new(&mut events, &mut hooks).with_cancel(&signal);
    let mut called = false;
    let result = render_incremental(
        &mut generated,
        "First.",
        &ggtts_qwen3_tts::PROFILE,
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut observers,
        &mut |_| choice(45),
        &mut |_| {
            called = true;
            Ok(())
        },
    );
    assert!(matches!(result, Err(RenderError::Stopped)));
    assert!(!called);
}

#[test]
fn unsupported_frame_and_batch_modes_are_refused_before_output() {
    for (stream_unit, scheduler) in [("frame", "auto"), ("chunk", "batched")] {
        let mut generated = engine();
        let mut opts = RenderOptions::for_profile(generated.profile());
        opts.stream_unit = stream_unit.into();
        opts.scheduler = scheduler.into();
        let seeds = StorySeeds {
            story_id: "story",
            salt: &opts.seed_salt,
        };
        let mut hooks = Hooks::new();
        let mut events = NullEvents;
        let mut observers = Observers::new(&mut events, &mut hooks);
        let mut called = false;
        let result = render_incremental(
            &mut generated,
            "Hello.",
            &ggtts_qwen3_tts::PROFILE,
            &seeds,
            &mut DurationJudge,
            &opts,
            &mut observers,
            &mut |_| choice(45),
            &mut |_| {
                called = true;
                Ok(())
            },
        );
        assert!(matches!(result, Err(RenderError::Refused(_))));
        assert!(!called);
    }
}

#[test]
fn adaptive_policy_uses_observed_reserve_for_natural_next_opening() {
    use ggtts_core::planning::{AdaptivePlanning, PlanningMode, PlaybackReserve};
    use std::cell::Cell;
    let mut generated = engine();
    let opts = RenderOptions::for_profile(generated.profile());
    let seeds = StorySeeds {
        story_id: "story",
        salt: &opts.seed_salt,
    };
    let mut profile = ggtts_qwen3_tts::PROFILE;
    profile.split_at_sentence_end = true;
    let policy = AdaptivePlanning::new(45, 8).unwrap();
    let saw_first = Cell::new(false);
    let mut texts = Vec::new();
    let mut hooks = Hooks::new();
    let mut events = NullEvents;
    let mut observers = Observers::new(&mut events, &mut hooks);
    render_incremental(
        &mut generated,
        "Opening。\nShort， then this is a longer sentence。 And another sentence。",
        &profile,
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut observers,
        &mut |paragraph| {
            let reserve = saw_first.get().then_some(PlaybackReserve {
                available: 1,
                target: 2,
            });
            policy.choose(PlanningMode::Playback, paragraph == 0, reserve)
        },
        &mut |event| {
            if let BoundaryStreamEvent::ChunkComplete { chunk, text, .. } = event {
                texts.push(text.to_owned());
                if chunk == 0 {
                    saw_first.set(true);
                }
            }
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(texts[0], "Opening。");
    assert_eq!(texts[1], "Short，");
}

#[test]
fn planning_session_keeps_startup_until_feedback_and_does_not_restart_on_unknown() {
    use ggtts_core::planning::{AdaptivePlanning, AdaptivePlanningSession, PlanningMode, PlaybackReserve};
    let mut session = AdaptivePlanningSession::new(AdaptivePlanning::new(45, 12).unwrap());
    assert_eq!(session.choose(PlanningMode::Playback, None).opening_ceiling, Some(12));
    assert_eq!(session.choose(PlanningMode::Playback, None).opening_ceiling, Some(12));
    let invalid = Some(PlaybackReserve {
        available: 0,
        target: 0,
    });
    assert_eq!(
        session.choose(PlanningMode::Playback, invalid).opening_ceiling,
        Some(12)
    );
    let full = Some(PlaybackReserve {
        available: 100,
        target: 100,
    });
    assert_eq!(session.choose(PlanningMode::Playback, full).opening_ceiling, None);
    assert_eq!(session.choose(PlanningMode::Playback, None).opening_ceiling, None);
    let low = Some(PlaybackReserve {
        available: 1,
        target: 100,
    });
    assert_eq!(session.choose(PlanningMode::Playback, low).opening_ceiling, Some(12));
    assert_eq!(session.choose(PlanningMode::Offline, low).opening_ceiling, None);
}

#[test]
fn sequential_feedback_changes_the_next_chunk_within_a_paragraph() {
    use std::cell::Cell;
    let mut generated = engine();
    let mut opts = RenderOptions::for_profile(generated.profile());
    opts.scheduler = "sequential".into();
    let seeds = StorySeeds {
        story_id: "story",
        salt: &opts.seed_salt,
    };
    let mut hooks = Hooks::new();
    let mut events = NullEvents;
    let mut observers = Observers::new(&mut events, &mut hooks);
    let delivered = Cell::new(false);
    let mut chunks = Vec::new();
    let text = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    render_incremental(
        &mut generated,
        text,
        &ggtts_qwen3_tts::PROFILE,
        &seeds,
        &mut DurationJudge,
        &opts,
        &mut observers,
        &mut |_| choice(if delivered.get() { 3 } else { 8 }),
        &mut |event| {
            if let BoundaryStreamEvent::ChunkComplete { text, .. } = event {
                chunks.push(text.to_string());
                delivered.set(true);
            }
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(chunks.concat(), text);
    assert_eq!(chunks[0].chars().count(), 8);
    assert!(chunks.iter().skip(1).all(|chunk| chunk.chars().count() <= 3));
}
