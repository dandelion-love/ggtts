#include "ggtts_buffer_counters.h"
#define MA_NO_DECODING
#define MA_NO_ENCODING
#define MINIAUDIO_IMPLEMENTATION
#include "./miniaudio/miniaudio.h"

#ifdef GGTTS_TEST_ANDROID_FALLBACK
// Test-only fake device boundary; production always calls miniaudio directly.
extern "C" ma_result ggtts_test_ma_device_init(ma_context*, const ma_device_config*, ma_device*);
extern "C" ma_result ggtts_test_ma_device_start(ma_device*);
extern "C" ma_result ggtts_test_ma_device_stop(ma_device*);
extern "C" void ggtts_test_ma_device_uninit(ma_device*);
extern "C" ma_result ggtts_test_ma_context_init(const ma_backend*, ma_uint32, const ma_context_config*, ma_context*);
extern "C" ma_result ggtts_test_ma_context_uninit(ma_context*);
#define ma_device_init ggtts_test_ma_device_init
#define ma_device_start ggtts_test_ma_device_start
#define ma_device_stop ggtts_test_ma_device_stop
#define ma_device_uninit ggtts_test_ma_device_uninit
#define ma_context_init ggtts_test_ma_context_init
#define ma_context_uninit ggtts_test_ma_context_uninit
#endif

#include "mp_audio_stream.h"
#include "ggtts_audio_control.h"
#include <atomic>
#include <limits>
#include <mutex>
#include <atomic>

#define DEVICE_FORMAT       ma_format_f32

// fade duration to avoid pop noise when the buffer is exhausted / recovered
#define FADE_SEC            0.005f

typedef struct {
    ma_device device;

    // lock-free single producer (push) / single consumer (data_callback) ring buffer
    ma_pcm_rb rb;
    bool rb_initialized;

    ma_uint32 channels;

    bool is_exhaust;
    ma_uint32 exhaust_recover_size;

    ma_uint32 exhaust_count;
    ma_uint32 full_count;

    // for fade-out on exhaust and fade-in on recovery
    float last[MA_MAX_CHANNELS];
    float gain;
    float gain_step;
    float decay;
    bool fade;

} _ctx_t;

_ctx_t * _ctx = NULL;
static bool device_initialized = false;
#if defined(__ANDROID__) || defined(GGTTS_TEST_ANDROID_FALLBACK)
static ma_context opensl_context;
static bool opensl_context_initialized = false;
#endif

class ControlledDevice : public GgttsAudioControl::Backend {
public:
    bool start() override { return _ctx && ma_device_start(&_ctx->device) == MA_SUCCESS; }
    bool stop() override { return _ctx && ma_device_stop(&_ctx->device) == MA_SUCCESS; }
    void clear() override {
        if (!_ctx || !_ctx->rb_initialized) return;
        ma_pcm_rb_reset(&_ctx->rb);
        // Nothing from before the clear may sound after it: no fade tail of
        // the dropped audio, and the next samples fade in from silence.
        memset(_ctx->last, 0, sizeof(_ctx->last));
        _ctx->gain = 0.0f;
    }
    void destroy() override {
        if (_ctx && device_initialized) {
            ma_device_uninit(&_ctx->device);
            device_initialized = false;
        }
#if defined(__ANDROID__) || defined(GGTTS_TEST_ANDROID_FALLBACK)
        if (opensl_context_initialized) {
            ma_context_uninit(&opensl_context);
            opensl_context_initialized = false;
        }
#endif
        if (_ctx && _ctx->rb_initialized) {
            ma_pcm_rb_uninit(&_ctx->rb);
            _ctx->rb_initialized = false;
        }
    }
    uint64_t queued() override { return _ctx && _ctx->rb_initialized ? ma_pcm_rb_available_read(&_ctx->rb) : 0; }
};
static ControlledDevice controlled_device;
static GgttsAudioControl control(controlled_device);
static GgttsAudioLifecycle lifecycle;
// Callback only observes this atomic; target is read/written under lifecycle admission.
static std::atomic<bool> prebuffer_waiting{false};
static ma_uint32 prebuffer_target_frames = 0;
static ma_uint32 prebuffer_low_frames = 0;
static ma_uint32 prebuffer_capacity_frames = 0;
static std::atomic<bool> prebuffer_ended{false};
static std::atomic<bool> prebuffer_first_push{false};
static std::atomic<bool> prebuffer_force_progress{false};
// One callback writer publishes all three saturating counters together.
// bits 0..7 observed gate entries, 8..15 releases, 16..31 active shortfall callbacks.
static_assert(ATOMIC_INT_LOCK_FREE == 2, "callback diagnostics require lock-free 32-bit atomics");
static std::atomic<uint32_t> prebuffer_diagnostics{0};
static GgttsBufferCounters prebuffer_frame_counters;
static bool prebuffer_diagnostics_enabled = false;
static bool prebuffer_callback_waiting = false;  // callback-only; reset before device start
static uint32_t increment_field(uint32_t value, unsigned shift, uint32_t maximum) {
    const uint32_t field = (value >> shift) & maximum;
    return field == maximum ? value : value + (1u << shift);
}
// Counts source frames copied into output callbacks, excluding generated
// silence. This is a handoff position, not a device presentation clock.
static std::atomic<uint64_t> handed_off_frames{0};
static bool track_handoff = false; // set before starting the device
int64_t ma_stream_pause() { std::lock_guard<std::mutex> lock(lifecycle.mutex()); return lifecycle.legacyAllowed() && control.pause() ? 0 : -1; }
int64_t ma_stream_resume_controlled() { std::lock_guard<std::mutex> lock(lifecycle.mutex()); return lifecycle.legacyAllowed() && control.resume() ? 0 : -1; }
int64_t ma_stream_stop_controlled() { return lifecycle.stop(control); }
int64_t ma_stream_software_empty() { return control.softwareEmpty() ? 1 : 0; }
int64_t ma_stream_control_state() { return static_cast<int64_t>(control.state()); }


