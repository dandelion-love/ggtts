#include "../src/ggtts_buffer_counters.h"
// Test production session wrappers using fake device/context calls and real ring/control.
// The only compiled miniaudio backend is null; fake calls never open any device.
#include "../src/mp_audio_stream.h"
#include "../src/miniaudio/miniaudio.h"
#include <cassert>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>
#include <thread>
#include <atomic>
#include <chrono>

void data_callback(ma_device*, void*, const void*, ma_uint32);

enum class Failure { none, context, fallback_init, fallback_start, non_aaudio_start, stop_failure };
static Failure failure = Failure::none;
static bool plant = false;
static bool device_live = false;
static bool context_live = false;
static ma_context default_context;
static std::vector<std::string> events;

extern "C" ma_result ggtts_test_ma_context_init(const ma_backend* backends, ma_uint32 count,
                                 const ma_context_config*, ma_context* context) {
    events.emplace_back("context_init");
    assert(count == 1 && backends && backends[0] == ma_backend_opensl);
    assert(!device_live && !context_live);
    if (failure == Failure::context) return MA_ERROR;
    std::memset(context, 0, sizeof(*context));
    context->backend = ma_backend_opensl;
    context_live = true;
    return MA_SUCCESS;
}
extern "C" ma_result ggtts_test_ma_context_uninit(ma_context*) {
    events.emplace_back("context_uninit");
    assert(context_live && !device_live);
    context_live = false;
    return MA_SUCCESS;
}
extern "C" ma_result ggtts_test_ma_device_init(ma_context* context, const ma_device_config*, ma_device* device) {
    assert(!device_live);
    if (!context) {
        events.emplace_back("default_init");
        std::memset(&default_context, 0, sizeof(default_context));
        default_context.backend = failure == Failure::non_aaudio_start ? ma_backend_null : ma_backend_aaudio;
        context = &default_context;
    } else {
        events.emplace_back("fallback_init");
        assert(context_live && context->backend == ma_backend_opensl);
        if (failure == Failure::fallback_init) return MA_ERROR;
    }
    std::memset(device, 0, sizeof(*device));
    device->pContext = context;
    device_live = true;
    return MA_SUCCESS;
}
extern "C" ma_result ggtts_test_ma_device_start(ma_device* device) {
    assert(device_live && device && device->pContext);
    if (device->pContext->backend == ma_backend_opensl) {
        events.emplace_back("fallback_start");
        return failure == Failure::fallback_start ? MA_ERROR : MA_SUCCESS;
    }
    events.emplace_back("default_start");
    return plant ? MA_SUCCESS : MA_ERROR;
}
extern "C" ma_result ggtts_test_ma_device_stop(ma_device*) {
    assert(device_live);
    events.emplace_back("stop");
    return failure == Failure::stop_failure ? MA_ERROR : MA_SUCCESS;
}
extern "C" void ggtts_test_ma_device_uninit(ma_device*) {
    assert(device_live);
    events.emplace_back("device_uninit");
    device_live = false;
}

static void clear(Failure next) {
    assert(!device_live && !context_live);
    events.clear();
    failure = next;
}
static void eq(const std::vector<std::string>& expected) {
    if (events != expected) {
        for (const auto& e : events) std::fprintf(stderr, "%s ", e.c_str());
        std::fputc('\n', stderr);
    }
    assert(events == expected);
}
static void failed(Failure mode, const std::vector<std::string>& expected) {
    clear(mode);
    const auto id = ma_stream_session_new();
    assert(id != 0);
    assert(ma_stream_session_init(id, 64, 0, 1, 24000, 0) == -5);
    eq(expected);
    assert(!device_live && !context_live);
    assert(ma_stream_session_state(id) == 0);
    assert(ma_stream_session_uninit(id) == 0);
}

