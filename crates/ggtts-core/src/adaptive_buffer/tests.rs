use super::*;
fn config() -> Config {
    Config {
        rate_hz: 100,
        capacity_frames: 800,
        min_frames: 100,
        initial_frames: 300,
        horizon_frames: 1000,
        hysteresis_frames: 25,
        max_wait: Duration::from_secs(3),
        downstream_stall_after: Duration::from_secs(30),
        rate_window_min: Duration::from_secs(1),
        rate_no_progress_after: Duration::from_secs(2),
    }
}
#[test]
fn consumer_distinguishes_empty_eof_and_stop() {
    let eof = SharedAdaptiveBuffer::new(config()).unwrap();
    eof.end_input().unwrap();
    assert_eq!(eof.take_blocking_status(1).unwrap(), TakeResult::Finished);
    let stopped = SharedAdaptiveBuffer::new(config()).unwrap();
    stopped.stop().unwrap();
    assert_eq!(stopped.take_blocking_status(1).unwrap(), TakeResult::Stopped);
}

fn sample(b: &mut AdaptiveBuffer, frames: usize) {
    b.observe_generation(frames, Duration::from_secs(1));
}
/// The estimate the app shows is the slowest of the last three windows, so
/// as RTF it is the largest window RTF, never below the read's overall RTF
/// over the same windows (#859: an S9 read showed 0.40x beside RTF 0.91).
#[test]
fn estimate_is_the_slowest_window_and_bounds_the_overall_rtf() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    let windows = [(150, 1.0), (40, 1.0), (150, 1.0)];
    for (frames, secs) in windows {
        b.observe_generation(frames, Duration::from_secs_f64(secs));
    }
    let shown_rtf = 1.0 / b.estimated_rate().unwrap();
    let rtf = |frames: usize, secs: f64| secs / (frames as f64 / 100.0);
    let slowest = windows.iter().map(|&(f, s)| rtf(f, s)).fold(0.0, f64::max);
    assert!((shown_rtf - slowest).abs() < 1e-9, "{shown_rtf} vs {slowest}");
    let audio: usize = windows.iter().map(|w| w.0).sum();
    let overall = rtf(audio, windows.iter().map(|w| w.1).sum());
    assert!(overall < 1.0 && shown_rtf > 2.0, "overall {overall}, shown {shown_rtf}");
    assert!(overall <= shown_rtf);
}
/// Replay the public Tab S9 piece waits as active time. The matching Flutter
/// test uses the same waits and audio lengths for its delivered-read figure.
#[test]
fn recorded_tab_s9_story_uses_the_slowest_of_the_last_three_windows() {
    let mut c = config();
    c.rate_hz = 1_000;
    c.rate_window_min = Duration::from_secs(5);
    c.rate_no_progress_after = Duration::from_secs(20);
    let mut buffer = AdaptiveBuffer::new(c).unwrap();
    let mut wait_ms = 0;
    let mut audio_ms = 0;
    let receipt = include_str!("../../../../docs/android/data/adaptive-story-2026-12-16-tabs9/read-events.txt");
    for line in receipt.lines().filter(|line| line.contains("event=piece ")) {
        let field = |name: &str| -> usize {
            line.split_whitespace()
                .find_map(|part| part.strip_prefix(name))
                .unwrap()
                .parse()
                .unwrap()
        };
        let wait = field("wait_ms=");
        let audio = field("audio_ms=");
        buffer.observe_generation(audio, Duration::from_millis(wait as u64));
        wait_ms += wait;
        audio_ms += audio;
    }
    assert_eq!((wait_ms, audio_ms), (41_444, 87_819));
    let rate = buffer.estimated_rate().unwrap();
    // The oldest member of the final three windows is 11,447 ms / 15,520 ms.
    // Earlier, slower windows and the final unclosed 4 ms burst are outside it.
    assert!((rate - 15_520.0 / 11_447.0).abs() < 1e-9);
    assert_eq!((rate * 1_000_000.0) as i64, 1_355_813);
}