// reads up to `frame_count` frames from the ring buffer, returns the number of frames read
static ma_uint32 rb_read(float* out, ma_uint32 frame_count)
{
    ma_uint32 total = 0;
    while (total < frame_count) {
        ma_uint32 frames = frame_count - total;
        void* p;
        if (ma_pcm_rb_acquire_read(&_ctx->rb, &frames, &p) != MA_SUCCESS || frames == 0) {
            break;
        }
        memcpy(&out[total * _ctx->channels], p, frames * _ctx->channels * sizeof(float));
        ma_pcm_rb_commit_read(&_ctx->rb, frames);
        total += frames;
    }
    return total;
}

// writes `frame_count` frames into the ring buffer (the caller checks the available space)
static void rb_write(const float* in, ma_uint32 frame_count)
{
    ma_uint32 total = 0;
    while (total < frame_count) {
        ma_uint32 frames = frame_count - total;
        void* p;
        if (ma_pcm_rb_acquire_write(&_ctx->rb, &frames, &p) != MA_SUCCESS || frames == 0) {
            break;
        }
        memcpy(p, &in[total * _ctx->channels], frames * _ctx->channels * sizeof(float));
        ma_pcm_rb_commit_write(&_ctx->rb, frames);
        total += frames;
    }
}

// processes `frame_count` frames of `out` in place: the first `read_frames` frames,
// already read from the ring buffer, are faded in, and the rest are filled by
// decaying the last output value toward zero
static void write_frames(float* out, ma_uint32 frame_count, ma_uint32 read_frames)
{
    const ma_uint32 channels = _ctx->channels;

    // without fade: keep as is, and fill zero when exhausted
    const bool fade = _ctx->fade;
    const float decay = fade ? _ctx->decay : 0.0f;

    for (ma_uint32 f = 0; f < frame_count; f++) {
        if (f < read_frames) {
            const float gain = fade ? _ctx->gain : 1.0f;
            for (ma_uint32 c = 0; c < channels; c++) {
                _ctx->last[c] = *out * gain;
                *out++ = _ctx->last[c];
            }
            _ctx->gain += _ctx->gain_step;
            if (_ctx->gain > 1.0f) _ctx->gain = 1.0f;
        } else {
            for (ma_uint32 c = 0; c < channels; c++) {
                _ctx->last[c] *= decay;
                *out++ = _ctx->last[c];
            }
            _ctx->gain = 0.0f;
        }
    }
}

#ifdef GGTTS_TEST_OBSERVE_CALLBACK
extern "C" void ggtts_test_observe(const float*, unsigned);
#endif

