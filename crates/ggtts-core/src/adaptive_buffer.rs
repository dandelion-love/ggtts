//! Opt-in bounded software-output controller.
//!
//! A caller integrates this module with an output backend and must opt in.
//! Its queue represents samples available to submit, not samples heard. A caller
//! must separately honor pause/stop on the device and use a presentation signal
//! before claiming an audible break. Rates and finite-horizon targets are
//! estimates, never guarantees. Sentence markers must come from a trusted plan.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// Immutable bounds. Frames are mono samples at `rate_hz`.
#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub rate_hz: u32,
    pub capacity_frames: usize,
    pub min_frames: usize,
    pub initial_frames: usize,
    /// Estimate horizon, not a claim that the next sentence has this duration.
    pub horizon_frames: usize,
    /// Minimum change before replacing the current target, in frames.
    pub hysteresis_frames: usize,
    pub max_wait: Duration,
    /// Bound lack of downstream progress while submitted frames remain.
    pub downstream_stall_after: Duration,
    /// Aggregate bursty callbacks over at least this much active engine time.
    pub rate_window_min: Duration,
    /// After this output-free interval, prior rate confidence becomes stale.
    pub rate_no_progress_after: Duration,
}

#[cfg(test)]
mod boundary_wait_accounting_tests {
    use super::*;
    use std::time::Instant;