#[test]
fn warmup_fast_slow_slowdown_speedup_and_hysteresis() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    sample(&mut b, 120);
    sample(&mut b, 120);
    assert_eq!(b.estimated_rate(), None);
    assert_eq!(b.target_frames(), 300);
    sample(&mut b, 120);
    assert_eq!(b.target_frames(), 100);
    sample(&mut b, 40);
    assert_eq!(b.target_frames(), 600);
    sample(&mut b, 42);
    assert_eq!(b.target_frames(), 600);
    sample(&mut b, 120);
    sample(&mut b, 120);
    assert_eq!(b.target_frames(), 600); // small change stays within hysteresis
    sample(&mut b, 120);
    assert_eq!(b.target_frames(), 100);
    b.observe_generation(0, Duration::from_secs(2));
    assert_eq!(b.estimated_rate(), None);
    assert_eq!(b.target_frames(), 300);
}
#[test]
fn s9_bursts_aggregate_before_counting_true_no_progress() {
    let mut c = config();
    c.rate_hz = 1000;
    c.capacity_frames = 8000;
    c.min_frames = 100;
    c.initial_frames = 3000;
    c.horizon_frames = 10000;
    c.rate_window_min = Duration::from_secs(2);
    c.rate_no_progress_after = Duration::from_secs(6);
    let mut b = AdaptiveBuffer::new(c).unwrap();
    for _ in 0..3 {
        b.observe_generation(0, Duration::from_secs(1));
        b.observe_generation(0, Duration::from_secs(1));
        b.observe_generation(960, Duration::from_millis(300));
    }
    let rate = b.estimated_rate().unwrap();
    assert!((0.41..0.42).contains(&rate), "rate was {rate}");
    assert!((5800..=5900).contains(&b.target_frames()));
    for _ in 0..5 {
        b.observe_generation(0, Duration::from_secs(1));
    }
    assert!((0.41..0.42).contains(&b.estimated_rate().unwrap()));
    b.observe_generation(0, Duration::from_secs(1));
    assert_eq!(b.estimated_rate(), None);
    assert_eq!(b.target_frames(), 3000);
    assert!(b.rate_stale);
    for _ in 0..3 {
        b.observe_generation(2400, Duration::from_secs(2));
    }
    assert!(b.estimated_rate().unwrap() < 0.4);
    b.observe_generation(2400, Duration::from_secs(2));
    assert!(b.estimated_rate().unwrap() > 1.0);
    assert_eq!(b.target_frames(), 100);
}
#[test]
fn monitor_and_callback_share_one_clock_long_chunk_is_stale_not_zero() {
    let mut c = config();
    c.rate_hz = 1000;
    c.capacity_frames = 8000;
    c.min_frames = 100;
    c.initial_frames = 3000;
    c.horizon_frames = 10000;
    c.rate_window_min = Duration::from_secs(2);
    c.rate_no_progress_after = Duration::from_secs(6);
    let mut b = AdaptiveBuffer::new(c).unwrap();
    let origin = std::time::Instant::now();
    for i in 0..3 {
        let start = origin + Duration::from_millis(i * 3000);
        b.generation_since = Some(start);
        b.generation_tick_at(start + Duration::from_secs(1), 0);
        b.generation_tick_at(start + Duration::from_secs(2), 0);
        b.generation_tick_at(start + Duration::from_millis(2300), 960);
        b.generation_since = None;
    }
    assert!((0.41..0.42).contains(&b.estimated_rate().unwrap()));
    let start = origin + Duration::from_secs(12);
    b.generation_since = Some(start);
    for seconds in 1..=6 {
        b.generation_tick_at(start + Duration::from_secs(seconds), 0);
    }
    assert_eq!(b.estimated_rate(), None);
    assert_eq!(b.target_frames(), 3000);
    // A 30 s chunk arriving after six monitor ticks contributes 9.6/30,
    // not 9.6/(30+6), and does not cause a false output failure.
    b.generation_tick_at(start + Duration::from_secs(30), 9600);
    assert!(!b.rate_stale);
    assert_eq!(b.rates.len(), 1);
    assert!((0.319..0.321).contains(&b.rates[0]));
    assert!(b.failure.is_none());
}
#[test]
fn short_burst_then_long_silence_goes_stale_without_publishing_old_burst() {
    let mut c = config();
    c.rate_hz = 1000;
    c.capacity_frames = 8000;
    c.min_frames = 100;
    c.initial_frames = 3000;
    c.horizon_frames = 10000;
    c.rate_window_min = Duration::from_secs(2);
    c.rate_no_progress_after = Duration::from_secs(6);
    let mut b = AdaptiveBuffer::new(c).unwrap();
    for _ in 0..3 {
        b.observe_generation(960, Duration::from_millis(2300));
    }
    let previous = b.estimated_rate().unwrap();
    b.observe_generation(100, Duration::from_millis(100));
    for _ in 0..5 {
        b.observe_generation(0, Duration::from_secs(1));
    }
    assert_eq!(b.estimated_rate(), Some(previous));
    assert_eq!(b.rate_pending_frames, 100); // no monitor-only publication
    b.observe_generation(0, Duration::from_secs(1));
    assert_eq!(b.estimated_rate(), None);
    assert!(b.rate_stale);
    b.observe_generation(900, Duration::from_secs(24));
    assert!(!b.rate_stale);
    assert_eq!(b.rates.len(), 1);
    let expected = 1.0 / 30.1;
    assert!((b.rates[0] - expected).abs() < 0.000001, "{}", b.rates[0]);
}
#[test]
fn pause_backpressure_and_unknown_rate_do_not_corrupt_estimate() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    b.set_paused(true);
    sample(&mut b, 10);
    b.advance_wait(Duration::from_secs(9));
    b.set_paused(false);
    sample(&mut b, 40);
    sample(&mut b, 40);
    b.observe_generation(100, Duration::ZERO); // known blocked time excluded
    assert_eq!(b.estimated_rate(), None);
    sample(&mut b, 40);
    assert_eq!(b.target_frames(), 600);
    assert_eq!(b.state(), State::Waiting);
}
#[test]
fn late_pcm_invalidates_old_windows_even_without_a_monitor_tick() {
    let mut c = config();
    c.rate_hz = 1000;
    c.rate_window_min = Duration::from_secs(2);
    c.rate_no_progress_after = Duration::from_secs(10);
    let mut coalesced = AdaptiveBuffer::new(c).unwrap();
    let mut monitored = AdaptiveBuffer::new(c).unwrap();
    for b in [&mut coalesced, &mut monitored] {
        for _ in 0..3 {
            b.observe_generation(2000, Duration::from_secs(2));
        }
        assert_eq!(b.estimated_rate(), Some(1.0));
    }
    coalesced.observe_generation(2200, Duration::from_secs(11));
    monitored.observe_generation(0, Duration::from_secs(10));
    monitored.observe_generation(2200, Duration::from_secs(1));
    assert_eq!(coalesced.estimated_rate(), None);
    assert_eq!(coalesced.estimated_rate(), monitored.estimated_rate());
    assert_eq!(coalesced.target_frames(), monitored.target_frames());
    assert_eq!(coalesced.rate_pending_frames, monitored.rate_pending_frames);
    assert_eq!(coalesced.rates, monitored.rates);
    assert!(!coalesced.rate_stale);
}

