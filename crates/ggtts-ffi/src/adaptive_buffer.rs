//! Opt-in bounded adaptive software output.
use super::{guard, Fail, GGTTS_ERR_ARG, GGTTS_ERR_ENGINE, GGTTS_ERR_HANDLE, GGTTS_ERR_STOPPED};
use ggtts_core::adaptive_buffer::{Config, SharedAdaptiveBuffer};
use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex, OnceLock,
};
use std::time::Duration;

static NEXT: AtomicU64 = AtomicU64::new(1);
struct Entry {
    buffer: SharedAdaptiveBuffer,
    taking: AtomicBool,
    pushing: AtomicBool,
    clock_attached: AtomicBool,
    retired: AtomicBool,
    lifecycle: Mutex<()>,
    rate_hz: u32,
}
struct TakeGuard<'a>(&'a AtomicBool);
impl Drop for TakeGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
static ITEMS: OnceLock<Mutex<HashMap<u64, Arc<Entry>>>> = OnceLock::new();
fn items() -> &'static Mutex<HashMap<u64, Arc<Entry>>> {
    ITEMS.get_or_init(|| Mutex::new(HashMap::new()))
}
fn get(id: u64) -> Result<Arc<Entry>, Fail> {
    items()
        .lock()
        .map_err(|_| (GGTTS_ERR_ENGINE, "adaptive registry poisoned".into()))?
        .get(&id)
        .cloned()
        .ok_or((GGTTS_ERR_HANDLE, "unknown adaptive buffer".into()))
}
fn err(e: &'static str) -> Fail {
    (
        if e == "buffer stopped" {
            GGTTS_ERR_STOPPED
        } else {
            GGTTS_ERR_ENGINE
        },
        e.into(),
    )
}

/// Version 1 uses mono frame counts and millisecond durations.
#[repr(C)]
pub struct AdaptiveConfig {
    pub size: usize,
    pub rate_hz: u32,
    pub capacity_frames: usize,
    pub min_frames: usize,
    pub initial_frames: usize,
    pub horizon_frames: usize,
    pub hysteresis_frames: usize,
    pub max_wait_ms: u64,
    pub downstream_stall_ms: u64,
    pub rate_window_min_ms: u64,
    pub rate_stale_ms: u64,
}
/// Write an ID only on success; all fields of this version are required.
/// The software controller is available; this does not claim a device output backend.
#[no_mangle]
pub extern "C" fn ggtts_adaptive_available() -> u32 {
    1
}
#[no_mangle]
pub unsafe extern "C" fn ggtts_adaptive_new(config: *const AdaptiveConfig, out: *mut u64) -> i32 {
    guard(|| {
        if config.is_null() || out.is_null() {
            return Err((GGTTS_ERR_ARG, "null adaptive config or ID".into()));
        }
        // Only the leading size field needs to be readable before validation.
        let size = unsafe { config.cast::<usize>().read() };
        if size != std::mem::size_of::<AdaptiveConfig>() {
            return Err((GGTTS_ERR_ARG, "unsupported adaptive config size".into()));
        }
        let c = unsafe { &*config };
        if c.size != std::mem::size_of::<AdaptiveConfig>()
            || c.rate_hz > 768_000
            || c.capacity_frames > 10_000_000
            || [
                c.max_wait_ms,
                c.downstream_stall_ms,
                c.rate_window_min_ms,
                c.rate_stale_ms,
            ]
            .into_iter()
            .any(|v| v > 3_600_000)
        {
            return Err((GGTTS_ERR_ARG, "adaptive configuration out of bounds".into()));
        }
        let cfg = Config {
            rate_hz: c.rate_hz,
            capacity_frames: c.capacity_frames,
            min_frames: c.min_frames,
            initial_frames: c.initial_frames,
            horizon_frames: c.horizon_frames,
            hysteresis_frames: c.hysteresis_frames,
            max_wait: Duration::from_millis(c.max_wait_ms),
            downstream_stall_after: Duration::from_millis(c.downstream_stall_ms),
            rate_window_min: Duration::from_millis(c.rate_window_min_ms),
            rate_no_progress_after: Duration::from_millis(c.rate_stale_ms),
        };
        let buffer = Arc::new(Entry {
            buffer: SharedAdaptiveBuffer::new(cfg).map_err(|e| (GGTTS_ERR_ARG, e.into()))?,
            taking: AtomicBool::new(false),
            pushing: AtomicBool::new(false),
            clock_attached: AtomicBool::new(false),
            retired: AtomicBool::new(false),
            lifecycle: Mutex::new(()),
            rate_hz: c.rate_hz,
        });
        let id = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| (GGTTS_ERR_ENGINE, "adaptive id exhausted".into()))?;
        items()
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "adaptive registry poisoned".into()))?
            .insert(id, buffer);
        unsafe { *out = id };
        Ok(())
    })
}
/// Allow buffered output to cross a sentence boundary when the next reserve is
/// sufficient. This opt-in must happen before the first PCM is submitted.
#[no_mangle]
pub extern "C" fn ggtts_adaptive_enable_boundary_prefetch(id: u64) -> i32 {
    guard(|| {
        let entry = get(id)?;
        let _life = entry
            .lifecycle
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "buffer lifecycle poisoned".into()))?;
        if entry.retired.load(Ordering::Acquire) {
            return Err((GGTTS_ERR_HANDLE, "adaptive buffer was freed".into()));
        }
        entry
            .buffer
            .enable_boundary_prefetch()
            .map_err(|message| (GGTTS_ERR_ARG, message.into()))
    })
}