    fn config() -> Config {
        Config {
            rate_hz: 100,
            capacity_frames: 100,
            min_frames: 10,
            initial_frames: 20,
            horizon_frames: 30,
            hysteresis_frames: 1,
            max_wait: Duration::from_millis(100),
            downstream_stall_after: Duration::from_secs(30),
            rate_window_min: Duration::from_secs(1),
            rate_no_progress_after: Duration::from_secs(10),
        }
    }
    fn fenced() -> AdaptiveBuffer {
        let mut b = AdaptiveBuffer::new(config()).unwrap();
        b.push(&[1., 2.]).unwrap();
        b.sentence_end().unwrap();
        b.push(&[3.]).unwrap();
        assert_eq!(b.state(), State::Ready(ReleaseReason::Sentence));
        assert_eq!(b.take(2), [1., 2.]);
        b
    }
    #[test]
    fn partial_ack_does_not_start_clock_final_ack_credits_only_later_time() {
        let mut b = fenced();
        let t = Instant::now();
        b.acknowledge_through_at(1, t + Duration::from_millis(30)).unwrap();
        b.advance_wait_since(t, t + Duration::from_millis(100));
        assert_eq!(b.waiting, Duration::ZERO);
        assert_eq!(b.state(), State::Waiting);
        b.acknowledge_through_at(2, t + Duration::from_millis(200)).unwrap();
        b.advance_wait_since(t, t + Duration::from_millis(250));
        assert_eq!(b.waiting, Duration::from_millis(50));
        assert_eq!(b.state(), State::Waiting);
        b.advance_wait_since(t + Duration::from_millis(250), t + Duration::from_millis(300));
        assert_eq!(b.state(), State::Ready(ReleaseReason::Deadline));
    }
    #[test]
    fn ordinary_wait_counts_and_noop_ack_does_not_reset_it() {
        let mut b = AdaptiveBuffer::new(config()).unwrap();
        b.push(&[1.]).unwrap();
        let t = Instant::now();
        b.acknowledge_through_at(0, t + Duration::from_millis(40)).unwrap();
        b.advance_wait_since(t, t + Duration::from_millis(80));
        assert_eq!(b.waiting, Duration::from_millis(80));
        assert_eq!(b.state(), State::Waiting);
        b.advance_wait_since(t + Duration::from_millis(80), t + Duration::from_millis(100));
        assert_eq!(b.state(), State::Ready(ReleaseReason::Deadline));
    }
    #[test]
    fn pause_epoch_discards_ambiguous_interval_and_stop_wins() {
        let mut b = fenced();
        let t = Instant::now();
        let epoch = b.pause_epoch;
        b.set_paused(true);
        b.acknowledge_through_at(2, t + Duration::from_millis(20)).unwrap();
        b.set_paused(false);
        if b.pause_epoch == epoch {
            b.advance_wait_since(t, t + Duration::from_millis(200));
        }
        assert_eq!(b.waiting, Duration::ZERO);
        assert_eq!(b.state(), State::Waiting);
        b.stop();
        b.advance_wait_since(t, t + Duration::from_secs(1));
        assert_eq!(b.state(), State::Stopped);
    }
    #[test]
    fn late_unfenced_marker_discards_pre_marker_wait() {
        let mut b = AdaptiveBuffer::new(config()).unwrap();
        let t = Instant::now();
        b.push(&[1.]).unwrap();
        b.advance_wait(Duration::from_millis(100));
        assert_eq!(b.state(), State::Ready(ReleaseReason::Deadline));
        assert_eq!(b.take(1), [1.]);
        b.acknowledge_through_at(1, t).unwrap();
        b.advance_wait_since(t, t + Duration::from_millis(70));
        assert_eq!(b.waiting, Duration::from_millis(70));
        b.sentence_end_at(t + Duration::from_millis(80)).unwrap();
        b.advance_wait_since(t, t + Duration::from_millis(100));
        assert_eq!(b.waiting, Duration::from_millis(20));
        b.sentence_end_at(t + Duration::from_millis(110)).unwrap();
        b.advance_wait_since(t, t + Duration::from_millis(125));
        assert_eq!(b.waiting, Duration::from_millis(15));
    }
    #[test]
    fn late_fenced_marker_waits_for_final_not_noop_ack() {
        let mut b = AdaptiveBuffer::new(config()).unwrap();
        let t = Instant::now();
        b.push(&[1., 2.]).unwrap();
        b.advance_wait(Duration::from_millis(100));
        assert_eq!(b.state(), State::Ready(ReleaseReason::Deadline));
        assert_eq!(b.take(2), [1., 2.]);
        b.sentence_end_at(t + Duration::from_millis(10)).unwrap();
        b.push(&[3.]).unwrap();
        b.acknowledge_through_at(0, t + Duration::from_millis(20)).unwrap();
        b.acknowledge_through_at(1, t + Duration::from_millis(40)).unwrap();
        b.advance_wait_since(t, t + Duration::from_millis(150));
        assert_eq!(b.waiting, Duration::ZERO);
        assert_eq!(b.state(), State::Waiting);
        b.acknowledge_through_at(2, t + Duration::from_millis(200)).unwrap();
        b.advance_wait_since(t, t + Duration::from_millis(225));
        assert_eq!(b.waiting, Duration::from_millis(25));
    }
    fn actual_wait_loop(legacy_control: bool) {
        use std::sync::{mpsc, Arc};
        use std::thread;
        let b = Arc::new(SharedAdaptiveBuffer::new(config()).unwrap());
        b.push_all(&[1., 2.]).unwrap();
        b.sentence_end().unwrap();
        b.push_all(&[3.]).unwrap();
        assert_eq!(b.take_blocking_status(2).unwrap(), TakeResult::Frames(vec![1., 2.]));
        let start = Instant::now();
        let clock = Arc::new(Mutex::new(start));
        let (waiting_tx, waiting_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let worker = Arc::clone(&b);
        let worker_clock = Arc::clone(&clock);
        let thread = thread::spawn(move || {
            let value =
                worker.take_inner_with_clock(1, || *worker_clock.lock().unwrap(), Some(&waiting_tx), legacy_control);
            done_tx.send(value).unwrap();
        });
        assert_eq!(waiting_rx.recv_timeout(Duration::from_secs(2)).unwrap(), start);
        {
            let mut inner = b.inner.lock().unwrap();
            *clock.lock().unwrap() = start + Duration::from_millis(220);
            inner
                .acknowledge_through_at(2, start + Duration::from_millis(220))
                .unwrap();
            b.changed.notify_all();
        }
        if !legacy_control {
            // The consumer must enter a fresh wait after the final ACK.
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let observed = waiting_rx.recv_timeout(remaining).unwrap();
                if observed == start + Duration::from_millis(220) {
                    break;
                }
                assert_eq!(observed, start);
            }
            assert!(done_rx.try_recv().is_err());
            let _inner = b.inner.lock().unwrap();
            *clock.lock().unwrap() = start + Duration::from_millis(321);
            b.changed.notify_all();
        }
        assert_eq!(
            done_rx.recv_timeout(Duration::from_secs(2)).unwrap().unwrap(),
            TakeResult::Frames(vec![3.])
        );
        thread.join().unwrap();
    }
    #[test]
    fn actual_condvar_wait_excludes_pre_ack_interval() {
        actual_wait_loop(false);
    }
    #[test]
    fn negative_control_reproduces_pre_ack_credit() {
        actual_wait_loop(true);
    }
}