#[test]
fn arrival_at_no_progress_threshold_resets_confidence_but_not_frames() {
    let mut c = config();
    c.rate_hz = 1000;
    c.rate_window_min = Duration::from_secs(2);
    c.rate_no_progress_after = Duration::from_secs(10);
    let mut b = AdaptiveBuffer::new(c).unwrap();
    for _ in 0..3 {
        b.observe_generation(2000, Duration::from_secs(2));
    }
    b.observe_generation(1000, Duration::from_secs(10));
    assert_eq!(b.estimated_rate(), None);
    assert_eq!(b.rates.len(), 1);
    assert!((b.rates[0] - 0.1).abs() < f64::EPSILON);
    assert_eq!(b.rate_pending_frames, 0);
    assert_eq!(b.rate_pending_active, Duration::ZERO);
    assert!(!b.rate_stale);
}

#[test]
fn arrival_before_threshold_keeps_confidence_and_zero_time_keeps_frames() {
    let mut c = config();
    c.rate_hz = 1000;
    c.rate_window_min = Duration::from_secs(2);
    c.rate_no_progress_after = Duration::from_secs(10);
    let mut b = AdaptiveBuffer::new(c).unwrap();
    for _ in 0..3 {
        b.observe_generation(2000, Duration::from_secs(2));
    }
    b.observe_generation(100, Duration::ZERO);
    assert_eq!(b.estimated_rate(), Some(1.0));
    b.observe_generation(1900, Duration::from_millis(9999));
    assert_eq!(b.rates.len(), 3);
    assert!((b.estimated_rate().unwrap() - 2000.0 / 9999.0).abs() < 1e-12);
    assert_eq!(b.rate_pending_frames, 0);
}