void data_callback(ma_device* pDevice, void* pOutput, const void* pInput, ma_uint32 frame_count)
{
#ifdef MP_AUDIO_STREAM_DEBUG
    printf("callback: frameCount:%d available:%d\n", frame_count, ma_pcm_rb_available_read(&_ctx->rb));
#endif
    float * out = (float *)pOutput;

    // Rebuffer at low water while input is still open. Recheck after publishing
    // the gate: a producer or end_input may have raced the transition.
    if (prebuffer_target_frames > 0 && !prebuffer_ended.load(std::memory_order_acquire) &&
        !prebuffer_waiting.load(std::memory_order_acquire) &&
        !prebuffer_force_progress.load(std::memory_order_acquire) &&
        ma_pcm_rb_available_read(&_ctx->rb) <= prebuffer_low_frames) {
        prebuffer_waiting.store(true, std::memory_order_release);
        if (prebuffer_ended.load(std::memory_order_acquire) ||
            prebuffer_force_progress.load(std::memory_order_acquire) ||
            ma_pcm_rb_available_read(&_ctx->rb) >= prebuffer_target_frames)
            prebuffer_waiting.store(false, std::memory_order_release);
    }

    // The device may already be running, but no queued audio is consumed until
    // the startup threshold or end-of-input releases this gate.
    const bool gate = prebuffer_waiting.load(std::memory_order_acquire);
    uint32_t diagnostic = 0;
    if (prebuffer_diagnostics_enabled) {
        diagnostic = prebuffer_diagnostics.load(std::memory_order_relaxed);
        if (gate != prebuffer_callback_waiting) {
            diagnostic = increment_field(diagnostic, gate ? 0 : 8, 255);
            prebuffer_callback_waiting = gate;
        }
    }
    const bool active = prebuffer_diagnostics_enabled &&
        prebuffer_first_push.load(std::memory_order_acquire) &&
        !prebuffer_ended.load(std::memory_order_acquire);
    if (gate) {
        if (prebuffer_diagnostics_enabled) {
            prebuffer_frame_counters.record(true, frame_count, 0, active);
            prebuffer_diagnostics.store(diagnostic, std::memory_order_release);
        }
        memset(out, 0, frame_count * _ctx->channels * sizeof(float));
        return;
    }

    ma_uint32 plyable_size = ma_pcm_rb_available_read(&_ctx->rb) * _ctx->channels;

    if (_ctx->is_exhaust && _ctx->exhaust_recover_size > plyable_size) {
        write_frames(out, frame_count, 0);
        _ctx->exhaust_count++;
        return;
    }

    _ctx->is_exhaust = false;
    ma_uint32 read_frames = rb_read(out, frame_count);
    if (read_frames > 0) prebuffer_force_progress.store(false, std::memory_order_release);
    // fade in the read frames, and fade out the rest if any
    write_frames(out, frame_count, read_frames);
    if (track_handoff && read_frames) {
        handed_off_frames.fetch_add(read_frames, std::memory_order_relaxed);
    }
#ifdef GGTTS_TEST_OBSERVE_CALLBACK
    ggtts_test_observe(out, read_frames * _ctx->channels);
#endif

    if (read_frames < frame_count) {
        if (prebuffer_diagnostics_enabled && prebuffer_first_push.load(std::memory_order_acquire) &&
            !prebuffer_ended.load(std::memory_order_acquire))
            diagnostic = increment_field(diagnostic, 16, 65535);
        _ctx->is_exhaust = true;
        _ctx->exhaust_count++;
    }
    if (prebuffer_diagnostics_enabled) {
        prebuffer_frame_counters.record(false, frame_count, read_frames, active);
        prebuffer_diagnostics.store(diagnostic, std::memory_order_release);
    }
}

