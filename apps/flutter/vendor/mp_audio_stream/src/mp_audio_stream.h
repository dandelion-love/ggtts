#ifdef __cplusplus
#ifdef WIN32
    #define EXPORT extern "C" __declspec(dllexport)
#else
    #define EXPORT extern "C" __attribute__((visibility("default"))) __attribute__((used))
#endif // WIN32
    #include <cstdint>
    #include <cstdio>
    #include <cstdlib>
    #include <cstring>
#else // __cplusplus - Objective-C or other C platform
    #define EXPORT extern
    #include "stdint.h"
    #include "stdio.h"
    #include "stdlib.h"
    #include "string.h"
#endif


EXPORT
int64_t ma_stream_init(int64_t max_buffer_size, int64_t keep_buffer_size, int64_t channels, int64_t sample_rate, int64_t fade_on_exhaust);

EXPORT
void ma_stream_uninit(void);

EXPORT
int64_t ma_stream_push(float*, int64_t);

EXPORT
int64_t ma_stream_stat_exhaust_count(void);

EXPORT
int64_t ma_stream_stat_full_count(void);

EXPORT
void ma_stream_stat_reset(void);

// Returns 0 on success. Control calls may block while the device transitions.
EXPORT int64_t ma_stream_pause(void);
EXPORT int64_t ma_stream_resume_controlled(void);
EXPORT int64_t ma_stream_stop_controlled(void);
// 1 means the software ring is empty, not that the hardware has played its buffer.
EXPORT int64_t ma_stream_software_empty(void);
// idle=0, running=1, paused=2, stopped=3.
EXPORT int64_t ma_stream_control_state(void);

// Always releases the device; returns -1 when its explicit stop failed.
EXPORT int64_t ma_stream_uninit_checked(void);

// Reserve before asynchronous work. Zero means busy/exhausted. Every later
// operation names that reservation; release it even after cancellation.
// Stop waits for in-progress device initialization holding the admission lock;
// it does not preempt that native operation.
EXPORT uint64_t ma_stream_session_new(void);
EXPORT int64_t ma_stream_session_init(uint64_t id, int64_t max_buffer_size, int64_t keep_buffer_size, int64_t channels, int64_t sample_rate, int64_t fade_on_exhaust);
// Optional high-water gate. Device callbacks output silence without consuming
// queued frames until prebuffer_frames are queued or end_input is called. While
// input remains open, a queue at or below one quarter of that threshold re-enters
// buffering. A write that fits an empty ring but cannot fit now opens the gate
// early to guarantee progress for indivisible writes. The threshold is in frames
// and must be within ring capacity; zero disables buffering. keep_buffer_size
// must be zero so the legacy exhaust gate cannot block a final short tail.
// Pause remains separate, Stop clears the ring, and no smooth-playback guarantee
// is made when generation is slower than playback.
EXPORT int64_t ma_stream_session_init_buffered(uint64_t id, int64_t max_buffer_size, int64_t keep_buffer_size, int64_t channels, int64_t sample_rate, int64_t fade_on_exhaust, int64_t prebuffer_frames);
EXPORT int64_t ma_stream_session_end_input(uint64_t id);
// 1 buffering (startup or refill), 0 gate released, -1 invalid/stopped.
EXPORT int64_t ma_stream_session_buffering(uint64_t id);
// Atomic per-session callback-observed counters: bits 0..7 gate entries,
// 8..15 gate releases, 16..31 ungated active-input shortfall callbacks.
// Fields saturate at their maximum; -1 means invalid/uninitialized/released.
// A stopped session remains observable until released. Intentional gate
// silence, pre-first-push startup and post-end drain are excluded. A callback
// racing first push or end-input may be counted on either side of the boundary. This is not a hardware underrun.
EXPORT int64_t ma_stream_session_buffer_diagnostics(uint64_t id);
// Coherent 5-u32 snapshot: observed gate entries/releases, gated silence frames,
// ungated missing frames, then saturation bits for those four fields. Counts
// exclude pre-first-push and post-end frames. -2 means retry later, -1 invalid.
// Callback boundaries race with first push and end. Not hardware presentation.
EXPORT int64_t ma_stream_session_buffer_diagnostics_v2(uint64_t id, uint32_t* out, uint64_t length);
EXPORT int64_t ma_stream_session_pause(uint64_t id);
EXPORT int64_t ma_stream_session_resume(uint64_t id);
EXPORT int64_t ma_stream_session_stop(uint64_t id);
EXPORT int64_t ma_stream_session_uninit(uint64_t id);

EXPORT int64_t ma_stream_session_push(uint64_t id, float *buf, int64_t length);
EXPORT int64_t ma_stream_session_software_empty(uint64_t id);
// Queued software frames, or -1 for an invalid/stopped session.
EXPORT int64_t ma_stream_session_queued_frames(uint64_t id);
// Source frames copied to output callbacks, excluding silence; not presented
// or heard frames. Returns -1 for an invalid/stopped/unsupported session.
EXPORT int64_t ma_stream_session_handed_off_frames(uint64_t id);
// Drops queued samples, keeps the session paused or running, and returns the
// frames handed off so far (the position the next push plays from); -1 if not.
EXPORT int64_t ma_stream_session_flush(uint64_t id);
EXPORT int64_t ma_stream_session_take_producer(uint64_t id);
EXPORT int64_t ma_stream_session_push_as(uint64_t id, int64_t producer, float* buf, int64_t length);
// Whether the counter can be read without locking the audio callback.
EXPORT int64_t ma_stream_handoff_supported(void);

// -1 invalid, 0 reserved, 1 running, 2 paused, 3 stopped.
EXPORT int64_t ma_stream_session_state(uint64_t id);