#[test]
fn huge_elapsed_interval_saturates_and_recovers_without_panic() {
    let mut c = config();
    c.rate_no_progress_after = Duration::from_secs(10);
    let mut b = AdaptiveBuffer::new(c).unwrap();
    b.observe_generation(usize::MAX, Duration::ZERO);
    b.observe_generation(1, Duration::MAX);
    assert_eq!(b.rates.len(), 1);
    assert_eq!(b.estimated_rate(), None);
    assert!(b.rates[0].is_finite());
    assert_eq!(b.rate_pending_frames, 0);
}

#[test]
fn bounded_partial_push_retry_and_stop_preserve_order() {
    let mut c = config();
    c.capacity_frames = 4;
    c.min_frames = 1;
    c.initial_frames = 2;
    let mut b = AdaptiveBuffer::new(c).unwrap();
    assert_eq!(b.push(&[1., 2., 3., 4., 5.]).unwrap(), 4);
    assert_eq!(b.push(&[5.]).unwrap(), 0);
    assert_eq!(b.state(), State::Ready(ReleaseReason::Capacity));
    assert_eq!(b.take(3), vec![1., 2., 3.]);
    assert_eq!(b.push(&[5.]).unwrap(), 0); // downstream still owns frames
    b.acknowledge_through(3).unwrap();
    assert_eq!(b.push(&[5.]).unwrap(), 1);
    assert_eq!(b.take(10), vec![4., 5.]);
    b.acknowledge_through(5).unwrap();
    assert_eq!(b.state(), State::Waiting);
    b.stop();
    assert_eq!(b.state(), State::Stopped);
    assert!(b.push(&[6.]).is_err());
    assert!(b.take(9).is_empty());
}
#[test]
fn confirmed_sentence_gates_future_samples_and_eof_flushes_short_tail() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    b.push(&[1., 2.]).unwrap();
    b.sentence_end().unwrap();
    b.push(&[3.]).unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::Sentence));
    assert_eq!(b.take(20), vec![1., 2.]);
    assert_eq!(b.state(), State::Waiting);
    b.acknowledge_through(2).unwrap();
    assert_eq!(b.state(), State::Waiting);
    b.end_input().unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::EndOfInput));
    assert_eq!(b.take(20), vec![3.]);
    assert_eq!(b.state(), State::Waiting);
    b.acknowledge_through(3).unwrap();
    assert_eq!(b.state(), State::Finished);
}
#[test]
fn late_marker_deadline_and_empty_eof_are_explicit() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    b.push(&[1.]).unwrap();
    b.advance_wait(Duration::from_secs(3));
    assert_eq!(b.state(), State::Ready(ReleaseReason::Deadline));
    assert_eq!(b.take(1), vec![1.]);
    b.sentence_end().unwrap();
    b.acknowledge_through(1).unwrap();
    b.push(&[2.]).unwrap();
    assert_eq!(b.state(), State::Waiting);
    b.end_input().unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::EndOfInput));
    assert_eq!(b.take(1), vec![2.]);
    b.acknowledge_through(2).unwrap();
    assert_eq!(b.state(), State::Finished);
    let mut empty = AdaptiveBuffer::new(config()).unwrap();
    empty.advance_wait(Duration::from_secs(99));
    assert_eq!(empty.state(), State::Waiting);
    empty.end_input().unwrap();
    assert_eq!(empty.state(), State::Finished);
}
#[test]
fn estimated_reserve_is_labeled_and_not_a_sentence() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    sample(&mut b, 40);
    sample(&mut b, 40);
    sample(&mut b, 40);
    b.push(&vec![0.; 599]).unwrap();
    assert_eq!(b.state(), State::Waiting);
    b.push(&[0.]).unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::EstimatedReserve));
    assert_eq!(b.take(1000).len(), 600);
    b.acknowledge_through(600).unwrap();
    assert_eq!(b.state(), State::Waiting);
}