static int64_t push_locked(float* buf, int64_t length) {
    return control.push([&]() -> int64_t {
#ifdef MP_AUDIO_STREAM_DEBUGB
    printf("push: length:%lld available:%u\n", (long long)length, ma_pcm_rb_available_read(&_ctx->rb));
    for (int i=0; i<100; i+=10) {
        for (int j=0; j<10; j++) {
            unsigned char *b = (unsigned char *)(&buf[i+j]);
            printf("%02x%02x%02x%02x %f ", *(b+3), *(b+2), *(b+1), *(b+0), buf[i+j]);
        }
        printf("\n");
    }
    fflush(stdout);
#endif

    // reject partial frames, same as web, and lengths beyond the buffer's 32-bit frame count
    if (length < 0 || length % _ctx->channels != 0 || length / _ctx->channels > UINT32_MAX) {
        return -1;
    }
    ma_uint32 frames = (ma_uint32)(length / _ctx->channels);

    // ignore if no buffer remains
    if (ma_pcm_rb_available_write(&_ctx->rb) < frames) {
        // With all-or-nothing writes a high watermark can be unreachable.
        // Release only if this write can fit an empty ring and data is queued.
        if (frames <= prebuffer_capacity_frames &&
            ma_pcm_rb_available_read(&_ctx->rb) > 0 &&
            prebuffer_waiting.load(std::memory_order_acquire)) {
            prebuffer_force_progress.store(true, std::memory_order_release);
            prebuffer_waiting.store(false, std::memory_order_release);
        }
        _ctx->full_count++;
        return -1;
    }

    rb_write(buf, frames);
    if (frames > 0) prebuffer_first_push.store(true, std::memory_order_release);

    if (prebuffer_waiting.load(std::memory_order_relaxed) &&
        ma_pcm_rb_available_read(&_ctx->rb) >= prebuffer_target_frames) {
        prebuffer_waiting.store(false, std::memory_order_release);
    }

    return 0;
    });
}

int64_t ma_stream_stat_exhaust_count() {
    return _ctx->exhaust_count;
}

int64_t ma_stream_stat_full_count() {
    return _ctx->full_count;
}

void ma_stream_stat_reset() {
    _ctx->full_count = 0;
    _ctx->exhaust_count = 0;
}

int64_t ma_stream_uninit_checked() {
    std::lock_guard<std::mutex> lock(lifecycle.mutex());
    if (!lifecycle.legacyAllowed()) return -1;
    if (!_ctx || !device_initialized) return 0;
    return control.teardown() ? 0 : -1;
}

// Preserve the upstream ABI; new callers use the checked variant.
void ma_stream_uninit() { (void)ma_stream_uninit_checked(); }

