use super::*;
use std::sync::Mutex;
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

#[test]
fn optional_prefetch_crosses_with_reserve_or_low_downstream() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    b.enable_boundary_prefetch().unwrap();
    b.push(&[1.; 20]).unwrap();
    b.sentence_end().unwrap();
    b.push(&[3.; 19]).unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::Sentence));
    assert_eq!(b.take(20), vec![1.; 20]);
    assert_eq!(b.state(), State::Waiting);
    b.acknowledge_through(10).unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::DownstreamLow));
    assert_eq!(b.take(19), vec![3.; 19]);
    b.acknowledge_through(39).unwrap();
    assert!(b.enable_boundary_prefetch().is_err());
}

#[test]
fn optional_prefetch_crosses_when_reserve_target_is_met() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    b.enable_boundary_prefetch().unwrap();
    b.push(&[1.; 20]).unwrap();
    b.sentence_end().unwrap();
    b.push(&[3.; 19]).unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::Sentence));
    assert_eq!(b.take(20), vec![1.; 20]);
    assert_eq!(b.state(), State::Waiting);
    b.push(&[3.]).unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::EstimatedReserve));
    assert_eq!(b.take(20), vec![3.; 20]);
}

#[test]
fn optional_prefetch_can_flush_a_short_final_tail() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    b.enable_boundary_prefetch().unwrap();
    b.push(&[1.; 20]).unwrap();
    b.sentence_end().unwrap();
    b.push(&[3.]).unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::Sentence));
    assert_eq!(b.take(20), vec![1.; 20]);
    assert_eq!(b.state(), State::Waiting);
    b.end_input().unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::EstimatedReserve));
    assert_eq!(b.take(1), [3.]);
    b.acknowledge_through(21).unwrap();
    assert_eq!(b.state(), State::Finished);
}

#[test]
fn low_downstream_does_not_emit_missing_audio_or_bypass_pause() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    b.enable_boundary_prefetch().unwrap();
    b.push(&[1.; 20]).unwrap();
    b.sentence_end().unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::Sentence));
    assert_eq!(b.take(20), vec![1.; 20]);
    b.acknowledge_through(10).unwrap();
    assert_eq!(b.state(), State::Waiting);
    b.set_paused(true);
    b.push(&[2.]).unwrap();
    assert_eq!(b.state(), State::Paused);
    b.set_paused(false);
    assert_eq!(b.state(), State::Ready(ReleaseReason::DownstreamLow));
    assert_eq!(b.take(1), [2.]);
}

#[test]
fn full_ack_releases_queued_or_later_arriving_pcm_without_deadline() {
    for queued_before_ack in [true, false] {
        let mut b = AdaptiveBuffer::new(config()).unwrap();
        b.enable_boundary_prefetch().unwrap();
        b.push(&[1.; 20]).unwrap();
        b.sentence_end().unwrap();
        assert_eq!(b.state(), State::Ready(ReleaseReason::Sentence));
        assert_eq!(b.take(20), vec![1.; 20]);
        if queued_before_ack {
            b.push(&[2.]).unwrap();
        }
        assert_eq!(b.state(), State::Waiting);
        b.acknowledge_through(20).unwrap();
        if !queued_before_ack {
            assert_eq!(b.state(), State::Waiting);
            b.push(&[2.]).unwrap();
        }
        assert_eq!(b.state(), State::Ready(ReleaseReason::DownstreamLow));
        assert_eq!(b.take(1), [2.]);
    }
}

#[test]
fn full_ack_without_prefetch_keeps_the_sentence_fence() {
    let mut b = fenced();
    b.acknowledge_through(2).unwrap();
    assert_eq!(b.state(), State::Waiting);
    b.advance_wait(Duration::from_millis(100));
    assert_eq!(b.state(), State::Ready(ReleaseReason::Deadline));
}

