//! Blocking producer/consumer adapter around the adaptive buffer policy.
//! Device playback remains the caller's responsibility.

use super::*;
use std::sync::{Condvar, Mutex};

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
    pub(super) inner: Mutex<AdaptiveBuffer>,
    pub(super) changed: Condvar,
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
        b.start_generation_at(std::time::Instant::now())
    }
    /// End the period at callback entry, before copying or blocking on output.
    pub fn generation_end(&self, frames: usize) -> Result<(), &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        b.end_generation_at(std::time::Instant::now(), frames)?;
        self.changed.notify_all();
        Ok(())
    }
    /// Reject the entire measurement window if a pause or resume occurred
    /// between callback exit and entry, including while the caller was blocked.
    pub fn observe_if_epoch(&self, frames: usize, active: Duration, epoch: u64) -> Result<bool, &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        let accepted = b.observe_if_epoch(frames, active, epoch)?;
        if accepted {
            self.changed.notify_all();
        }
        Ok(accepted)
    }
    pub fn new(cfg: Config) -> Result<Self, &'static str> {
        Ok(Self {
            inner: Mutex::new(AdaptiveBuffer::new(cfg)?),
            changed: Condvar::new(),
        })
    }
    /// Enable reserve-checked delivery across sentence boundaries before PCM starts.
    pub fn enable_boundary_prefetch(&self) -> Result<(), &'static str> {
        let mut b = self.inner.lock().map_err(|_| "buffer lock poisoned")?;
        b.enable_boundary_prefetch()?;
        self.changed.notify_all();
        Ok(())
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
        b.sentence_end_at_offset(offset)?;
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

    pub(super) fn take_inner_with_clock<F: Fn() -> std::time::Instant>(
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