static int64_t init_locked(int64_t max_buffer_size, int64_t keep_buffer_size, int64_t channels, int64_t sample_rate, int64_t fade_on_exhaust, int64_t prebuffer_frames = 0, bool diagnostics = false)
{
    // miniaudio takes 32-bit values, so reject the ones out of range
    if (channels < 1 || channels > MA_MAX_CHANNELS
        || sample_rate < 1 || sample_rate > UINT32_MAX
        || max_buffer_size < channels || max_buffer_size > UINT32_MAX
        || keep_buffer_size < 0 || keep_buffer_size > UINT32_MAX) {
        printf("Invalid parameters.\n");
        return -7;
    }
    const ma_uint32 ch = (ma_uint32)channels;
    if (prebuffer_frames < 0 || prebuffer_frames > max_buffer_size / channels) return -7;
    const ma_uint32 rate = (ma_uint32)sample_rate;

    if (control.state() == GgttsAudioControl::State::running ||
        control.state() == GgttsAudioControl::State::paused) return -8;
    if (_ctx == NULL) {
        _ctx = (_ctx_t *)calloc(1,sizeof(_ctx_t));
        if (!_ctx) return -6;

        _ctx->rb_initialized = false;
        _ctx->is_exhaust = false;
        _ctx->exhaust_recover_size = 10 * 1024;
        _ctx->exhaust_count = 0;
        _ctx->full_count = 0;
    } else if (device_initialized) {
        controlled_device.destroy();
    }

    GgttsInitGuard init_guard([] { controlled_device.destroy(); });
    ma_device_config deviceConfig;

    deviceConfig = ma_device_config_init(ma_device_type_playback);
    deviceConfig.playback.format   = DEVICE_FORMAT;
    deviceConfig.playback.channels = ch;
    deviceConfig.sampleRate        = rate;
    deviceConfig.dataCallback      = data_callback;

    if (ma_device_init(NULL, &deviceConfig, &_ctx->device) != MA_SUCCESS) {
        printf("Failed to open playback device.\n");
        return -4;
    }
    device_initialized = true;

#ifdef _WIN32
    // A null device consumes samples without sending them to an output.
    // Refuse it before starting playback; init_guard releases the device.
    if (!_ctx->device.pContext || _ctx->device.pContext->backend == ma_backend_null) {
        printf("No real playback backend is available.\n");
        return -4;
    }
#endif

#ifdef MP_AUDIO_STREAM_DEBUG
    printf("Device Name: %s\n", _ctx->device.playback.name);
#endif

    _ctx->exhaust_recover_size = (ma_uint32)keep_buffer_size;

    // the device is not started yet, so the callback does not touch the buffer here
    if (_ctx->rb_initialized) {
        ma_pcm_rb_uninit(&_ctx->rb);
        _ctx->rb_initialized = false;
    }

    if (ma_pcm_rb_init(DEVICE_FORMAT, ch, (ma_uint32)max_buffer_size / ch, NULL, NULL, &_ctx->rb) != MA_SUCCESS) {
        printf("Failed to allocate buffer.\n");
        return -6;
    }
    _ctx->rb_initialized = true;

    _ctx->channels = ch;

    memset(_ctx->last, 0, sizeof(_ctx->last));
    _ctx->gain = 0.0f;
    _ctx->gain_step = 1.0f / (FADE_SEC * (float)rate);
    _ctx->decay = expf(-1.0f / (FADE_SEC * (float)rate));
    _ctx->fade = fade_on_exhaust != 0;

    handed_off_frames.store(0, std::memory_order_relaxed);
    // Do not introduce a hidden lock into the real-time callback on targets
    // where 64-bit atomic operations are not lock-free.
    track_handoff = handed_off_frames.is_lock_free();
    prebuffer_diagnostics_enabled = diagnostics;
    prebuffer_target_frames = (ma_uint32)prebuffer_frames;
    prebuffer_low_frames = prebuffer_target_frames / 4;
    prebuffer_capacity_frames = (ma_uint32)(max_buffer_size / channels);
    prebuffer_ended.store(false, std::memory_order_release);
    prebuffer_first_push.store(false, std::memory_order_release);
    prebuffer_force_progress.store(false, std::memory_order_release);
    prebuffer_diagnostics.store(0, std::memory_order_release);
    prebuffer_frame_counters.reset();
    prebuffer_callback_waiting = false;
    prebuffer_waiting.store(prebuffer_frames > 0, std::memory_order_release);

    ma_result start_result = ma_device_start(&_ctx->device);
#if defined(__ANDROID__) || defined(GGTTS_TEST_ANDROID_FALLBACK)
    if (start_result != MA_SUCCESS && _ctx->device.pContext->backend == ma_backend_aaudio) {
        fprintf(stderr, "AAudio start failed (%d); trying OpenSL ES.\n", (int)start_result);
        ma_device_uninit(&_ctx->device);
        device_initialized = false;
        const ma_backend backend = ma_backend_opensl;
        ma_result fallback_result = ma_context_init(&backend, 1, NULL, &opensl_context);
        if (fallback_result == MA_SUCCESS) {
            opensl_context_initialized = true;
            fallback_result = ma_device_init(&opensl_context, &deviceConfig, &_ctx->device);
            if (fallback_result == MA_SUCCESS) {
                device_initialized = true;
                fallback_result = ma_device_start(&_ctx->device);
            }
        }
        if (fallback_result != MA_SUCCESS) {
            fprintf(stderr, "OpenSL ES fallback failed (%d).\n", (int)fallback_result);
            return -5;
        }
        start_result = MA_SUCCESS;
    }
#endif
    if (start_result != MA_SUCCESS) {
        fprintf(stderr, "Failed to start playback device (%d).\n", (int)start_result);
        return -5;
    }

    if (!control.begin()) return -8;
    init_guard.commit();
    return 0;
}

// Legacy admission is separate from session-aware reads.
int64_t ma_stream_push(float* buf, int64_t length) {
    std::lock_guard<std::mutex> lock(lifecycle.mutex());
    if (!lifecycle.legacyAllowed()) return -3;
    return push_locked(buf, length);
}

int64_t ma_stream_init(int64_t max_buffer_size, int64_t keep_buffer_size, int64_t channels, int64_t sample_rate, int64_t fade_on_exhaust) {
    std::lock_guard<std::mutex> lock(lifecycle.mutex());
    if (!lifecycle.legacyAllowed()) return -9;
    return init_locked(max_buffer_size, keep_buffer_size, channels, sample_rate, fade_on_exhaust);
}