#[test]
fn fast_sink_cannot_skip_sentence_before_slow_output_acknowledges() {
    let mut c = config();
    c.capacity_frames = 4;
    c.min_frames = 1;
    c.initial_frames = 2;
    let mut b = AdaptiveBuffer::new(c).unwrap();
    b.push(&[1., 2.]).unwrap();
    b.sentence_end().unwrap();
    b.push(&[3., 4.]).unwrap();
    b.sentence_end().unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::Sentence));
    assert_eq!(b.take(100), vec![1., 2.]);
    // Downstream accepted instantly but has not progressed: no second sentence.
    assert_eq!(b.state(), State::Waiting);
    assert!(b.take(100).is_empty());
    assert!(b.acknowledge_through(3).is_err());
    b.acknowledge_through(1).unwrap();
    assert_eq!(b.state(), State::Waiting);
    assert!(b.acknowledge_through(0).is_err());
    b.acknowledge_through(2).unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::Sentence));
    assert_eq!(b.take(100), vec![3., 4.]);
    b.stop();
    assert!(b.take(100).is_empty());
    assert_eq!(b.state(), State::Stopped);
}
#[test]
fn stop_wakes_a_full_producer_and_a_paused_consumer() {
    use std::sync::{mpsc, Arc};
    use std::thread;
    let mut c = config();
    c.capacity_frames = 4;
    c.min_frames = 1;
    c.initial_frames = 2;
    let b = Arc::new(SharedAdaptiveBuffer::new(c).unwrap());
    b.pause(true).unwrap();
    let (tx, rx) = mpsc::channel();
    let producer = b.clone();
    let tx2 = tx.clone();
    let p = thread::spawn(move || {
        let _ = tx.send(producer.push_all(&[1., 2., 3., 4., 5.]));
    });
    let consumer = b.clone();
    let q = thread::spawn(move || {
        let _ = tx2.send(consumer.take_blocking(4).map(|_| ()));
    });
    assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    b.stop().unwrap();
    let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let second = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(first.is_err() || second.is_err());
    assert!(first.is_ok() || second.is_ok());
    p.join().unwrap();
    q.join().unwrap();
}
#[test]
fn pause_resume_invalidates_an_entire_inflight_rate_window() {
    let b = SharedAdaptiveBuffer::new(config()).unwrap();
    let epoch = b.metrics().unwrap().pause_epoch;
    b.pause(true).unwrap();
    b.pause(false).unwrap();
    assert!(!b.observe_if_epoch(40, Duration::from_secs(1), epoch).unwrap());
    assert_eq!(b.metrics().unwrap().rate, None);
    let now = b.metrics().unwrap().pause_epoch;
    for _ in 0..3 {
        assert!(b.observe_if_epoch(40, Duration::from_secs(1), now).unwrap());
    }
    assert_eq!(b.metrics().unwrap().target_frames, 600);
}
#[test]
fn generation_clock_refuses_mixed_or_duplicate_protocols() {
    let b = SharedAdaptiveBuffer::new(config()).unwrap();
    b.generation_start().unwrap();
    assert!(b.generation_start().is_err());
    assert!(b.observe_if_epoch(40, Duration::from_secs(1), 0).is_err());
    b.generation_end(40).unwrap();
    assert!(b.generation_end(40).is_err());
}
#[test]
fn stop_during_generation_and_before_restart_is_classified_as_stop() {
    let b = SharedAdaptiveBuffer::new(config()).unwrap();
    b.generation_start().unwrap();
    b.stop().unwrap();
    assert_eq!(b.generation_end(0), Err("buffer stopped"));
    assert_eq!(b.generation_start(), Err("buffer stopped"));
}
#[test]
fn stalled_downstream_fails_and_wakes_producer_and_consumer() {
    use std::sync::{mpsc, Arc};
    use std::thread;
    let mut c = config();
    c.capacity_frames = 2;
    c.min_frames = 1;
    c.initial_frames = 1;
    c.downstream_stall_after = Duration::from_millis(80);
    let b = Arc::new(SharedAdaptiveBuffer::new(c).unwrap());
    b.push_all(&[1., 2.]).unwrap();
    assert_eq!(b.take_blocking(2).unwrap(), Some(vec![1., 2.]));
    // The fake output accepts immediately but never acknowledges progress.
    let (tx, rx) = mpsc::channel();
    let pbuf = b.clone();
    let tx2 = tx.clone();
    let p = thread::spawn(move || {
        let _ = tx.send(pbuf.push_all(&[3.]));
    });
    let cbuf = b.clone();
    let q = thread::spawn(move || {
        let _ = tx2.send(cbuf.take_blocking(2).map(|_| ()));
    });
    assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap().is_err());
    assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap().is_err());
    p.join().unwrap();
    q.join().unwrap();
    b.stop().unwrap();
    assert_eq!(b.take_blocking(2).unwrap(), None); // explicit Stop wins
}