#[cfg(test)]
mod tests {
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseReason {
    Sentence,
    EndOfInput,
    EstimatedReserve,
    Deadline,
    Capacity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Waiting,
    Ready(ReleaseReason),
    Paused,
    Finished,
    Stopped,
    Failed,
}

/// A deliberately small, nonblocking producer/consumer queue. The owner must
/// wait outside this object when `push` accepts only a prefix, and must wake
/// that wait on Stop, error, capacity, or a completed consumption. Never block
/// the native callback without arranging a separate cancellation-aware wakeup.
pub struct AdaptiveBuffer {
    cfg: Config,
    pcm: VecDeque<f32>,
    /// Exclusive logical offsets. A marker follows its final accepted sample.
    sentence_ends: VecDeque<u64>,
    written: u64,
    consumed: u64,
    acknowledged: u64,
    in_flight: usize,
    waiting_boundary: bool,
    // Latest boundary reset or final ACK: earlier wait time is ineligible.
    wait_clock_floor: Option<std::time::Instant>,
    eof: bool,
    stopped: bool,
    paused: bool,
    pause_epoch: u64,
    generation_since: Option<std::time::Instant>,
    generation_clock_used: bool,
    playing: bool,
    waiting: Duration,
    target: usize,
    rates: VecDeque<f64>,
    rate_pending_frames: usize,
    rate_pending_active: Duration,
    rate_stale: bool,
    since_last_output: Duration,
    release_reason: ReleaseReason,
    failure: Option<&'static str>,
    stall_elapsed: Duration,
    stall_last_check: std::time::Instant,
    stall_last_ack: u64,
    stall_pause_epoch: u64,
}

impl AdaptiveBuffer {
    pub fn new(cfg: Config) -> Result<Self, &'static str> {
        if cfg.rate_hz == 0
            || cfg.capacity_frames == 0
            || cfg.min_frames == 0
            || cfg.min_frames > cfg.initial_frames
            || cfg.initial_frames > cfg.capacity_frames
            || cfg.horizon_frames == 0
            || cfg.max_wait.is_zero()
            || cfg.downstream_stall_after.is_zero()
            || cfg.rate_window_min.is_zero()
            || cfg.rate_no_progress_after < cfg.rate_window_min
        {
            return Err("invalid adaptive buffer bounds");
        }
        Ok(Self {
            cfg,
            pcm: VecDeque::new(),
            sentence_ends: VecDeque::new(),
            written: 0,
            consumed: 0,
            acknowledged: 0,
            in_flight: 0,
            waiting_boundary: false,
            wait_clock_floor: None,
            eof: false,
            stopped: false,
            paused: false,
            pause_epoch: 0,
            generation_since: None,
            generation_clock_used: false,
            playing: false,
            waiting: Duration::ZERO,
            target: cfg.initial_frames,
            rates: VecDeque::new(),
            rate_pending_frames: 0,
            rate_pending_active: Duration::ZERO,
            rate_stale: false,
            since_last_output: Duration::ZERO,
            release_reason: ReleaseReason::EstimatedReserve,
            failure: None,
            stall_elapsed: Duration::ZERO,
            stall_last_check: std::time::Instant::now(),
            stall_last_ack: 0,
            stall_pause_epoch: 0,
        })
    }