uint64_t ma_stream_session_new() { return lifecycle.reserve(); }
int64_t ma_stream_session_init(uint64_t id, int64_t max_buffer_size, int64_t keep_buffer_size, int64_t channels, int64_t sample_rate, int64_t fade_on_exhaust) {
    return lifecycle.initialize(id, [&] { return init_locked(max_buffer_size, keep_buffer_size, channels, sample_rate, fade_on_exhaust); });
}
int64_t ma_stream_session_init_buffered(uint64_t id, int64_t max_buffer_size, int64_t keep_buffer_size, int64_t channels, int64_t sample_rate, int64_t fade_on_exhaust, int64_t prebuffer_frames) {
    // The legacy exhaust recovery gate could prevent a short end-of-input tail
    // from draining. The buffered policy owns recovery and requires zero here.
    if (keep_buffer_size != 0) return -7;
    return lifecycle.initialize(id, [&] { return init_locked(max_buffer_size, keep_buffer_size, channels, sample_rate, fade_on_exhaust, prebuffer_frames, true); });
}
// A short or empty input must not wait forever for a threshold it cannot reach.
int64_t ma_stream_session_end_input(uint64_t id) {
    return lifecycle.invokeSession(id, [&] {
        prebuffer_ended.store(true, std::memory_order_release);
        prebuffer_waiting.store(false, std::memory_order_release);
        return 0;
    });
}
int64_t ma_stream_session_buffering(uint64_t id) {
    return lifecycle.invokeSession(id, [&] { return prebuffer_waiting.load(std::memory_order_acquire) ? 1 : 0; });
}
int64_t ma_stream_session_buffer_diagnostics(uint64_t id) {
    return lifecycle.observeSession(id, [&] { return static_cast<int64_t>(prebuffer_diagnostics.load(std::memory_order_acquire)); });
}
int64_t ma_stream_session_buffer_diagnostics_v2(uint64_t id, uint32_t* out, uint64_t length) {
    if (!out || length < GgttsBufferCounters::kFields) return -7;
    return lifecycle.observeSession(id, [&] {
        return prebuffer_frame_counters.snapshot(out) ? int64_t(0) : int64_t(-2);
    });
}
int64_t ma_stream_session_pause(uint64_t id) { return lifecycle.invokeSession(id, [&] { return control.pause() ? 0 : -1; }); }
int64_t ma_stream_session_resume(uint64_t id) { return lifecycle.invokeSession(id, [&] { return control.resume() ? 0 : -1; }); }
int64_t ma_stream_session_stop(uint64_t id) { return lifecycle.stopSession(id, control); }
int64_t ma_stream_session_uninit(uint64_t id) {
    return lifecycle.release(id, [&] { return control.teardown() ? 0 : -1; });
}

int64_t ma_stream_session_push(uint64_t id, float* buf, int64_t length) {
    return lifecycle.pushSession(id, [&] { return push_locked(buf, length); });
}
// A move's producer (#1396): see GgttsAudioLifecycle::takeProducer. Take the
// producer, then flush, then push as it; the read's own pushes get -10.
int64_t ma_stream_session_take_producer(uint64_t id) {
    return lifecycle.takeProducer(id);
}
int64_t ma_stream_session_push_as(uint64_t id, int64_t producer, float* buf, int64_t length) {
    return lifecycle.pushSession(id, [&] { return push_locked(buf, length); }, producer);
}
int64_t ma_stream_session_software_empty(uint64_t id) {
    return lifecycle.invokeSession(id, [&] { return control.softwareEmpty() ? 1 : 0; });
}

int64_t ma_stream_session_queued_frames(uint64_t id) {
    return lifecycle.invokeSession(id, [&] { return control.queuedFrames(); });
}

// Drops the queued samples and returns the source frames handed to the device
// so far, the position the listener reaches; the next push plays next. The
// session stays paused or running. -1 if invalid, or where the handoff count
// is not kept (it is the position this returns).
int64_t ma_stream_session_flush(uint64_t id) {
    return lifecycle.invokeSession(id, [&] {
        if (!track_handoff || !control.flush()) return int64_t(-1);
        const uint64_t value = handed_off_frames.load(std::memory_order_relaxed);
        return value > uint64_t((std::numeric_limits<int64_t>::max)())
            ? int64_t(-1) : static_cast<int64_t>(value);
    });
}

int64_t ma_stream_session_handed_off_frames(uint64_t id) {
    return lifecycle.invokeSession(id, [&] {
        if (!track_handoff) return int64_t(-1);
        const uint64_t value = handed_off_frames.load(std::memory_order_relaxed);
        return value > uint64_t((std::numeric_limits<int64_t>::max)())
            ? int64_t(-1) : static_cast<int64_t>(value);
    });
}

int64_t ma_stream_handoff_supported() { return handed_off_frames.is_lock_free() ? 1 : 0; }

int64_t ma_stream_session_state(uint64_t id) { return lifecycle.sessionState(id, control); }
