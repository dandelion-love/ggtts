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
pub extern "C" fn ggtts_adaptive_generation_start(id: u64) -> i32 {
    guard(|| get(id)?.buffer.generation_start().map_err(err))
}
#[no_mangle]
pub extern "C" fn ggtts_adaptive_generation_end(id: u64, frames: usize) -> i32 {
    guard(|| get(id)?.buffer.generation_end(frames).map_err(err))
}
#[no_mangle]
pub unsafe extern "C" fn ggtts_adaptive_observe_epoch(
    id: u64,
    frames: usize,
    active_us: u64,
    epoch: u64,
    accepted: *mut i32,
) -> i32 {
    guard(|| {
        if accepted.is_null() {
            return Err((GGTTS_ERR_ARG, "null accepted".into()));
        }
        let valid = get(id)?
            .buffer
            .observe_if_epoch(frames, Duration::from_micros(active_us), epoch)
            .map_err(err)?;
        unsafe {
            *accepted = i32::from(valid);
        }
        Ok(())
    })
}
#[no_mangle]
pub extern "C" fn ggtts_adaptive_pause(id: u64, pause: i32) -> i32 {
    guard(|| get(id)?.buffer.pause(pause != 0).map_err(err))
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
        buffer.buffer.stop().map_err(err)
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
}