    pub fn queued_frames(&self) -> usize {
        self.pcm.len()
    }
    pub fn in_flight_frames(&self) -> usize {
        self.in_flight
    }
    pub fn target_frames(&self) -> usize {
        self.target
    }
    pub fn estimated_rate(&self) -> Option<f64> {
        (self.rates.len() >= 3).then(|| self.rates.iter().copied().fold(f64::INFINITY, f64::min))
    }

    /// Report one *active generation* window. Exclude user pause and known
    /// backpressure; do not report load/setup as generation. Accumulate bursty
    /// callbacks for a minimum active interval. A long no-output interval makes
    /// the estimate stale; it never proves a zero generation rate.
    /// Three completed windows are required; their minimum reacts to slowdown.
    pub fn observe_generation(&mut self, produced_frames: usize, active: Duration) {
        if self.paused || self.stopped || self.failure.is_some() || (active.is_zero() && produced_frames == 0) {
            return;
        }
        self.rate_pending_frames = self.rate_pending_frames.saturating_add(produced_frames);
        self.since_last_output = self.since_last_output.saturating_add(active);
        self.rate_pending_active = self.rate_pending_active.saturating_add(active);
        // Check the interval before the arriving PCM resets the no-output
        // clock. Otherwise old confidence survives when a monitor tick is late.
        let no_progress = self.since_last_output >= self.cfg.rate_no_progress_after;
        if no_progress {
            self.rates.clear();
            self.target = self.cfg.initial_frames;
            self.rate_stale = true;
            // Retain the whole interval and its frames for the next window.
            if produced_frames == 0 {
                return;
            }
        }
        if produced_frames > 0 {
            self.rate_stale = false;
            self.since_last_output = Duration::ZERO;
        }
        let enough = self.rate_pending_active >= self.cfg.rate_window_min;
        // Publish only at an actual arrival, not on a later monitor tick that
        // happens to extend an earlier small burst beyond the window length.
        if !(enough && produced_frames > 0) {
            return;
        }
        let rate =
            (self.rate_pending_frames as f64 / f64::from(self.cfg.rate_hz)) / self.rate_pending_active.as_secs_f64();
        self.rate_pending_frames = 0;
        self.rate_pending_active = Duration::ZERO;
        if !rate.is_finite() {
            return;
        }
        if self.rates.len() == 3 {
            self.rates.pop_front();
        }
        self.rates.push_back(rate);
        if let Some(g) = self.estimated_rate() {
            let reserve = ((self.cfg.horizon_frames as f64) * (1.0 - g).max(0.0)).ceil() as usize;
            let next = reserve.clamp(self.cfg.min_frames, self.cfg.capacity_frames);
            if self.target.abs_diff(next) >= self.cfg.hysteresis_frames.max(1) {
                self.target = next;
            }
        }
    }

    fn generation_tick_at(&mut self, now: std::time::Instant, frames: usize) {
        if let Some(last) = self.generation_since {
            self.generation_since = Some(now);
            if !self.paused && !self.stopped {
                self.observe_generation(frames, now.saturating_duration_since(last));
            }
        }
    }

