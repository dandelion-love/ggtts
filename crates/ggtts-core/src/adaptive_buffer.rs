//! Opt-in bounded software-output controller.
//!
//! A caller integrates this module with an output backend and must opt in.
//! Its queue represents samples available to submit, not samples heard. A caller
//! must separately honor pause/stop on the device and use a presentation signal
//! before claiming an audible break. Rates and finite-horizon targets are
//! estimates, never guarantees. Sentence markers must come from a trusted plan.

use std::collections::VecDeque;
use std::time::Duration;

/// Initial maximum buffer wait for interactive playback.
pub const DEFAULT_PLAYBACK_WAIT_MS: u32 = 7_000;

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

// Policy is separate from the blocking producer/consumer adapter.
mod shared;
pub use shared::{BufferMetrics, SharedAdaptiveBuffer, TakeResult};

#[cfg(test)]
#[path = "adaptive_buffer/boundary_wait_tests.rs"]
mod boundary_wait_accounting_tests;
#[cfg(test)]
#[path = "adaptive_buffer/tests.rs"]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseReason {
    Sentence,
    EndOfInput,
    EstimatedReserve,
    /// Downstream reserve is low and queued audio can prevent a gap.
    DownstreamLow,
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
    /// A prefetch boundary drained before queued audio became available.
    urgent_boundary: bool,
    prefetch_at_boundary: bool,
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
            urgent_boundary: false,
            prefetch_at_boundary: false,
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

    /// Permit crossing a sentence boundary while earlier output remains in
    /// flight when the next reserve meets the target, input has ended, or
    /// downstream reserve is low enough that withholding PCM risks a gap.
    /// Must be enabled before the producer writes any PCM.
    pub fn enable_boundary_prefetch(&mut self) -> Result<(), &'static str> {
        if self.written != 0 || self.eof || self.stopped || self.failure.is_some() {
            return Err("boundary prefetch must be enabled before output starts");
        }
        self.prefetch_at_boundary = true;
        Ok(())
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
        if self.written == 0 && n > 0 {
            // Startup reserve can only accumulate after the first PCM arrives.
            // Do not charge a consumer wait that began during model inference.
            self.wait_clock_floor = Some(std::time::Instant::now());
        }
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
        if self.written == 0 {
            return Err("sentence boundary before audio");
        }
        if self.written == self.consumed {
            // A marker may arrive just after the consumer submitted the last
            // sample. Re-gate future output; it is not an error or a new sample.
            self.playing = false;
            self.waiting_boundary = self.in_flight > 0;
            self.waiting = Duration::ZERO;
            if !self.waiting_boundary {
                self.urgent_boundary = self.prefetch_at_boundary;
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
            self.urgent_boundary = self.prefetch_at_boundary;
            self.wait_clock_floor = Some(now);
        }
        Ok(())
    }

    /// Advance only the controller's waiting time; callers exclude user pause.
    /// The deadline is a policy target, not a bound on blocked native graphs.
    pub fn advance_wait(&mut self, elapsed: Duration) {
        if self.written > 0 && !self.paused && !self.playing && !self.stopped && !self.waiting_boundary {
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
            if self.prefetch_at_boundary && !self.pcm.is_empty() {
                let reason = if self.eof || self.pcm.len() >= self.target {
                    Some(ReleaseReason::EstimatedReserve)
                } else if self.in_flight <= self.cfg.min_frames {
                    Some(ReleaseReason::DownstreamLow)
                } else {
                    None
                };
                if let Some(reason) = reason {
                    self.waiting_boundary = false;
                    self.playing = true;
                    self.release_reason = reason;
                    self.waiting = Duration::ZERO;
                    return State::Ready(reason);
                }
            }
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
        // An unmarked chunk can drain the software queue without entering
        // `waiting_boundary`. Once playback has started, do not hold the next
        // queued audio while the downstream reserve is already low.
        if self.prefetch_at_boundary && self.consumed > 0 && self.in_flight <= self.cfg.min_frames {
            self.urgent_boundary = false;
            self.playing = true;
            self.release_reason = ReleaseReason::DownstreamLow;
            self.waiting = Duration::ZERO;
            self.wait_clock_floor = None;
            return State::Ready(self.release_reason);
        }
        if self.urgent_boundary {
            self.urgent_boundary = false;
            self.playing = true;
            self.release_reason = ReleaseReason::DownstreamLow;
            self.waiting = Duration::ZERO;
            self.wait_clock_floor = None;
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
            self.wait_clock_floor = None;
            State::Ready(why)
        } else {
            State::Waiting
        }
    }

    // These operations belong to the policy even when a synchronized adapter
    // supplies the clock and wakeups. Keeping them here prevents the adapter
    // from implementing a second interpretation of rate and boundary state.
    fn start_generation_at(&mut self, now: std::time::Instant) -> Result<(), &'static str> {
        if self.stopped {
            return Err("buffer stopped");
        }
        if !self.generation_clock_used && (!self.rates.is_empty() || !self.rate_pending_active.is_zero()) {
            return Err("cannot mix generation sampling protocols");
        }
        if self.stopped || self.failure.is_some() || self.generation_since.is_some() {
            return Err("invalid generation start");
        }
        self.generation_clock_used = true;
        self.generation_since = Some(now);
        Ok(())
    }

    fn end_generation_at(&mut self, now: std::time::Instant, frames: usize) -> Result<(), &'static str> {
        if self.stopped {
            return Err("buffer stopped");
        }
        if self.generation_since.is_none() {
            return Err("generation not active");
        }
        self.generation_tick_at(now, frames);
        self.generation_since = None;
        Ok(())
    }

    fn observe_if_epoch(&mut self, frames: usize, active: Duration, epoch: u64) -> Result<bool, &'static str> {
        if self.generation_clock_used {
            return Err("cannot mix generation sampling protocols");
        }
        if self.pause_epoch != epoch || self.paused || self.stopped || active.is_zero() {
            return Ok(false);
        }
        self.observe_generation(frames, active);
        Ok(true)
    }

    fn sentence_end_at_offset(&mut self, offset: u64) -> Result<(), &'static str> {
        if offset != self.written {
            return Err("sentence boundary offset mismatch");
        }
        self.sentence_end()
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