#[test]
fn late_boundary_after_full_ack_keeps_urgent_delivery() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    b.enable_boundary_prefetch().unwrap();
    b.push(&[1.; 20]).unwrap();
    b.advance_wait(Duration::from_millis(100));
    assert!(matches!(b.state(), State::Ready(_)));
    assert_eq!(b.take(20), vec![1.; 20]);
    b.acknowledge_through(20).unwrap();
    b.sentence_end().unwrap();
    b.push(&[2.]).unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::DownstreamLow));
    assert_eq!(b.take(1), [2.]);
}

#[test]
fn shared_consumer_wakes_after_a_full_downstream_ack() {
    use std::sync::{mpsc, Arc};
    let b = Arc::new(SharedAdaptiveBuffer::new(config()).unwrap());
    b.enable_boundary_prefetch().unwrap();
    b.push_all(&[1.; 20]).unwrap();
    b.sentence_end().unwrap();
    b.push_all(&[2.]).unwrap();
    assert_eq!(b.take_blocking(20).unwrap().unwrap(), vec![1.; 20]);
    let (tx, rx) = mpsc::channel();
    let (waiting_tx, waiting_rx) = mpsc::channel();
    let other = Arc::clone(&b);
    let worker = std::thread::spawn(move || {
        tx.send(other.take_inner_with_clock(1, Instant::now, Some(&waiting_tx), false))
            .unwrap()
    });
    waiting_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    b.acknowledge_through(20).unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2)).unwrap().unwrap(),
        TakeResult::Frames(vec![2.])
    );
    worker.join().unwrap();
}

#[test]
fn empty_boundary_cannot_bypass_initial_buffering() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    b.enable_boundary_prefetch().unwrap();
    assert!(b.sentence_end().is_err());
    b.push(&[1.]).unwrap();
    assert_eq!(b.state(), State::Waiting);
}

#[test]
fn startup_arrival_excludes_consumer_wait_started_before_first_pcm() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    let before_arrival = Instant::now() - Duration::from_secs(5);
    b.push(&[1.]).unwrap();
    b.advance_wait_since(before_arrival, Instant::now());
    assert!(b.waiting < Duration::from_secs(1));
    assert_eq!(b.state(), State::Waiting);
}

#[test]
fn low_downstream_reserve_releases_audio_after_unmarked_queue_exhaustion() {
    let mut b = AdaptiveBuffer::new(config()).unwrap();
    b.enable_boundary_prefetch().unwrap();
    b.push(&[1.0; 20]).unwrap();
    b.advance_wait(Duration::from_millis(100));
    assert_eq!(b.state(), State::Ready(ReleaseReason::Deadline));
    assert_eq!(b.take(20).len(), 20);
    b.push(&[2.0; 2]).unwrap();
    assert_eq!(b.state(), State::Waiting, "healthy downstream reserve still waits");
    b.acknowledge_through_at(11, Instant::now()).unwrap();
    assert_eq!(b.state(), State::Ready(ReleaseReason::DownstreamLow));
    assert_eq!(b.take(2), [2.0, 2.0]);
}

#[test]
fn unmarked_exhaustion_respects_prefetch_pause_and_stop() {
    for prefetch in [false, true] {
        let mut b = AdaptiveBuffer::new(config()).unwrap();
        if prefetch {
            b.enable_boundary_prefetch().unwrap();
        }
        b.push(&[1.0; 20]).unwrap();
        b.advance_wait(Duration::from_millis(100));
        assert_eq!(b.state(), State::Ready(ReleaseReason::Deadline));
        assert_eq!(b.take(20).len(), 20);
        b.acknowledge_through_at(20, Instant::now()).unwrap();
        b.push(&[2.0; 2]).unwrap();
        b.set_paused(true);
        assert_eq!(b.state(), State::Paused);
        b.set_paused(false);
        assert_eq!(
            b.state(),
            if prefetch {
                State::Ready(ReleaseReason::DownstreamLow)
            } else {
                State::Waiting
            }
        );
        b.stop();
        assert_eq!(b.state(), State::Stopped);
    }
}