    /// Append as much as fits, preserving order. A short return is backpressure,
    /// not permission to drop the unaccepted suffix. No writes after stop/EOF.
    pub fn push(&mut self, input: &[f32]) -> Result<usize, &'static str> {
        if self.stopped || self.eof || self.failure.is_some() {
            return Err("buffer closed");
        }
        let n = input
            .len()
            .min(self.cfg.capacity_frames - self.pcm.len() - self.in_flight);
        let next = self.written.checked_add(n as u64).ok_or("sample offset overflow")?;
        self.pcm.extend(input[..n].iter().copied());
        self.written = next;
        Ok(n)
    }

    /// Mark a backend-confirmed sentence end after all its PCM was accepted.
    /// Other chunk, paragraph or hard-cut boundaries must not call this method.
    pub fn sentence_end(&mut self) -> Result<(), &'static str> {
        self.sentence_end_at(std::time::Instant::now())
    }

    fn sentence_end_at(&mut self, now: std::time::Instant) -> Result<(), &'static str> {
        if self.stopped || self.eof || self.failure.is_some() {
            return Err("buffer closed");
        }
        if self.written == self.consumed {
            // A marker may arrive just after the consumer submitted the last
            // sample. Re-gate future output; it is not an error or a new sample.
            self.playing = false;
            self.waiting_boundary = self.in_flight > 0;
            self.waiting = Duration::ZERO;
            if !self.waiting_boundary {
                self.wait_clock_floor = Some(now);
            }
            return Ok(());
        }
        if self.sentence_ends.back().is_some_and(|&v| v == self.written) {
            return Err("duplicate sentence boundary");
        }
        self.sentence_ends.push_back(self.written);
        Ok(())
    }

    pub fn end_input(&mut self) -> Result<(), &'static str> {
        if self.stopped || self.eof || self.failure.is_some() {
            return Err("buffer closed");
        }
        self.eof = true;
        Ok(())
    }
    pub fn set_paused(&mut self, paused: bool) {
        if !self.stopped && self.paused != paused {
            self.paused = paused;
            self.pause_epoch = self.pause_epoch.wrapping_add(1);
            self.rate_pending_frames = 0;
            self.rate_pending_active = Duration::ZERO;
            self.since_last_output = Duration::ZERO;
            self.rates.clear();
            self.target = self.cfg.initial_frames;
            self.rate_stale = true;
            if self.generation_since.is_some() {
                self.generation_since = Some(std::time::Instant::now());
            }
        }
    }
    pub fn stop(&mut self) {
        self.stopped = true;
        self.generation_since = None;
        self.pcm.clear();
        self.sentence_ends.clear();
    }

    fn check_downstream_stall(&mut self) {
        let now = std::time::Instant::now();
        let elapsed = now.saturating_duration_since(self.stall_last_check);
        self.stall_last_check = now;
        if self.paused
            || self.in_flight == 0
            || self.acknowledged != self.stall_last_ack
            || self.pause_epoch != self.stall_pause_epoch
        {
            self.stall_elapsed = Duration::ZERO;
        } else {
            self.stall_elapsed = self.stall_elapsed.saturating_add(elapsed);
        }
        self.stall_last_ack = self.acknowledged;
        self.stall_pause_epoch = self.pause_epoch;
        if self.in_flight > 0 && self.stall_elapsed >= self.cfg.downstream_stall_after {
            self.failure = Some("downstream output stalled");
        }
    }

    /// Acknowledge previously submitted frames only when the downstream output
    /// has confirmed its own progress. This is not evidence of audibility.
    pub fn acknowledge_through(&mut self, offset: u64) -> Result<(), &'static str> {
        self.acknowledge_through_at(offset, std::time::Instant::now())
    }

    fn acknowledge_through_at(&mut self, offset: u64, now: std::time::Instant) -> Result<(), &'static str> {
        if offset < self.acknowledged || offset > self.consumed {
            return Err("downstream progress regressed or exceeds submitted frames");
        }
        let frames = (offset - self.acknowledged) as usize;
        self.in_flight -= frames;
        self.acknowledged = offset;
        if self.in_flight == 0 && self.waiting_boundary {
            self.waiting_boundary = false;
            self.wait_clock_floor = Some(now);
        }
        Ok(())
    }

    /// Advance only the controller's waiting time; callers exclude user pause.
    /// The deadline is a policy target, not a bound on blocked native graphs.
    pub fn advance_wait(&mut self, elapsed: Duration) {
        if !self.paused && !self.playing && !self.stopped && !self.waiting_boundary {
            self.waiting = self.waiting.saturating_add(elapsed);
        }
    }

    // Exclude time before the latest late-marker reset or final boundary ACK.
    // A newer boundary reset discards any earlier ambiguous wait interval.
    fn advance_wait_since(&mut self, start: std::time::Instant, end: std::time::Instant) {
        let eligible = self.wait_clock_floor.map_or(start, |at| start.max(at));
        self.advance_wait(end.saturating_duration_since(eligible));
    }
    pub fn state(&mut self) -> State {
        if self.stopped {
            return State::Stopped;
        }
        if self.failure.is_some() {
            return State::Failed;
        }
        if self.paused {
            return State::Paused;
        }
        if self.waiting_boundary && self.in_flight > 0 {
            return State::Waiting;
        }
        if self.eof && self.pcm.is_empty() && self.in_flight == 0 {
            return State::Finished;
        }
        if self.pcm.is_empty() {
            self.playing = false;
            return State::Waiting;
        }
        if self.playing {
            return State::Ready(self.release_reason);
        }
        let reason = if !self.sentence_ends.is_empty() {
            Some(ReleaseReason::Sentence)
        } else if self.eof {
            Some(ReleaseReason::EndOfInput)
        } else if self.pcm.len() + self.in_flight == self.cfg.capacity_frames {
            Some(ReleaseReason::Capacity)
        } else if self.waiting >= self.cfg.max_wait {
            Some(ReleaseReason::Deadline)
        } else if self.estimated_rate().is_some() && self.pcm.len() >= self.target {
            Some(ReleaseReason::EstimatedReserve)
        } else {
            None
        };
        if let Some(why) = reason {
            self.playing = true;
            self.release_reason = why;
            self.waiting = Duration::ZERO;
            State::Ready(why)
        } else {
            State::Waiting
        }
    }

    /// Remove at most `limit` samples for software handoff. Stop at a known
    /// sentence boundary and re-enter buffering before handing off later audio.
    pub fn take(&mut self, limit: usize) -> Vec<f32> {
        if self.stopped || self.failure.is_some() || self.paused || !self.playing || limit == 0 {
            return Vec::new();
        }
        let until_end = self
            .sentence_ends
            .front()
            .map_or(usize::MAX, |&end| (end - self.consumed) as usize);
        let n = limit.min(self.pcm.len()).min(until_end);
        let out = self.pcm.drain(..n).collect();
        self.consumed += n as u64;
        if n > 0 && self.in_flight == 0 {
            self.stall_last_check = std::time::Instant::now();
            self.stall_last_ack = self.acknowledged;
            self.stall_pause_epoch = self.pause_epoch;
            self.stall_elapsed = Duration::ZERO;
        }
        self.in_flight += n;
        if self.sentence_ends.front().is_some_and(|&end| end == self.consumed) {
            self.sentence_ends.pop_front();
            self.playing = false;
            self.waiting_boundary = self.in_flight > 0;
            self.waiting = Duration::ZERO;
        } else if self.pcm.is_empty() {
            self.playing = false;
            self.waiting = Duration::ZERO;
        }
        out
    }
}