#[no_mangle]
pub unsafe extern "C" fn ggtts_adaptive_push(id: u64, data: *const f32, len: usize, rate_hz: u32) -> i32 {
    guard(|| {
        if data.is_null() || len > isize::MAX as usize / std::mem::size_of::<f32>() {
            return Err((GGTTS_ERR_ARG, "invalid PCM".into()));
        }
        let entry = get(id)?;
        if rate_hz != entry.rate_hz {
            return Err((GGTTS_ERR_ARG, "PCM sample rate differs from adaptive buffer".into()));
        }
        if entry
            .pushing
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return Err((GGTTS_ERR_ARG, "adaptive buffer already has a producer".into()));
        }
        let _push_guard = TakeGuard(&entry.pushing);
        let data = unsafe { std::slice::from_raw_parts(data, len) };
        entry.buffer.push_all(data).map_err(err)
    })
}
#[no_mangle]
pub unsafe extern "C" fn ggtts_adaptive_take(id: u64, limit: usize, out: *mut *mut f32, len: *mut usize) -> i32 {
    guard(|| {
        if out.is_null() || len.is_null() {
            return Err((GGTTS_ERR_ARG, "null output".into()));
        }
        unsafe {
            *out = std::ptr::null_mut();
            *len = 0;
        }
        let entry = get(id)?;
        if entry
            .taking
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return Err((GGTTS_ERR_ARG, "adaptive buffer already has a consumer".into()));
        }
        let _take_guard = TakeGuard(&entry.taking);
        match entry.buffer.take_blocking_status(limit).map_err(err)? {
            ggtts_core::adaptive_buffer::TakeResult::Stopped => {
                return Err((GGTTS_ERR_STOPPED, "buffer stopped".into()))
            }
            ggtts_core::adaptive_buffer::TakeResult::Finished => {}
            ggtts_core::adaptive_buffer::TakeResult::Frames(samples) => {
                let mut samples = samples.into_boxed_slice();
                unsafe {
                    *len = samples.len();
                    *out = samples.as_mut_ptr();
                }
                std::mem::forget(samples);
            }
        }
        Ok(())
    })
}
#[no_mangle]
pub extern "C" fn ggtts_adaptive_boundary(id: u64, offset: u64) -> i32 {
    guard(|| get(id)?.buffer.sentence_end_at(offset).map_err(err))
}
#[no_mangle]
pub extern "C" fn ggtts_adaptive_end(id: u64) -> i32 {
    guard(|| get(id)?.buffer.end_input().map_err(err))
}
#[no_mangle]
pub extern "C" fn ggtts_adaptive_ack(id: u64, offset: u64) -> i32 {
    guard(|| get(id)?.buffer.acknowledge_through(offset).map_err(err))
}
/// `rate_millionths == -1` means insufficient samples, not zero rate.
#[repr(C)]
pub struct AdaptiveMetrics {
    pending: usize,
    in_flight: usize,
    target: usize,
    rate_millionths: i64,
    pause_epoch: u64,
    rate_stale: i32,
}
#[no_mangle]
pub unsafe extern "C" fn ggtts_adaptive_metrics(id: u64, out: *mut AdaptiveMetrics) -> i32 {
    guard(|| {
        if out.is_null() {
            return Err((GGTTS_ERR_ARG, "null metrics".into()));
        }
        let m = get(id)?.buffer.metrics().map_err(err)?;
        unsafe {
            *out = AdaptiveMetrics {
                pending: m.pending_frames,
                in_flight: m.submitted_unacknowledged_frames,
                target: m.target_frames,
                rate_millionths: m.rate.map_or(-1, |v| (v * 1_000_000.0) as i64),
                pause_epoch: m.pause_epoch,
                rate_stale: i32::from(m.rate_stale),
            };
        }
        Ok(())
    })
}
#[no_mangle]
pub extern "C" fn ggtts_adaptive_stop(id: u64) -> i32 {
    guard(|| get(id)?.buffer.stop().map_err(err))
}
#[no_mangle]
pub extern "C" fn ggtts_adaptive_free(id: u64) -> i32 {
    guard(|| {
        let buffer = items()
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "adaptive registry poisoned".into()))?
            .remove(&id)
            .ok_or((GGTTS_ERR_HANDLE, "unknown adaptive buffer".into()))?;
        let _life = buffer
            .lifecycle
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "buffer lifecycle poisoned".into()))?;
        buffer.retired.store(true, Ordering::Release);
        buffer.buffer.stop().map_err(err)
    })
}

// A single pre-rate monotonic clock. The same lock orders tick and pause, so
// monitor and producer never report overlapping intervals.
struct ClockState {
    since: Option<std::time::Instant>,
    unbound_active: Duration,
    pending_frames: usize,
    first_recorded: bool,
    first_frozen: bool,
    epoch: u64,
    started_epoch: u64,
    paused: bool,
    stopped: bool,
    buffer: Option<Arc<Entry>>,
}
struct RateClock {
    state: Mutex<ClockState>,
}
static CLOCK_NEXT: AtomicU64 = AtomicU64::new(1);
static CLOCKS: OnceLock<Mutex<HashMap<u64, Arc<RateClock>>>> = OnceLock::new();
fn clocks() -> &'static Mutex<HashMap<u64, Arc<RateClock>>> {
    CLOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}
fn clock_get(id: u64) -> Result<Arc<RateClock>, Fail> {
    clocks()
        .lock()
        .map_err(|_| (GGTTS_ERR_ENGINE, "clock registry poisoned".into()))?
        .get(&id)
        .cloned()
        .ok_or((GGTTS_ERR_HANDLE, "unknown adaptive clock".into()))
}
/// Snapshot the reserve associated with a render's clock. Before the first PCM
/// establishes a rate the clock is unbound and no reserve is available.
pub(crate) fn clock_planning_reserve(id: u64) -> Result<Option<ggtts_core::planning::PlaybackReserve>, Fail> {
    let clock = clock_get(id)?;
    let buffer = {
        let state = clock
            .state
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "clock state poisoned".into()))?;
        if state.stopped {
            return Err((GGTTS_ERR_STOPPED, "adaptive clock stopped".into()));
        }
        state.buffer.clone()
    };
    let Some(buffer) = buffer else {
        return Ok(None);
    };
    if buffer.retired.load(Ordering::Acquire) {
        return Err((GGTTS_ERR_STOPPED, "adaptive buffer freed".into()));
    }
    let metrics = buffer.buffer.metrics().map_err(err)?;
    Ok(Some(ggtts_core::planning::PlaybackReserve {
        available: metrics
            .pending_frames
            .saturating_add(metrics.submitted_unacknowledged_frames),
        target: metrics.target_frames,
    }))
}