struct Simulation {
    target_at_3s: usize,
    targets: Vec<usize>,
    output: Vec<f32>,
    pauses: usize,
    first_tick: Option<usize>,
    waiting_ticks: usize,
}
// Synthetic 100-ms windows: producer advances at the requested rate,
// consumer asks for 10 frames per tick, and the input is finite. Pause
// suspends both producer and consumer. A full FIFO excludes the tick from
// the rate window, rather than mistaking sink backpressure for inference.
fn simulate(rates: &[usize], pause_ticks: std::ops::Range<usize>) -> Simulation {
    let mut cfg = config();
    cfg.max_wait = Duration::from_secs(8);
    let mut b = AdaptiveBuffer::new(cfg).unwrap();
    let mut produced = 0usize;
    let mut out = Vec::new();
    let mut paused_ticks = 0;
    let mut window_frames = 0;
    let mut active_ticks = 0;
    let mut target_at_3s = 0;
    let mut targets = Vec::new();
    let mut eof = false;
    let mut first_tick = None;
    let mut waiting_ticks = 0;
    for tick in 0..1000 {
        let paused = pause_ticks.contains(&tick);
        b.set_paused(paused);
        if paused {
            paused_ticks += 1;
            continue;
        }
        if !eof {
            let n = rates[(tick / 10).min(rates.len() - 1)].min(1000 - produced);
            let piece: Vec<f32> = (produced..produced + n).map(|v| v as f32).collect();
            let accepted = b.push(&piece).unwrap();
            produced += accepted;
            // Skip partially accepted ticks: their wall time includes an
            // unknown mixture of compute and producer backpressure.
            if accepted == n {
                window_frames += accepted;
                active_ticks += 1;
            }
            if active_ticks == 10 {
                b.observe_generation(window_frames, Duration::from_secs(1));
                window_frames = 0;
                active_ticks = 0;
                targets.push(b.target_frames());
                if targets.len() == 3 {
                    target_at_3s = b.target_frames();
                }
            }
            if produced == 1000 {
                b.end_input().unwrap();
                eof = true;
            }
        }
        b.advance_wait(Duration::from_millis(100));
        match b.state() {
            State::Ready(_) => {
                first_tick.get_or_insert(tick);
                let piece = b.take(10);
                b.acknowledge_through((out.len() + piece.len()) as u64).unwrap();
                out.extend(piece);
            }
            State::Finished => break,
            State::Waiting => waiting_ticks += 1,
            _ => {}
        }
    }
    Simulation {
        target_at_3s,
        targets,
        output: out,
        pauses: paused_ticks,
        first_tick,
        waiting_ticks,
    }
}
#[test]
fn simulations_fast_slow_bursty_and_rate_changes_preserve_samples() {
    let fast = simulate(&[12], 0..0);
    let slow = simulate(&[4], 0..0);
    let slowdown = simulate(&[12, 12, 12, 4, 4, 4, 12, 12, 12], 0..0);
    let bursty = simulate(&[0, 0, 12, 0, 12, 0, 12, 12, 12], 30..40);
    assert_eq!(fast.target_at_3s, 100);
    assert_eq!(slow.target_at_3s, 600);
    assert!(fast.first_tick.unwrap() < slow.first_tick.unwrap());
    assert!(slow.waiting_ticks > fast.waiting_ticks);
    println!(
        "simulation fast: first={}ms wait={}ms target={} frames; slow: first={}ms wait={}ms target={} frames",
        fast.first_tick.unwrap() * 100,
        fast.waiting_ticks * 100,
        fast.target_at_3s,
        slow.first_tick.unwrap() * 100,
        slow.waiting_ticks * 100,
        slow.target_at_3s
    );
    assert!(slowdown.targets.contains(&600));
    assert!(slowdown.targets.last().unwrap() <= &600);
    assert_eq!(bursty.pauses, 10);
    for run in [fast, slow, slowdown, bursty] {
        assert_eq!(run.output, (0..1000).map(|v| v as f32).collect::<Vec<_>>());
    }
}

#[test]
fn startup_wait_begins_with_first_pcm_not_inference() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    b.advance_wait(Duration::from_secs(30));
    assert_eq!(b.state(), State::Waiting);
    b.push(&[1.]).unwrap();
    assert_eq!(b.state(), State::Waiting);
    b.advance_wait(Duration::from_secs(2));
    assert_eq!(b.state(), State::Waiting);
    b.advance_wait(Duration::from_secs(1));
    assert_eq!(b.state(), State::Ready(ReleaseReason::Deadline));
}