/// One consumer's next item; finished is not an audible-completion claim.
#[derive(Debug, PartialEq)]
pub enum TakeResult {
    Frames(Vec<f32>),
    Finished,
    Stopped,
}

/// One producer and one consumer may wait concurrently. `stop` wakes both;
/// no lock is held during a device write. Samples already returned to the
/// consumer require the output session's own stop fence before submission.
pub struct SharedAdaptiveBuffer {
    inner: Mutex<AdaptiveBuffer>,
    changed: Condvar,
}

/// Diagnostic snapshot of software state; these are not audible measurements.
#[derive(Debug, Clone, Copy)]
pub struct BufferMetrics {
    pub pending_frames: usize,
    pub submitted_unacknowledged_frames: usize,
    pub target_frames: usize,
    pub rate: Option<f64>,
    pub pause_epoch: u64,
    pub rate_stale: bool,
}

impl SharedAdaptiveBuffer {
    pub fn metrics(&self) -> Result<BufferMetrics, &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        b.check_downstream_stall();
        if !b.stopped {
            if let Some(error) = b.failure {
                self.changed.notify_all();
                return Err(error);
            }
        }
        b.generation_tick_at(std::time::Instant::now(), 0);
        Ok(BufferMetrics {
            pending_frames: b.queued_frames(),
            submitted_unacknowledged_frames: b.in_flight_frames(),
            target_frames: b.target_frames(),
            rate: b.estimated_rate(),
            pause_epoch: b.pause_epoch,
            rate_stale: b.rate_stale,
        })
    }
    /// Start a period when the backend is actively generating, after callback
    /// and backpressure work has returned. Never include initial model load.
    pub fn generation_start(&self) -> Result<(), &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        if b.stopped {
            return Err("buffer stopped");
        }
        if !b.generation_clock_used && (!b.rates.is_empty() || !b.rate_pending_active.is_zero()) {
            return Err("cannot mix generation sampling protocols");
        }
        if b.stopped || b.failure.is_some() || b.generation_since.is_some() {
            return Err("invalid generation start");
        }
        b.generation_clock_used = true;
        b.generation_since = Some(std::time::Instant::now());
        Ok(())
    }
    /// End the period at callback entry, before copying or blocking on output.
    pub fn generation_end(&self, frames: usize) -> Result<(), &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        if b.stopped {
            return Err("buffer stopped");
        }
        if b.generation_since.is_none() {
            return Err("generation not active");
        }
        b.generation_tick_at(std::time::Instant::now(), frames);
        b.generation_since = None;
        self.changed.notify_all();
        Ok(())
    }
    /// Reject the entire measurement window if a pause or resume occurred
    /// between callback exit and entry, including while the caller was blocked.
    pub fn observe_if_epoch(&self, frames: usize, active: Duration, epoch: u64) -> Result<bool, &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        if b.generation_clock_used {
            return Err("cannot mix generation sampling protocols");
        }
        if b.pause_epoch != epoch || b.paused || b.stopped || active.is_zero() {
            return Ok(false);
        }
        b.observe_generation(frames, active);
        self.changed.notify_all();
        Ok(true)
    }
    pub fn new(cfg: Config) -> Result<Self, &'static str> {
        Ok(Self {
            inner: Mutex::new(AdaptiveBuffer::new(cfg)?),
            changed: Condvar::new(),
        })
    }
    pub fn push_all(&self, mut pcm: &[f32]) -> Result<(), &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        while !pcm.is_empty() {
            if b.stopped {
                return Err("buffer stopped");
            }
            b.check_downstream_stall();
            if let Some(error) = b.failure {
                self.changed.notify_all();
                return Err(error);
            }
            let accepted = b.push(pcm)?;
            pcm = &pcm[accepted..];
            self.changed.notify_all();
            if !pcm.is_empty() && b.queued_frames() + b.in_flight_frames() == b.cfg.capacity_frames {
                let (next, _) = self
                    .changed
                    .wait_timeout(b, Duration::from_millis(25))
                    .map_err(|_| "buffer lock poisoned")?;
                b = next;
            }
        }
        Ok(())
    }
    pub fn sentence_end(&self) -> Result<(), &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        b.sentence_end()?;
        self.changed.notify_all();
        Ok(())
    }
    /// Bind the planned end to the exact accepted output offset; never infer
    /// it from a callback count or a lossy cross-isolate message.
    pub fn sentence_end_at(&self, offset: u64) -> Result<(), &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        if offset != b.written {
            return Err("sentence boundary offset mismatch");
        }
        b.sentence_end()?;
        self.changed.notify_all();
        Ok(())
    }
    pub fn end_input(&self) -> Result<(), &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        b.end_input()?;
        self.changed.notify_all();
        Ok(())
    }
    pub fn observe_generation(&self, frames: usize, active: Duration) -> Result<(), &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        if b.generation_clock_used {
            return Err("cannot mix generation sampling protocols");
        }
        b.observe_generation(frames, active);
        self.changed.notify_all();
        Ok(())
    }
    pub fn acknowledge_through(&self, offset: u64) -> Result<(), &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        b.acknowledge_through(offset)?;
        self.changed.notify_all();
        Ok(())
    }
    pub fn pause(&self, paused: bool) -> Result<(), &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        b.set_paused(paused);
        self.changed.notify_all();
        Ok(())
    }
    pub fn stop(&self) -> Result<(), &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        b.stop();
        self.changed.notify_all();
        Ok(())
    }
    /// Wait for output with an explicit terminal state. Only one consumer may
    /// call this at a time. Stop takes precedence once observed under the lock.
    pub fn take_blocking_status(&self, limit: usize) -> Result<TakeResult, &'static str> {
        self.take_inner(limit)
    }

    /// Wait for a chunk to submit, or return `None` after Stop/EOF. Callers
    /// must not equate this handoff with hardware presentation.
    pub fn take_blocking(&self, limit: usize) -> Result<Option<Vec<f32>>, &'static str> {
        match self.take_inner(limit)? {
            TakeResult::Frames(v) => Ok(Some(v)),
            TakeResult::Stopped | TakeResult::Finished => Ok(None),
        }
    }

    fn take_inner(&self, limit: usize) -> Result<TakeResult, &'static str> {
        self.take_inner_with_clock(
            limit,
            std::time::Instant::now,
            #[cfg(test)]
            None,
            #[cfg(test)]
            false,
        )
    }

    fn take_inner_with_clock<F: Fn() -> std::time::Instant>(
        &self,
        limit: usize,
        now: F,
        #[cfg(test)] wait_started: Option<&std::sync::mpsc::Sender<std::time::Instant>>,
        #[cfg(test)] legacy_control: bool,
    ) -> Result<TakeResult, &'static str> {
        if limit == 0 {
            return Err("zero take limit");
        }
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        loop {
            b.check_downstream_stall();
            match b.state() {
                State::Stopped => return Ok(TakeResult::Stopped),
                State::Finished => return Ok(TakeResult::Finished),
                State::Failed => {
                    let error = b.failure.unwrap_or("buffer failed");
                    self.changed.notify_all();
                    return Err(error);
                }
                State::Ready(_) => {
                    let out = b.take(limit);
                    self.changed.notify_all();
                    if !out.is_empty() {
                        return Ok(TakeResult::Frames(out));
                    }
                }
                State::Paused => b = self.changed.wait(b).map_err(|_| "buffer lock poisoned")?,
                State::Waiting => {
                    let start = now();
                    let pause_epoch = b.pause_epoch;
                    #[cfg(test)]
                    if let Some(notify) = wait_started {
                        let _ = notify.send(start);
                    }
                    let (next, _) = self
                        .changed
                        .wait_timeout(b, Duration::from_millis(25))
                        .map_err(|_| "buffer lock poisoned")?;
                    b = next;
                    // A pause/resume may both occur while this thread is
                    // unscheduled. Discard that ambiguous interval entirely.
                    if b.pause_epoch == pause_epoch {
                        #[cfg(test)]
                        if legacy_control {
                            b.advance_wait(now().saturating_duration_since(start));
                        } else {
                            b.advance_wait_since(start, now());
                        }
                        #[cfg(not(test))]
                        b.advance_wait_since(start, now());
                    }
                }
            }
        }
    }
}