impl Drop for RateClock {
    fn drop(&mut self) {
        if let Ok(state) = self.state.get_mut() {
            if let Some(b) = state.buffer.take() {
                b.clock_attached.store(false, Ordering::Release);
            }
        }
    }
}
impl ClockState {
    // First PCM was timestamped before rate-specific activation. No wall time
    // spent in activation is included in the frozen pre-bind interval.
    fn record_first(&mut self, frames: usize) -> Result<bool, Fail> {
        if self.stopped {
            return Err((GGTTS_ERR_STOPPED, "adaptive clock stopped".into()));
        }
        if self.first_recorded || !self.first_frozen || self.since.is_some() {
            return Err((GGTTS_ERR_ARG, "invalid first PCM clock record".into()));
        }
        let buffer = self
            .buffer
            .as_ref()
            .ok_or((GGTTS_ERR_ARG, "clock is not bound".into()))?;
        if buffer.retired.load(Ordering::Acquire) {
            return Err((GGTTS_ERR_STOPPED, "adaptive buffer freed".into()));
        }
        self.first_recorded = true;
        if self.paused || self.started_epoch != self.epoch {
            self.unbound_active = Duration::ZERO;
            self.pending_frames = 0;
            return Ok(false);
        }
        let elapsed = std::mem::take(&mut self.unbound_active);
        self.pending_frames = self
            .pending_frames
            .checked_add(frames)
            .ok_or((GGTTS_ERR_ENGINE, "clock frame count overflow".into()))?;
        if elapsed.is_zero() {
            return Ok(false);
        }
        let epoch = buffer.buffer.metrics().map_err(err)?.pause_epoch;
        let accepted = buffer
            .buffer
            .observe_if_epoch(self.pending_frames, elapsed, epoch)
            .map_err(err)?;
        if accepted {
            self.pending_frames = 0;
        }
        Ok(accepted)
    }
    fn tick_at(&mut self, now: std::time::Instant, frames: usize, end: bool) -> Result<bool, Fail> {
        if self.stopped {
            return Err((GGTTS_ERR_STOPPED, "adaptive clock stopped".into()));
        }
        let Some(since) = self.since else {
            return Ok(false);
        };
        let valid = !self.paused && self.started_epoch == self.epoch;
        // Preserve active generation across boundary-only callbacks before the
        // first PCM supplies a sample rate; callback work remains excluded.
        if self.buffer.is_none() {
            if frames != 0 {
                return Err((GGTTS_ERR_ARG, "bind a rate before reporting PCM".into()));
            }
            if end {
                self.first_frozen = true;
            }
            if valid {
                self.unbound_active = self.unbound_active.saturating_add(now.saturating_duration_since(since));
                self.since = if end { None } else { Some(now) };
            } else {
                self.unbound_active = Duration::ZERO;
                if end {
                    self.since = None;
                }
            }
            return Ok(false);
        }
        let buffer = self.buffer.as_ref().unwrap();
        if buffer.retired.load(Ordering::Acquire) {
            return Err((GGTTS_ERR_STOPPED, "adaptive buffer freed".into()));
        }
        // Once pause intersects a generation, monitor ticks cannot make the
        // callback's entire sample valid again. The callback closes it; only
        // a subsequent explicit start opens a new window.
        if !valid {
            self.unbound_active = Duration::ZERO;
            self.pending_frames = 0;
            if end {
                self.since = None;
            }
            return Ok(false);
        }
        let elapsed = now.saturating_duration_since(since).saturating_add(self.unbound_active);
        self.unbound_active = Duration::ZERO;
        self.since = if end { None } else { Some(now) };
        self.pending_frames = self
            .pending_frames
            .checked_add(frames)
            .ok_or((GGTTS_ERR_ENGINE, "clock frame count overflow".into()))?;
        if elapsed.is_zero() {
            return Ok(false);
        }
        let epoch = buffer.buffer.metrics().map_err(err)?.pause_epoch;
        let accepted = buffer
            .buffer
            .observe_if_epoch(self.pending_frames, elapsed, epoch)
            .map_err(err)?;
        if accepted {
            self.pending_frames = 0;
        }
        Ok(accepted)
    }
}
/// Create before native render, after model load. The handle is independently owned.
#[no_mangle]
pub unsafe extern "C" fn ggtts_adaptive_clock_new(out: *mut u64) -> i32 {
    guard(|| {
        if out.is_null() {
            return Err((GGTTS_ERR_ARG, "null clock ID".into()));
        }
        let id = CLOCK_NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| (GGTTS_ERR_ENGINE, "clock IDs exhausted".into()))?;
        let state = ClockState {
            since: None,
            unbound_active: Duration::ZERO,
            pending_frames: 0,
            first_recorded: false,
            first_frozen: false,
            epoch: 0,
            started_epoch: 0,
            paused: false,
            stopped: false,
            buffer: None,
        };
        clocks()
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "clock registry poisoned".into()))?
            .insert(
                id,
                Arc::new(RateClock {
                    state: Mutex::new(state),
                }),
            );
        unsafe {
            *out = id;
        }
        Ok(())
    })
}
#[no_mangle]
pub extern "C" fn ggtts_adaptive_clock_start(id: u64) -> i32 {
    guard(|| {
        let clock = clock_get(id)?;
        let mut s = clock
            .state
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "clock poisoned".into()))?;
        if s.stopped {
            return Err((GGTTS_ERR_STOPPED, "adaptive clock stopped".into()));
        }
        if s.since.is_some() {
            return Err((GGTTS_ERR_ARG, "clock already running".into()));
        }
        s.since = Some(std::time::Instant::now());
        s.first_frozen = false;
        s.started_epoch = s.epoch;
        Ok(())
    })
}
#[no_mangle]
pub extern "C" fn ggtts_adaptive_clock_bind(id: u64, buffer_id: u64) -> i32 {
    guard(|| {
        let buffer = get(buffer_id)?;
        let clock = clock_get(id)?;
        let mut s = clock
            .state
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "clock poisoned".into()))?;
        if s.stopped {
            return Err((GGTTS_ERR_STOPPED, "adaptive clock stopped".into()));
        }
        let life = buffer
            .lifecycle
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "buffer lifecycle poisoned".into()))?;
        if buffer.retired.load(Ordering::Acquire) {
            return Err((GGTTS_ERR_HANDLE, "adaptive buffer was freed".into()));
        }
        if s.buffer.is_some()
            || buffer
                .clock_attached
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
                .is_err()
        {
            return Err((GGTTS_ERR_ARG, "clock or buffer already bound".into()));
        }
        if let Err(e) = buffer.buffer.pause(s.paused) {
            buffer.clock_attached.store(false, Ordering::Release);
            return Err(err(e));
        }
        drop(life);
        s.buffer = Some(buffer);
        Ok(())
    })
}
/// ABI 11: after freezing the unbound clock and binding, account the first
/// validated PCM once without including buffer activation time.
#[no_mangle]
pub extern "C" fn ggtts_adaptive_clock_record_first(id: u64, frames: usize) -> i32 {
    guard(|| {
        let clock = clock_get(id)?;
        let mut s = clock
            .state
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "clock poisoned".into()))?;
        s.record_first(frames)?;
        Ok(())
    })
}
/// Monitor uses frames=0/end=0; callback entry uses frames/end=1.
#[no_mangle]
pub unsafe extern "C" fn ggtts_adaptive_clock_tick(id: u64, frames: usize, end: i32, accepted: *mut i32) -> i32 {
    guard(|| {
        if accepted.is_null() || !(0..=1).contains(&end) {
            return Err((GGTTS_ERR_ARG, "invalid clock tick".into()));
        }
        let clock = clock_get(id)?;
        let mut s = clock
            .state
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "clock poisoned".into()))?;
        let valid = s.tick_at(std::time::Instant::now(), frames, end != 0)?;
        unsafe {
            *accepted = i32::from(valid);
        }
        Ok(())
    })
}
#[no_mangle]
pub extern "C" fn ggtts_adaptive_clock_pause(id: u64, paused: i32) -> i32 {
    guard(|| {
        if !(0..=1).contains(&paused) {
            return Err((GGTTS_ERR_ARG, "invalid pause value".into()));
        }
        let clock = clock_get(id)?;
        let mut s = clock
            .state
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "clock poisoned".into()))?;
        if s.stopped {
            return Err((GGTTS_ERR_STOPPED, "adaptive clock stopped".into()));
        }
        let pause = paused != 0;
        if pause != s.paused {
            let epoch = s
                .epoch
                .checked_add(1)
                .ok_or((GGTTS_ERR_ENGINE, "clock epoch exhausted".into()))?;
            if let Some(b) = &s.buffer {
                if b.retired.load(Ordering::Acquire) {
                    return Err((GGTTS_ERR_STOPPED, "adaptive buffer freed".into()));
                }
                b.buffer.pause(pause).map_err(err)?;
            }
            s.epoch = epoch;
            s.paused = pause;
            s.unbound_active = Duration::ZERO;
            s.pending_frames = 0;
        }
        Ok(())
    })
}
/// Snapshot only: a later stopped state cannot prove what caused an earlier failure.
#[no_mangle]
pub unsafe extern "C" fn ggtts_adaptive_clock_is_stopped(id: u64, out: *mut i32) -> i32 {
    guard(|| {
        if out.is_null() {
            return Err((GGTTS_ERR_ARG, "null clock state".into()));
        }
        let clock = clock_get(id)?;
        let s = clock
            .state
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "clock poisoned".into()))?;
        unsafe {
            *out = i32::from(s.stopped);
        }
        Ok(())
    })
}
#[no_mangle]
pub extern "C" fn ggtts_adaptive_clock_stop(id: u64) -> i32 {
    guard(|| {
        let clock = clock_get(id)?;
        let mut s = clock
            .state
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "clock poisoned".into()))?;
        s.stopped = true;
        s.since = None;
        if let Some(b) = &s.buffer {
            b.buffer.stop().map_err(err)?;
        }
        Ok(())
    })
}
#[no_mangle]
pub extern "C" fn ggtts_adaptive_clock_free(id: u64) -> i32 {
    guard(|| {
        let clock = clocks()
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "clock registry poisoned".into()))?
            .remove(&id)
            .ok_or((GGTTS_ERR_HANDLE, "unknown adaptive clock".into()))?;
        let mut s = clock
            .state
            .lock()
            .map_err(|_| (GGTTS_ERR_ENGINE, "clock poisoned".into()))?;
        s.stopped = true;
        s.since = None;
        if let Some(b) = &s.buffer {
            b.buffer.stop().map_err(err)?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> AdaptiveConfig {
        AdaptiveConfig {
            size: std::mem::size_of::<AdaptiveConfig>(),
            rate_hz: 24000,
            capacity_frames: 8,
            min_frames: 1,
            initial_frames: 2,
            horizon_frames: 12,
            hysteresis_frames: 1,
            max_wait_ms: 100,
            downstream_stall_ms: 1000,
            rate_window_min_ms: 10,
            rate_stale_ms: 100,
        }
    }
    #[test]
    fn adaptive_render_streams_via_clock_and_shared_policy() {
        use ggtts_core::cancel::{CancelOutcome, CancelSignal};
        use ggtts_core::engine::{ChunkRequest, Engine, EngineError, EngineInfo, Generated, Pcm};
        struct Cancellable(ggtts_fake::FakeEngine);
        impl Engine for Cancellable {
            fn info(&self) -> &EngineInfo {
                self.0.info()
            }
            fn profile(&self) -> &ggtts_core::profile::Profile {
                self.0.profile()
            }
            fn capabilities(&self) -> ggtts_core::capabilities::Capabilities {
                self.0.capabilities()
            }
            fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
                self.0.generate(req)
            }
            fn supports_cancellation(&self) -> bool {
                true
            }
            fn generate_cancellable(
                &mut self,
                req: &ChunkRequest<'_>,
                signal: &CancelSignal,
            ) -> Result<CancelOutcome<Generated>, EngineError> {
                if signal.is_cancelled() {
                    Ok(CancelOutcome::Stopped)
                } else {
                    self.0.generate(req).map(CancelOutcome::Completed)
                }
            }
            fn decode(&mut self, req: &ggtts_core::engine::DecodeRequest<'_>) -> Result<Pcm, EngineError> {
                self.0.decode(req)
            }
        }
        struct Sink {
            clock: u64,
            buffer: u64,
            cursor: usize,
            completions: usize,
            final_count: usize,
        }
        extern "C" fn receive(user: *mut std::ffi::c_void, event: *const super::super::BoundaryEvent) -> i32 {
            let state = unsafe { &mut *(user as *mut Sink) };
            let event = unsafe { &*event };
            if event.kind == 0 {
                assert_eq!(event.start, state.cursor);
                if state.buffer == 0 {
                    let mut c = config();
                    c.capacity_frames = 1_000_000;
                    c.initial_frames = 200_000;
                    c.horizon_frames = 300_000;
                    c.min_frames = 1;
                    assert_eq!(unsafe { ggtts_adaptive_new(&c, &mut state.buffer) }, 0);
                    assert_eq!(ggtts_adaptive_clock_bind(state.clock, state.buffer), 0);
                }
                assert_eq!(
                    unsafe { ggtts_adaptive_push(state.buffer, event.samples, event.len, event.rate) },
                    0
                );
                state.cursor += event.len;
            } else {
                assert_eq!(event.start, state.cursor);
                state.completions += 1;
                state.final_count += usize::from(event.flags & 8 != 0);
            }
            0
        }
        let options = super::super::Options::default();
        let engine = super::super::Held::checked(Box::new(Cancellable(ggtts_fake::FakeEngine::default())), None);
        let handle = super::super::register(&options, engine);
        let mut clock = 0;
        let mut token = 0;
        assert_eq!(unsafe { ggtts_adaptive_clock_new(&mut clock) }, 0);
        assert_eq!(unsafe { super::super::ggtts_cancel_new(&mut token) }, 0);
        let text =
            std::ffi::CString::new("Opening。\nShort， then a longer sentence。 And another sentence。").unwrap();
        let render = std::ffi::CString::new(r#"{"output":{"stream":"raw"}}"#).unwrap();
        let mut sink = Sink {
            clock,
            buffer: 0,
            cursor: 0,
            completions: 0,
            final_count: 0,
        };
        let rc = unsafe {
            super::super::ggtts_render_opts_adaptive_cancellable(
                handle,
                text.as_ptr(),
                render.as_ptr(),
                token,
                clock,
                8,
                Some(receive),
                (&mut sink as *mut Sink).cast(),
            )
        };
        assert_eq!(rc, 0, "{}", super::super::last_error());
        assert!(sink.cursor > 0);
        assert!(sink.completions >= 2);
        assert_eq!(sink.final_count, 1);

        // A stopped clock between paragraph admissions must fail closed and
        // must not emit more audio or boundaries after the stop.
        struct StopSink {
            clock: u64,
            stopped: bool,
            after: usize,
            pieces: usize,
        }
        extern "C" fn stop_after_first_boundary(
            user: *mut std::ffi::c_void,
            event: *const super::super::BoundaryEvent,
        ) -> i32 {
            let state = unsafe { &mut *(user as *mut StopSink) };
            let event = unsafe { &*event };
            if state.stopped {
                state.after += 1;
            }
            if event.kind == 0 {
                state.pieces += 1;
            }
            if event.kind != 0 && !state.stopped {
                assert_eq!(ggtts_adaptive_clock_stop(state.clock), 0);
                state.stopped = true;
            }
            0
        }
        let mut stopped_clock = 0;
        let mut stopped_token = 0;
        assert_eq!(unsafe { ggtts_adaptive_clock_new(&mut stopped_clock) }, 0);
        assert_eq!(unsafe { super::super::ggtts_cancel_new(&mut stopped_token) }, 0);
        let stop_text = std::ffi::CString::new("First。\nSecond。").unwrap();
        let mut stop_sink = StopSink {
            clock: stopped_clock,
            stopped: false,
            after: 0,
            pieces: 0,
        };
        let stopped_rc = unsafe {
            super::super::ggtts_render_opts_adaptive_cancellable(
                handle,
                stop_text.as_ptr(),
                render.as_ptr(),
                stopped_token,
                stopped_clock,
                8,
                Some(stop_after_first_boundary),
                (&mut stop_sink as *mut StopSink).cast(),
            )
        };
        assert_eq!(stopped_rc, GGTTS_ERR_STOPPED, "{}", super::super::last_error());
        assert!(stop_sink.pieces > 0 && stop_sink.stopped);
        assert_eq!(stop_sink.after, 0);
        assert_eq!(ggtts_adaptive_clock_free(stopped_clock), 0);
        assert_eq!(super::super::ggtts_cancel_free(stopped_token), 0);

        // The same loaded engine can render an EPUB without playback pacing.
        // A real model must have file hashes; this fake engine has no files.
        super::super::loaded_identity().get_or_insert_with(HashMap::new).insert(
            handle,
            super::super::LoadedIdentity {
                files: vec![],
                speaker: None,
            },
        );
        let book_path = super::super::shared_book_fixtures::nested().write_temp("ffi-offline");
        let out = std::env::temp_dir().join(format!("ggtts-offline-{}-{}", std::process::id(), clock));
        let book_c = std::ffi::CString::new(book_path.to_str().unwrap()).unwrap();
        let out_c = std::ffi::CString::new(out.to_str().unwrap()).unwrap();
        let mut offline_token = 0;
        assert_eq!(unsafe { super::super::ggtts_cancel_new(&mut offline_token) }, 0);
        let rc = unsafe {
            super::super::ggtts_book_render_offline_cancellable(
                handle,
                book_c.as_ptr(),
                out_c.as_ptr(),
                std::ptr::null(),
                offline_token,
            )
        };
        assert_eq!(rc, 0, "{}", super::super::last_error());
        assert!(std::fs::read_dir(&out).unwrap().any(|entry| entry
            .unwrap()
            .path()
            .extension()
            .is_some_and(|ext| ext == "flac")));
        assert_eq!(super::super::ggtts_cancel_free(offline_token), 0);
        // A changed voice identity must invalidate cached chapter chunks.
        super::super::loaded_identity()
            .get_or_insert_with(HashMap::new)
            .get_mut(&handle)
            .unwrap()
            .speaker = Some("another-voice".into());
        let mut next_token = 0;
        assert_eq!(unsafe { super::super::ggtts_cancel_new(&mut next_token) }, 0);
        let rc = unsafe {
            super::super::ggtts_book_render_offline_cancellable(
                handle,
                book_c.as_ptr(),
                out_c.as_ptr(),
                std::ptr::null(),
                next_token,
            )
        };
        assert_eq!(rc, 0, "{}", super::super::last_error());
        let manifest = std::fs::read_dir(&out)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path().join("manifest.json"))
            .find(|path| path.is_file())
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&std::fs::read(manifest).unwrap()).unwrap();
        assert_eq!(value["manifest"]["engine"]["speaker"], "another-voice");
        assert_eq!(super::super::ggtts_cancel_free(next_token), 0);
        // A reader's seed reaches the book as book.seed_root: the same work directory renders again under it, every
        // chapter planned from the new root, rather than refusing the work it already holds.
        let seeded = std::ffi::CString::new(r#"{"book":{"seed_root":"7"}}"#).unwrap();
        let mut seeded_token = 0;
        assert_eq!(unsafe { super::super::ggtts_cancel_new(&mut seeded_token) }, 0);
        let rc = unsafe {
            super::super::ggtts_book_render_offline_cancellable(
                handle,
                book_c.as_ptr(),
                out_c.as_ptr(),
                seeded.as_ptr(),
                seeded_token,
            )
        };
        assert_eq!(rc, 0, "{}", super::super::last_error());
        let manifests: Vec<serde_json::Value> = std::fs::read_dir(&out)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path().join("manifest.json"))
            .filter(|path| path.is_file())
            .map(|path| serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap())
            .collect();
        assert!(!manifests.is_empty());
        for m in &manifests {
            assert_eq!(m["manifest"]["seed_root"], "7", "{m}");
        }
        assert_eq!(super::super::ggtts_cancel_free(seeded_token), 0);
        // A reader's kept narrator reaches the book as render.anchor_clip: every chapter's render identity names the
        // clip by its content, so the work directory renders again under it.
        let clip = out.with_extension("narrator.wav");
        {
            let samples: Vec<i16> = (0..24_000).map(|i| ((i % 97) as i16 - 48) * 200).collect();
            let data: Vec<u8> = samples.iter().flat_map(|x| x.to_le_bytes()).collect();
            let mut wav = Vec::new();
            wav.extend_from_slice(b"RIFF");
            wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            wav.extend_from_slice(&16u32.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes());
            wav.extend_from_slice(&24_000u32.to_le_bytes());
            wav.extend_from_slice(&48_000u32.to_le_bytes());
            wav.extend_from_slice(&2u16.to_le_bytes());
            wav.extend_from_slice(&16u16.to_le_bytes());
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
            wav.extend_from_slice(&data);
            std::fs::write(&clip, wav).unwrap();
        }
        let narrated =
            std::ffi::CString::new(serde_json::json!({"render": {"anchor_clip": clip.to_string_lossy()}}).to_string())
                .unwrap();
        let mut narrated_token = 0;
        assert_eq!(unsafe { super::super::ggtts_cancel_new(&mut narrated_token) }, 0);
        let rc = unsafe {
            super::super::ggtts_book_render_offline_cancellable(
                handle,
                book_c.as_ptr(),
                out_c.as_ptr(),
                narrated.as_ptr(),
                narrated_token,
            )
        };
        assert_eq!(rc, 0, "{}", super::super::last_error());
        let named: Vec<serde_json::Value> = std::fs::read_dir(&out)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path().join("manifest.json"))
            .filter(|path| path.is_file())
            .map(|path| serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap())
            .collect();
        assert!(!named.is_empty());
        for m in &named {
            let sha = m["manifest"]["render"]["anchor_clip"].as_str().unwrap_or_default();
            assert_eq!(sha.len(), 64, "{m}");
        }
        assert_eq!(super::super::ggtts_cancel_free(narrated_token), 0);
        // A book writes no anchor file: it keeps its narrator in its work directory.
        let anchor_out = std::ffi::CString::new(
            serde_json::json!({"render": {"anchor_out": out.with_extension("out.wav").to_string_lossy()}}).to_string(),
        )
        .unwrap();
        let mut out_token = 0;
        assert_eq!(unsafe { super::super::ggtts_cancel_new(&mut out_token) }, 0);
        let rc = unsafe {
            super::super::ggtts_book_render_offline_cancellable(
                handle,
                book_c.as_ptr(),
                out_c.as_ptr(),
                anchor_out.as_ptr(),
                out_token,
            )
        };
        assert_eq!(rc, GGTTS_ERR_ARG);
        assert!(
            super::super::last_error().contains("render.anchor_out"),
            "{}",
            super::super::last_error()
        );
        assert_eq!(super::super::ggtts_cancel_free(out_token), 0);
        std::fs::remove_file(&clip).ok();
        // A salt would be silently unused by a book, so it is refused with where the seed goes instead.
        let salted = std::ffi::CString::new(r#"{"render":{"seed_salt":"7"}}"#).unwrap();
        let mut salted_token = 0;
        assert_eq!(unsafe { super::super::ggtts_cancel_new(&mut salted_token) }, 0);
        let rc = unsafe {
            super::super::ggtts_book_render_offline_cancellable(
                handle,
                book_c.as_ptr(),
                out_c.as_ptr(),
                salted.as_ptr(),
                salted_token,
            )
        };
        assert_eq!(rc, GGTTS_ERR_ARG);
        assert!(
            super::super::last_error().contains("book.seed_root"),
            "{}",
            super::super::last_error()
        );
        assert_eq!(super::super::ggtts_cancel_free(salted_token), 0);
        // The seed root is the one book option the entry takes; the rest stay ggtts-book's own.
        let skippable = std::ffi::CString::new(r#"{"book":{"include_skippable":true}}"#).unwrap();
        let mut skippable_token = 0;
        assert_eq!(unsafe { super::super::ggtts_cancel_new(&mut skippable_token) }, 0);
        let rc = unsafe {
            super::super::ggtts_book_render_offline_cancellable(
                handle,
                book_c.as_ptr(),
                out_c.as_ptr(),
                skippable.as_ptr(),
                skippable_token,
            )
        };
        assert_eq!(rc, GGTTS_ERR_ARG);
        assert_eq!(super::super::ggtts_cancel_free(skippable_token), 0);
        let target = out.with_extension("flac");
        let target_c = std::ffi::CString::new(target.to_str().unwrap()).unwrap();
        let mut export_token = 0;
        assert_eq!(unsafe { super::super::ggtts_cancel_new(&mut export_token) }, 0);
        assert_eq!(
            unsafe { super::super::ggtts_book_export_cancellable(out_c.as_ptr(), target_c.as_ptr(), export_token) },
            0
        );
        let saved = std::fs::read(&target).unwrap();
        assert!(saved.starts_with(b"fLaC"));
        assert_ne!(
            unsafe { super::super::ggtts_book_export_cancellable(out_c.as_ptr(), target_c.as_ptr(), export_token) },
            0
        );
        assert_eq!(std::fs::read(&target).unwrap(), saved);
        assert_eq!(super::super::ggtts_cancel_free(export_token), 0);
        std::fs::remove_file(target).unwrap();
        std::fs::remove_dir_all(out).unwrap();
        std::fs::remove_file(book_path).unwrap();
        assert_eq!(ggtts_adaptive_clock_free(clock), 0);
        assert_eq!(ggtts_adaptive_free(sink.buffer), 0);
        assert_eq!(super::super::ggtts_cancel_free(token), 0);
        assert_eq!(super::super::ggtts_free(handle), 0);
    }

    #[test]
    fn native_load_retains_and_releases_offline_identity() {
        let json = std::ffi::CString::new(r#"{"load":{"engine":"fake"}}"#).unwrap();
        let mut handle = 0;
        assert_eq!(unsafe { super::super::ggtts_load_opts(json.as_ptr(), &mut handle) }, 0);
        assert!(super::super::loaded_identity()
            .get_or_insert_with(HashMap::new)
            .contains_key(&handle));
        let mut token = 0;
        assert_eq!(unsafe { super::super::ggtts_cancel_new(&mut token) }, 0);
        assert_eq!(super::super::ggtts_cancel_signal(token), 0);
        let input = std::ffi::CString::new("unused.epub").unwrap();
        let output = std::ffi::CString::new("unused-output").unwrap();
        let rc = unsafe {
            super::super::ggtts_book_render_offline_cancellable(
                handle,
                input.as_ptr(),
                output.as_ptr(),
                std::ptr::null(),
                token,
            )
        };
        assert_eq!(rc, super::super::GGTTS_ERR_STOPPED);
        assert_eq!(super::super::ggtts_cancel_free(token), 0);
        assert_eq!(super::super::ggtts_free(handle), 0);
        assert!(!super::super::loaded_identity()
            .get_or_insert_with(HashMap::new)
            .contains_key(&handle));
    }

    #[test]
    fn boundary_prefetch_must_be_selected_before_audio() {
        let mut id = 0;
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut id) }, 0);
        assert_eq!(ggtts_adaptive_enable_boundary_prefetch(id), 0);
        let pcm = [1.0f32];
        assert_eq!(unsafe { ggtts_adaptive_push(id, pcm.as_ptr(), 1, 24000) }, 0);
        assert_eq!(ggtts_adaptive_enable_boundary_prefetch(id), GGTTS_ERR_ARG);
        assert_eq!(ggtts_adaptive_free(id), 0);
        assert_eq!(ggtts_adaptive_enable_boundary_prefetch(id), GGTTS_ERR_HANDLE);
    }

    #[test]
    fn planning_reserve_tracks_bound_audio_and_stopped_clock() {
        let mut clock = 0;
        let mut id = 0;
        assert_eq!(unsafe { ggtts_adaptive_clock_new(&mut clock) }, 0);
        assert!(clock_planning_reserve(clock).unwrap().is_none());
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut id) }, 0);
        assert_eq!(ggtts_adaptive_clock_bind(clock, id), 0);
        let empty = clock_planning_reserve(clock).unwrap().unwrap();
        assert_eq!((empty.available, empty.target), (0, 2));
        let pcm = [1.0f32];
        assert_eq!(unsafe { ggtts_adaptive_push(id, pcm.as_ptr(), 1, 24000) }, 0);
        let queued = clock_planning_reserve(clock).unwrap().unwrap();
        assert_eq!((queued.available, queued.target), (1, 2));
        assert_eq!(ggtts_adaptive_clock_free(clock), 0);
        assert!(clock_planning_reserve(clock).is_err());
        assert_eq!(ggtts_adaptive_free(id), 0);
    }

    #[test]
    fn validates_config_rate_offsets_and_terminal_state() {
        let short_size: usize = std::mem::size_of::<usize>();
        let mut short_id = 73;
        assert_eq!(
            unsafe { ggtts_adaptive_new((&short_size as *const usize).cast(), &mut short_id) },
            GGTTS_ERR_ARG
        );
        assert_eq!(short_id, 73);
        let mut c = config();
        let mut id = 99;
        c.size = 0;
        assert_eq!(unsafe { ggtts_adaptive_new(&c, &mut id) }, GGTTS_ERR_ARG);
        assert_eq!(id, 99);
        c = config();
        c.capacity_frames = 10_000_001;
        assert_eq!(unsafe { ggtts_adaptive_new(&c, &mut id) }, GGTTS_ERR_ARG);
        c = config();
        assert_eq!(unsafe { ggtts_adaptive_new(&c, &mut id) }, 0);
        let pcm = [1.0f32, 2.0];
        assert_eq!(
            unsafe { ggtts_adaptive_push(id, pcm.as_ptr(), 2, 48000) },
            GGTTS_ERR_ARG
        );
        assert_eq!(unsafe { ggtts_adaptive_push(id, pcm.as_ptr(), 2, 24000) }, 0);
        assert_ne!(ggtts_adaptive_boundary(id, 1), 0);
        assert_eq!(ggtts_adaptive_boundary(id, 2), 0);
        let mut out = std::ptr::null_mut();
        let mut len = 0;
        assert_eq!(unsafe { ggtts_adaptive_take(id, 2, &mut out, &mut len) }, 0);
        assert_eq!(unsafe { std::slice::from_raw_parts(out, len) }, &pcm);
        unsafe { super::super::ggtts_pcm_free(out, len) };
        assert_ne!(ggtts_adaptive_ack(id, 3), 0);
        assert_eq!(ggtts_adaptive_ack(id, 2), 0);
        assert_eq!(ggtts_adaptive_end(id), 0);
        assert_eq!(unsafe { ggtts_adaptive_take(id, 2, &mut out, &mut len) }, 0);
        assert_eq!(len, 0);
        assert!(out.is_null());
        assert_eq!(ggtts_adaptive_stop(id), 0);
        assert_eq!(
            unsafe { ggtts_adaptive_take(id, 2, &mut out, &mut len) },
            GGTTS_ERR_STOPPED
        );
        assert_eq!(ggtts_adaptive_free(id), 0);
        assert_eq!(ggtts_adaptive_stop(id), GGTTS_ERR_HANDLE);
    }
    #[test]
    fn concurrent_consumer_is_refused_and_stop_wakes_the_owner() {
        let mut id = 0;
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut id) }, 0);
        let worker = std::thread::spawn(move || {
            let mut out = std::ptr::null_mut();
            let mut len = 0;
            unsafe { ggtts_adaptive_take(id, 2, &mut out, &mut len) }
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !get(id).unwrap().taking.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert!(get(id).unwrap().taking.load(Ordering::Acquire));
        let mut out = std::ptr::null_mut();
        let mut len = 0;
        assert_eq!(unsafe { ggtts_adaptive_take(id, 2, &mut out, &mut len) }, GGTTS_ERR_ARG);
        assert_eq!(ggtts_adaptive_stop(id), 0);
        assert_eq!(worker.join().unwrap(), GGTTS_ERR_STOPPED);
        assert_eq!(ggtts_adaptive_free(id), 0);
    }
    #[test]
    fn free_wakes_blocked_consumer_and_invalidates_id() {
        let mut id = 0;
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut id) }, 0);
        let worker = std::thread::spawn(move || {
            let mut out = std::ptr::null_mut();
            let mut len = 0;
            unsafe { ggtts_adaptive_take(id, 1, &mut out, &mut len) }
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !get(id).unwrap().taking.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert!(get(id).unwrap().taking.load(Ordering::Acquire));
        assert_eq!(ggtts_adaptive_free(id), 0);
        assert_eq!(worker.join().unwrap(), GGTTS_ERR_STOPPED);
        assert_eq!(ggtts_adaptive_free(id), GGTTS_ERR_HANDLE);
    }
    #[test]
    fn concurrent_producer_is_refused_and_stop_wakes_blocked_push() {
        let mut id = 0;
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut id) }, 0);
        let worker = std::thread::spawn(move || {
            let pcm = [1.0f32; 9];
            unsafe { ggtts_adaptive_push(id, pcm.as_ptr(), pcm.len(), 24000) }
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !get(id).unwrap().pushing.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert!(get(id).unwrap().pushing.load(Ordering::Acquire));
        let pcm = [2.0f32];
        assert_eq!(
            unsafe { ggtts_adaptive_push(id, pcm.as_ptr(), 1, 24000) },
            GGTTS_ERR_ARG
        );
        assert_eq!(ggtts_adaptive_stop(id), 0);
        assert_eq!(worker.join().unwrap(), GGTTS_ERR_STOPPED);
        assert_eq!(ggtts_adaptive_free(id), 0);
    }
    #[test]
    fn clock_serializes_prefill_and_monitor_ticks_without_double_count() {
        let mut id = 0;
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut id) }, 0);
        let entry = get(id).unwrap();
        let start = std::time::Instant::now();
        let mut state = ClockState {
            since: Some(start),
            unbound_active: Duration::ZERO,
            pending_frames: 0,
            first_recorded: false,
            first_frozen: false,
            epoch: 0,
            started_epoch: 0,
            paused: false,
            stopped: false,
            buffer: None,
        };
        assert!(!state.tick_at(start + Duration::from_millis(10), 0, false).unwrap());
        assert_eq!(state.unbound_active, Duration::from_millis(10));
        assert!(!state.tick_at(start + Duration::from_millis(20), 0, true).unwrap());
        assert_eq!(state.unbound_active, Duration::from_millis(20));
        state.since = Some(start + Duration::from_millis(30));
        state.buffer = Some(entry.clone());
        assert!(state.tick_at(start + Duration::from_millis(40), 0, false).unwrap());
        assert!(state.tick_at(start + Duration::from_millis(50), 960, true).unwrap());
        for n in 0..2 {
            let t = start + Duration::from_millis(50 + n * 20);
            state.since = Some(t);
            assert!(state.tick_at(t + Duration::from_millis(20), 480, true).unwrap());
        }
        assert!((entry.buffer.metrics().unwrap().rate.unwrap() - 1.0).abs() < 1e-9);
        assert_eq!(ggtts_adaptive_free(id), 0);
    }
    #[test]
    fn clock_pause_invalidates_prefill_and_stop_before_bind_wins() {
        let mut clock = 0;
        let mut buffer = 0;
        assert_eq!(unsafe { ggtts_adaptive_clock_new(&mut clock) }, 0);
        assert_eq!(ggtts_adaptive_clock_start(clock), 0);
        assert_eq!(ggtts_adaptive_clock_pause(clock, 1), 0);
        assert_eq!(ggtts_adaptive_clock_pause(clock, 0), 0);
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut buffer) }, 0);
        assert_eq!(ggtts_adaptive_clock_bind(clock, buffer), 0);
        let mut accepted = 9;
        assert_eq!(unsafe { ggtts_adaptive_clock_tick(clock, 0, 0, &mut accepted) }, 0);
        assert_eq!(accepted, 0, "monitor cannot restore an invalidated window");
        assert_eq!(unsafe { ggtts_adaptive_clock_tick(clock, 480, 1, &mut accepted) }, 0);
        assert_eq!(accepted, 0);
        assert_eq!(ggtts_adaptive_clock_stop(clock), 0);
        assert_eq!(ggtts_adaptive_clock_free(clock), 0);
        assert_eq!(ggtts_adaptive_free(buffer), 0);
        let mut clock = 0;
        let mut buffer = 0;
        assert_eq!(unsafe { ggtts_adaptive_clock_new(&mut clock) }, 0);
        assert_eq!(ggtts_adaptive_clock_start(clock), 0);
        assert_eq!(ggtts_adaptive_clock_stop(clock), 0);
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut buffer) }, 0);
        assert_eq!(ggtts_adaptive_clock_bind(clock, buffer), GGTTS_ERR_STOPPED);
        assert_eq!(ggtts_adaptive_clock_free(clock), 0);
        assert_eq!(ggtts_adaptive_free(buffer), 0);
    }

    #[test]
    fn clock_bind_and_buffer_free_are_linearizable() {
        use std::sync::{Arc, Barrier};
        for _ in 0..100 {
            let mut clock = 0;
            let mut buffer = 0;
            assert_eq!(unsafe { ggtts_adaptive_clock_new(&mut clock) }, 0);
            assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut buffer) }, 0);
            let barrier = Arc::new(Barrier::new(2));
            let other = barrier.clone();
            let freeing = std::thread::spawn(move || {
                other.wait();
                ggtts_adaptive_free(buffer)
            });
            barrier.wait();
            let bind = ggtts_adaptive_clock_bind(clock, buffer);
            assert!([0, GGTTS_ERR_HANDLE].contains(&bind), "unexpected bind code {bind}");
            assert_eq!(freeing.join().unwrap(), 0);
            assert_eq!(ggtts_adaptive_clock_free(clock), 0);
        }
    }

    #[test]
    fn pause_across_unbound_windows_discards_prior_active_time() {
        let mut clock = 0;
        assert_eq!(unsafe { ggtts_adaptive_clock_new(&mut clock) }, 0);
        assert_eq!(ggtts_adaptive_clock_start(clock), 0);
        let c = clock_get(clock).unwrap();
        {
            let mut s = c.state.lock().unwrap();
            let start = std::time::Instant::now();
            s.since = Some(start);
            assert!(!s.tick_at(start + Duration::from_millis(10), 0, true).unwrap());
            assert_eq!(s.unbound_active, Duration::from_millis(10));
        }
        assert_eq!(ggtts_adaptive_clock_start(clock), 0);
        assert_eq!(ggtts_adaptive_clock_pause(clock, 1), 0);
        assert_eq!(ggtts_adaptive_clock_pause(clock, 0), 0);
        let mut accepted = 9;
        assert_eq!(unsafe { ggtts_adaptive_clock_tick(clock, 0, 1, &mut accepted) }, 0);
        {
            let s = c.state.lock().unwrap();
            assert_eq!(s.unbound_active, Duration::ZERO);
            assert!(s.since.is_none());
        }
        assert_eq!(ggtts_adaptive_clock_free(clock), 0);
    }
    #[test]
    fn zero_elapsed_preserves_frames_for_next_active_window() {
        let mut id = 0;
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut id) }, 0);
        let entry = get(id).unwrap();
        let t = std::time::Instant::now();
        let mut state = ClockState {
            since: Some(t),
            unbound_active: Duration::ZERO,
            pending_frames: 0,
            first_recorded: false,
            first_frozen: false,
            epoch: 0,
            started_epoch: 0,
            paused: false,
            stopped: false,
            buffer: Some(entry.clone()),
        };
        assert!(!state.tick_at(t, 480, true).unwrap());
        assert_eq!(state.pending_frames, 480);
        state.since = Some(t + Duration::from_millis(10));
        assert!(state.tick_at(t + Duration::from_millis(30), 0, true).unwrap());
        assert_eq!(state.pending_frames, 0);
        assert_eq!(ggtts_adaptive_free(id), 0);
    }
    #[test]
    fn first_record_uses_frozen_elapsed_once_even_after_activation_delay() {
        let mut id = 0;
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut id) }, 0);
        let entry = get(id).unwrap();
        let t = std::time::Instant::now();
        let mut c = ClockState {
            since: Some(t),
            unbound_active: Duration::ZERO,
            pending_frames: 0,
            first_recorded: false,
            first_frozen: false,
            epoch: 0,
            started_epoch: 0,
            paused: false,
            stopped: false,
            buffer: None,
        };
        assert!(!c.tick_at(t + Duration::from_millis(10), 0, true).unwrap());
        c.buffer = Some(entry.clone()); // Simulated activation happens after t+10ms.
        assert!(c.record_first(240).unwrap());
        assert!(c.record_first(240).is_err());
        for n in 0..2 {
            c.since = Some(t + Duration::from_secs(20 + n));
            assert!(c
                .tick_at(t + Duration::from_secs(20 + n) + Duration::from_millis(10), 240, true)
                .unwrap());
        }
        assert_eq!(entry.buffer.metrics().unwrap().rate, Some(1.0));
        assert_eq!(ggtts_adaptive_free(id), 0);
    }
    #[test]
    fn empty_events_preserve_unbound_time_until_first_nonempty_record() {
        let mut id = 0;
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut id) }, 0);
        let entry = get(id).unwrap();
        let t = std::time::Instant::now();
        let mut c = ClockState {
            since: Some(t),
            unbound_active: Duration::ZERO,
            pending_frames: 0,
            first_recorded: false,
            first_frozen: false,
            epoch: 0,
            started_epoch: 0,
            paused: false,
            stopped: false,
            buffer: None,
        };
        // An empty PCM event and an empty boundary end separate generation
        // intervals without binding or consuming the first sample.
        assert!(!c.tick_at(t + Duration::from_millis(10), 0, true).unwrap());
        c.since = Some(t + Duration::from_millis(20));
        c.first_frozen = false;
        assert!(!c.tick_at(t + Duration::from_millis(30), 0, true).unwrap());
        c.since = Some(t + Duration::from_millis(40));
        c.first_frozen = false;
        assert!(!c.tick_at(t + Duration::from_millis(50), 0, true).unwrap());
        assert_eq!(c.unbound_active, Duration::from_millis(30));
        c.buffer = Some(entry.clone());
        assert!(c.record_first(720).unwrap());
        assert!(c.record_first(720).is_err());
        for n in 0..2 {
            c.since = Some(t + Duration::from_secs(1 + n));
            assert!(c
                .tick_at(t + Duration::from_secs(1 + n) + Duration::from_millis(10), 240, true)
                .unwrap());
        }
        assert_eq!(entry.buffer.metrics().unwrap().rate, Some(1.0));
        assert_eq!(ggtts_adaptive_free(id), 0);
    }
    #[test]
    fn first_record_discards_prebind_pause_and_rejects_stop() {
        let mut id = 0;
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut id) }, 0);
        let entry = get(id).unwrap();
        let t = std::time::Instant::now();
        let mut c = ClockState {
            since: Some(t),
            unbound_active: Duration::ZERO,
            pending_frames: 0,
            first_recorded: false,
            first_frozen: false,
            epoch: 0,
            started_epoch: 0,
            paused: false,
            stopped: false,
            buffer: None,
        };
        c.tick_at(t + Duration::from_millis(10), 0, true).unwrap();
        c.epoch += 2;
        c.buffer = Some(entry.clone());
        assert!(!c.record_first(240).unwrap());
        assert_eq!(c.unbound_active, Duration::ZERO);
        assert_eq!(c.pending_frames, 0);
        c.stopped = true;
        assert_eq!(c.record_first(240).unwrap_err().0, GGTTS_ERR_STOPPED);
        assert_eq!(ggtts_adaptive_free(id), 0);
    }
    #[test]
    fn zero_elapsed_first_record_retains_frames_for_next_window() {
        let mut id = 0;
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut id) }, 0);
        let entry = get(id).unwrap();
        let t = std::time::Instant::now();
        let mut c = ClockState {
            since: None,
            unbound_active: Duration::ZERO,
            pending_frames: 0,
            first_recorded: false,
            first_frozen: true,
            epoch: 0,
            started_epoch: 0,
            paused: false,
            stopped: false,
            buffer: Some(entry),
        };
        assert!(!c.record_first(240).unwrap());
        assert_eq!(c.pending_frames, 240);
        c.since = Some(t);
        assert!(c.tick_at(t + Duration::from_millis(10), 0, true).unwrap());
        assert_eq!(c.pending_frames, 0);
        assert_eq!(ggtts_adaptive_free(id), 0);
    }
    #[test]
    fn first_record_api_rejects_unfrozen_and_discards_real_prebind_pause() {
        let mut clock = 0;
        let mut id = 0;
        assert_eq!(unsafe { ggtts_adaptive_clock_new(&mut clock) }, 0);
        assert_eq!(unsafe { ggtts_adaptive_new(&config(), &mut id) }, 0);
        assert_eq!(ggtts_adaptive_clock_record_first(clock, 1), GGTTS_ERR_ARG);
        assert_eq!(ggtts_adaptive_clock_start(clock), 0);
        let mut accepted = -1;
        assert_eq!(unsafe { ggtts_adaptive_clock_tick(clock, 0, 1, &mut accepted) }, 0);
        assert_eq!(ggtts_adaptive_clock_pause(clock, 1), 0);
        assert_eq!(ggtts_adaptive_clock_pause(clock, 0), 0);
        assert_eq!(ggtts_adaptive_clock_bind(clock, id), 0);
        assert_eq!(ggtts_adaptive_clock_record_first(clock, 240), 0);
        let c = clock_get(clock).unwrap();
        let s = c.state.lock().unwrap();
        assert_eq!(s.pending_frames, 0);
        assert_eq!(s.unbound_active, Duration::ZERO);
        drop(s);
        assert_eq!(ggtts_adaptive_clock_record_first(clock, 240), GGTTS_ERR_ARG);
        assert_eq!(ggtts_adaptive_clock_stop(clock), 0);
        assert_eq!(ggtts_adaptive_clock_record_first(clock, 240), GGTTS_ERR_STOPPED);
        assert_eq!(ggtts_adaptive_clock_free(clock), 0);
        assert_eq!(ggtts_adaptive_free(id), 0);
    }
    #[test]
    fn stopped_query_is_non_mutating_and_fails_closed_on_invalid_id() {
        let mut clock = 0;
        let mut stopped = -1;
        assert_eq!(unsafe { ggtts_adaptive_clock_new(&mut clock) }, 0);
        assert_eq!(ggtts_adaptive_clock_start(clock), 0);
        let before = clock_get(clock).unwrap().state.lock().unwrap().since;
        assert_eq!(unsafe { ggtts_adaptive_clock_is_stopped(clock, &mut stopped) }, 0);
        assert_eq!(stopped, 0);
        assert_eq!(clock_get(clock).unwrap().state.lock().unwrap().since, before);
        assert_eq!(ggtts_adaptive_clock_stop(clock), 0);
        assert_eq!(unsafe { ggtts_adaptive_clock_is_stopped(clock, &mut stopped) }, 0);
        assert_eq!(stopped, 1);
        assert_eq!(ggtts_adaptive_clock_free(clock), 0);
        stopped = 7;
        assert_eq!(
            unsafe { ggtts_adaptive_clock_is_stopped(clock, &mut stopped) },
            GGTTS_ERR_HANDLE
        );
        assert_eq!(stopped, 7);
    }
}