int main(int argc, char**) {
    plant = argc > 1;
    ma_backend backends[MA_BACKEND_COUNT];
    size_t count = 0;
    assert(ma_get_enabled_backends(backends, MA_BACKEND_COUNT, &count) == MA_SUCCESS);
    assert(count == 1 && backends[0] == ma_backend_null);

    clear(Failure::none);
    const auto first = ma_stream_session_new();
    assert(first);
    assert(ma_stream_session_init(first, 64, 0, 1, 24000, 0) == 0);
    eq({"default_init", "default_start", "device_uninit",
        "context_init", "fallback_init", "fallback_start"});
    float samples[] = {0.25f, -0.5f};
    assert(ma_stream_session_push(first, samples, 2) == 0);
    assert(ma_stream_session_pause(first) == 0);
    assert(ma_stream_session_resume(first) == 0);
    assert(ma_stream_session_stop(first) == 0);
    assert(ma_stream_session_push(first, samples, 2) == -3);
    assert(ma_stream_session_uninit(first) == 0);
    assert(!device_live && !context_live);
    eq({"default_init", "default_start", "device_uninit",
        "context_init", "fallback_init", "fallback_start",
        "stop", "fallback_start", "stop", "device_uninit", "context_uninit"});

    failed(Failure::context, {"default_init", "default_start", "device_uninit", "context_init"});
    failed(Failure::fallback_init, {"default_init", "default_start", "device_uninit", "context_init", "fallback_init", "context_uninit"});
    failed(Failure::fallback_start, {"default_init", "default_start", "device_uninit", "context_init", "fallback_init", "fallback_start", "device_uninit", "context_uninit"});
    failed(Failure::non_aaudio_start, {"default_init", "default_start", "device_uninit"});

    clear(Failure::stop_failure);
    const auto failed_stop = ma_stream_session_new();
    assert(failed_stop);
    assert(ma_stream_session_init(failed_stop, 64, 0, 1, 24000, 0) == 0);
    assert(ma_stream_session_stop(failed_stop) == -1);
    assert(ma_stream_session_uninit(failed_stop) == -1);
    assert(!device_live && !context_live);
    eq({"default_init", "default_start", "device_uninit", "context_init",
        "fallback_init", "fallback_start", "stop", "stop", "device_uninit", "context_uninit"});

    clear(Failure::none);
    const auto next = ma_stream_session_new();
    assert(next > first);
    assert(ma_stream_session_init(next, 64, 0, 1, 24000, 0) == 0);
    assert(ma_stream_session_stop(first) == -1);
    assert(ma_stream_session_state(next) == 1);
    assert(ma_stream_session_stop(next) == 0);
    assert(ma_stream_session_uninit(next) == 0);
    assert(!device_live && !context_live);

    // Startup gating accepts audio without consuming it, unlike user Pause.
    clear(Failure::none);
    const auto buffered = ma_stream_session_new();
    assert(buffered);
    assert(ma_stream_session_init_buffered(buffered, 64, 0, 1, 24000, 0, 4) == 0);
    assert(ma_stream_session_buffering(buffered) == 1);
    float pair[] = {0.25f, -0.5f};
    float out[4] = {9, 9, 9, 9};
    assert(ma_stream_session_push(buffered, pair, 2) == 0);
    data_callback(nullptr, out, nullptr, 2);
    assert(out[0] == 0 && out[1] == 0);
    assert(ma_stream_session_queued_frames(buffered) == 2);
    assert(ma_stream_session_pause(buffered) == 0);
    assert(ma_stream_session_push(buffered, pair, 2) == -2);
    assert(ma_stream_session_buffering(buffered) == 1);
    assert(ma_stream_session_resume(buffered) == 0);
    assert(ma_stream_session_push(buffered, pair, 2) == 0);
    assert(ma_stream_session_buffering(buffered) == 0);
    data_callback(nullptr, out, nullptr, 4);
    assert(out[0] == pair[0] && out[1] == pair[1] && out[2] == pair[0] && out[3] == pair[1]);
    assert(ma_stream_session_stop(buffered) == 0);
    assert(ma_stream_session_uninit(buffered) == 0);

    // A coherent callback snapshot counts observed gate transitions and only
    // ungated active-input shortfalls. End drain and intentional silence do not count.
    const auto measured = ma_stream_session_new();
    assert(ma_stream_session_init_buffered(measured, 8, 0, 1, 24000, 0, 4) == 0);
    assert(ma_stream_session_buffer_diagnostics(measured) == 0);
    float measuredOut[8] = {};
    data_callback(nullptr, measuredOut, nullptr, 2); // startup gate observed
    assert(ma_stream_session_buffer_diagnostics(measured) == 1);
    assert(ma_stream_session_push(measured, pair, 2) == 0);
    assert(ma_stream_session_push(measured, pair, 2) == 0);
    data_callback(nullptr, measuredOut, nullptr, 6); // release and active shortfall
    assert(ma_stream_session_buffer_diagnostics(measured) == (1 + (1 << 8) + (1 << 16)));
    data_callback(nullptr, measuredOut, nullptr, 2); // refill gate observed
    assert(ma_stream_session_buffer_diagnostics(measured) == (2 + (1 << 8) + (1 << 16)));
    assert(ma_stream_session_end_input(measured) == 0);
    data_callback(nullptr, measuredOut, nullptr, 2); // post-end short tail is excluded
    assert(ma_stream_session_buffer_diagnostics(measured) == (2 + (2 << 8) + (1 << 16)));
    uint32_t framesSnapshot[5] = {};
    assert(ma_stream_session_buffer_diagnostics_v2(measured, framesSnapshot, 5) == 0);
    assert(framesSnapshot[0] == 2 && framesSnapshot[1] == 2);
    assert(framesSnapshot[2] == 2 && framesSnapshot[3] == 2 && framesSnapshot[4] == 0);
    assert(ma_stream_session_buffer_diagnostics_v2(measured, framesSnapshot, 4) == -7);
    assert(ma_stream_session_stop(measured) == 0);
    assert(ma_stream_session_buffer_diagnostics_v2(measured, framesSnapshot, 5) == 0);
    assert(ma_stream_session_buffer_diagnostics(measured) == (2 + (2 << 8) + (1 << 16)));
    assert(ma_stream_session_uninit(measured) == 0);
    assert(ma_stream_session_buffer_diagnostics(measured) == -1);
    assert(ma_stream_session_buffer_diagnostics_v2(measured, framesSnapshot, 5) == -1);

    // Observe while a callback writer crosses and saturates gate counts.
    const auto saturating = ma_stream_session_new();
    assert(ma_stream_session_init_buffered(saturating, 8, 0, 1, 24000, 0, 4) == 0);
    std::atomic<bool> observeDone{false};
    std::atomic<bool> coherent{true};
    std::thread observer([&] {
        while (!observeDone.load()) {
            const auto packed = ma_stream_session_buffer_diagnostics(saturating);
            if (packed < 0 || ((packed >> 8) & 255) > (packed & 255)) coherent = false;
        }
    });
    for (int i = 0; i < 300; ++i) {
        data_callback(nullptr, measuredOut, nullptr, 2);
        assert(ma_stream_session_push(saturating, pair, 2) == 0);
        assert(ma_stream_session_push(saturating, pair, 2) == 0);
        data_callback(nullptr, measuredOut, nullptr, 4);
    }
    observeDone = true;
    observer.join();
    assert(coherent.load());
    assert((ma_stream_session_buffer_diagnostics(saturating) & 0xffff) == 0xffff);
    assert(ma_stream_session_stop(saturating) == 0);
    assert(ma_stream_session_uninit(saturating) == 0);

    // Zero threshold is an unbuffered comparison, still with active shortfall
    // observation; after end-input it no longer accumulates drain callbacks.
    const auto baseline = ma_stream_session_new();
    assert(ma_stream_session_init_buffered(baseline, 8, 0, 1, 24000, 0, 0) == 0);
    assert(ma_stream_session_buffer_diagnostics(baseline) == 0);
    data_callback(nullptr, measuredOut, nullptr, 2); // pre-first-push excluded
    assert(ma_stream_session_buffer_diagnostics(baseline) == 0);
    assert(ma_stream_session_push(baseline, pair, 2) == 0);
    data_callback(nullptr, measuredOut, nullptr, 4);
    assert(ma_stream_session_buffer_diagnostics(baseline) == (1 << 16));
    for (int i = 0; i < 65540; ++i) data_callback(nullptr, measuredOut, nullptr, 2);
    assert(ma_stream_session_buffer_diagnostics(baseline) == (int64_t(65535) << 16));
    assert(ma_stream_session_end_input(baseline) == 0);
    data_callback(nullptr, measuredOut, nullptr, 2);
    assert(ma_stream_session_buffer_diagnostics(baseline) == (int64_t(65535) << 16));
    assert(ma_stream_session_stop(baseline) == 0);
    assert(ma_stream_session_uninit(baseline) == 0);

    // Saturation flags are explicit and snapshots remain coherent under a
    // single callback writer racing an independent observer.
    GgttsBufferCounters counters;
    counters.reset();
    counters.record(true, UINT32_MAX, 0, true);
    counters.record(false, UINT32_MAX, 0, true);
    uint32_t saturation[5] = {};
    assert(counters.snapshot(saturation));
    assert(saturation[0] == 1 && saturation[1] == 1);
    assert(saturation[2] == UINT32_MAX && saturation[3] == UINT32_MAX);
    assert((saturation[4] & 12u) == 12u);
    counters.reset();
    std::atomic<bool> counterDone{false};
    std::atomic<bool> counterCoherent{true};
    std::thread counterReader([&] {
        while (!counterDone.load()) {
            uint32_t snap[5];
            if (counters.snapshot(snap) &&
                (snap[1] > snap[0] || snap[0] - snap[1] > 1)) counterCoherent = false;
        }
    });
    for (int i = 0; i < 10000; ++i) {
        counters.record(true, 3, 0, true);
        counters.record(false, 2, 1, true);
    }
    counterDone = true;
    counterReader.join();
    assert(counterCoherent.load());
    assert(counters.snapshot(saturation));
    assert(saturation[0] == 10000 && saturation[1] == 10000);
    assert(saturation[2] == 30000 && saturation[3] == 10000);

    // A short stream releases its buffered frames on end-of-input, including
    // when user pause remains in effect until an explicit Resume.
    const auto shortRead = ma_stream_session_new();
    assert(ma_stream_session_init_buffered(shortRead, 64, 0, 1, 24000, 0, 4) == 0);
    assert(ma_stream_session_push(shortRead, pair, 2) == 0);
    assert(ma_stream_session_pause(shortRead) == 0);
    assert(ma_stream_session_end_input(shortRead) == 0);
    assert(ma_stream_session_state(shortRead) == 2);
    assert(ma_stream_session_resume(shortRead) == 0);
    data_callback(nullptr, out, nullptr, 2);
    assert(out[0] == pair[0] && out[1] == pair[1]);
    assert(ma_stream_session_stop(shortRead) == 0);
    assert(ma_stream_session_uninit(shortRead) == 0);

    const auto empty = ma_stream_session_new();
    assert(ma_stream_session_init_buffered(empty, 64, 0, 1, 24000, 0, 4) == 0);
    assert(ma_stream_session_end_input(empty) == 0);
    assert(ma_stream_session_buffering(empty) == 0);
    assert(ma_stream_session_stop(empty) == 0);
    assert(ma_stream_session_uninit(empty) == 0);

    // Threshold above capacity refuses before a device opens.
    const auto invalid = ma_stream_session_new();
    assert(ma_stream_session_init_buffered(invalid, 4, 0, 1, 24000, 0, 5) == -7);
    assert(ma_stream_session_init_buffered(invalid, 4, 2, 1, 24000, 0, 4) == -7);
    assert(ma_stream_session_state(invalid) == 0);
    assert(ma_stream_session_uninit(invalid) == 0);

    // Writes are nonblocking under backpressure and stop turns a retry into -3.
    const auto full = ma_stream_session_new();
    assert(ma_stream_session_init_buffered(full, 4, 0, 1, 24000, 0, 4) == 0);
    assert(ma_stream_session_push(full, pair, 2) == 0);
    assert(ma_stream_session_push(full, pair, 2) == 0);
    std::atomic<bool> sawFull{false};
    std::atomic<int64_t> producerResult{0};
    std::thread concurrent_producer([&] {
        int64_t rc;
        do {
            rc = ma_stream_session_push(full, pair, 2);
            if (rc == -1) { sawFull = true; std::this_thread::yield(); }
        } while (rc == -1);
        producerResult = rc;
    });
    while (!sawFull.load()) std::this_thread::yield();
    assert(ma_stream_session_stop(full) == 0);
    concurrent_producer.join();
    assert(producerResult == -3);
    assert(ma_stream_session_uninit(full) == 0);

    // Capacity five and all-or-nothing writes of three cannot reach high water.
    // The rejected write opens the gate so the producer can retry after a drain.
    const auto uneven = ma_stream_session_new();
    assert(ma_stream_session_init_buffered(uneven, 5, 0, 1, 24000, 0, 5) == 0);
    float triple[] = {0.25f, -0.5f, 0.75f};
    assert(ma_stream_session_push(uneven, triple, 3) == 0);
    assert(ma_stream_session_push(uneven, triple, 3) == -1);
    assert(ma_stream_session_buffering(uneven) == 0);
    data_callback(nullptr, out, nullptr, 2);
    assert(out[0] == triple[0] && out[1] == triple[1]);
    assert(ma_stream_session_push(uneven, triple, 3) == 0);
    assert(ma_stream_session_end_input(uneven) == 0);
    assert(ma_stream_session_stop(uneven) == 0);
    assert(ma_stream_session_uninit(uneven) == 0);

    // A blocked full-capacity write must still drain one low-water frame.
    const auto smallTail = ma_stream_session_new();
    assert(ma_stream_session_init_buffered(smallTail, 5, 0, 1, 24000, 0, 5) == 0);
    float five[] = {1, 2, 3, 4, 5};
    assert(ma_stream_session_push(smallTail, five, 1) == 0);
    assert(ma_stream_session_push(smallTail, five, 5) == -1);
    data_callback(nullptr, out, nullptr, 1);
    assert(out[0] == five[0]);
    assert(ma_stream_session_push(smallTail, five, 5) == 0);
    assert(ma_stream_session_end_input(smallTail) == 0);
    assert(ma_stream_session_stop(smallTail) == 0);
    assert(ma_stream_session_uninit(smallTail) == 0);

    // Rebuffer below low water, then resume at high water; end-input releases
    // a later short tail even if it never fills to high water.
    const auto refill = ma_stream_session_new();
    assert(ma_stream_session_init_buffered(refill, 8, 0, 1, 24000, 0, 4) == 0);
    assert(ma_stream_session_push(refill, pair, 2) == 0);
    assert(ma_stream_session_push(refill, pair, 2) == 0);
    data_callback(nullptr, out, nullptr, 4);
    data_callback(nullptr, out, nullptr, 2);
    assert(out[0] == 0 && out[1] == 0);
    assert(ma_stream_session_buffering(refill) == 1);
    assert(ma_stream_session_push(refill, pair, 2) == 0);
    assert(ma_stream_session_buffering(refill) == 1);
    assert(ma_stream_session_push(refill, pair, 2) == 0);
    assert(ma_stream_session_buffering(refill) == 0);
    data_callback(nullptr, out, nullptr, 4);
    data_callback(nullptr, out, nullptr, 2);
    assert(ma_stream_session_buffering(refill) == 1);
    assert(ma_stream_session_push(refill, pair, 2) == 0);
    assert(ma_stream_session_end_input(refill) == 0);
    data_callback(nullptr, out, nullptr, 2);
    assert(out[0] == pair[0] && out[1] == pair[1]);
    assert(ma_stream_session_stop(refill) == 0);
    assert(ma_stream_session_uninit(refill) == 0);

    // One producer races the actual audio callback and closes input. Every
    // nonzero frame must eventually emerge; gated silence is not a lost frame.
    const auto concurrent = ma_stream_session_new();
    assert(ma_stream_session_init_buffered(concurrent, 8, 0, 1, 24000, 0, 4) == 0);
    std::atomic<bool> producer_done{false};
    std::atomic<bool> timed_out{false};
    std::atomic<int> heard{0};
    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
    std::thread consumer([&] {
        while (std::chrono::steady_clock::now() < deadline) {
            float frame = 0;
            data_callback(nullptr, &frame, nullptr, 1);
            if (frame != 0) ++heard;
            if (producer_done.load() && ma_stream_session_queued_frames(concurrent) == 0) return;
            std::this_thread::yield();
        }
        timed_out = true;
    });
    std::thread producer([&] {
        for (int i = 0; i < 64; ++i) {
            int64_t rc;
            do {
                rc = ma_stream_session_push(concurrent, pair, 2);
                if (std::chrono::steady_clock::now() >= deadline) { timed_out = true; return; }
                if (rc == -1) std::this_thread::yield();
            } while (rc == -1);
            assert(rc == 0);
        }
        assert(ma_stream_session_end_input(concurrent) == 0);
        producer_done = true;
    });
    producer.join();
    consumer.join();
    assert(!timed_out && heard == 128);
    assert(ma_stream_session_stop(concurrent) == 0);
    assert(ma_stream_session_uninit(concurrent) == 0);

    // Stop and end-of-input serialize; a late end cannot restart a stopped read.
    for (int i = 0; i < 16; ++i) {
        const auto id = ma_stream_session_new();
        assert(ma_stream_session_init_buffered(id, 64, 0, 1, 24000, 0, 4) == 0);
        std::thread finisher([&] { const auto rc = ma_stream_session_end_input(id); assert(rc == 0 || rc == -1); });
        std::thread stopper([&] { assert(ma_stream_session_stop(id) == 0); });
        finisher.join();
        stopper.join();
        assert(ma_stream_session_state(id) == 3);
        assert(ma_stream_session_end_input(id) == -1);
        assert(ma_stream_session_push(id, pair, 2) == -3);
        assert(ma_stream_session_uninit(id) == 0);
    }
    std::puts("Android fallback fake device tests passed");
}
