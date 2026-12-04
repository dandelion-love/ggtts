// Exercise the production ring and callback without opening an audio device.
#include "../src/mp_audio_stream.h"
#include "../src/miniaudio/miniaudio.h"
#include <cassert>
#include <cstdio>
#include <cstring>

void data_callback(ma_device*, void*, const void*, ma_uint32);
static ma_context context;
extern "C" ma_result ggtts_test_ma_device_init(ma_context*, const ma_device_config*, ma_device* device) {
    std::memset(&context, 0, sizeof(context));
    context.backend = ma_backend_aaudio; // non-null for the Windows guard
    std::memset(device, 0, sizeof(*device));
    device->pContext = &context;
    return MA_SUCCESS;
}
extern "C" ma_result ggtts_test_ma_device_start(ma_device*) { return MA_SUCCESS; }
extern "C" ma_result ggtts_test_ma_device_stop(ma_device*) { return MA_SUCCESS; }
extern "C" void ggtts_test_ma_device_uninit(ma_device*) {}
extern "C" ma_result ggtts_test_ma_context_init(const ma_backend*, ma_uint32, const ma_context_config*, ma_context*) { return MA_ERROR; }
extern "C" ma_result ggtts_test_ma_context_uninit(ma_context*) { return MA_SUCCESS; }

int main() {
    assert(ma_stream_handoff_supported() == 1);
    auto first = ma_stream_session_new();
    assert(first && ma_stream_session_handed_off_frames(first) == -1);
    assert(ma_stream_session_init(first, 64, 0, 1, 24000, 0) == 0);
    assert(ma_stream_session_handed_off_frames(first) == 0);
    float samples[] = {0.25f, -0.5f, 0.75f};
    float output[5] = {};
    assert(ma_stream_session_push(first, samples, 3) == 0);
    assert(ma_stream_session_handed_off_frames(first) == 0);
    data_callback(nullptr, output, nullptr, 5);
    assert(output[0] == samples[0] && output[1] == samples[1] && output[2] == samples[2]);
    assert(output[3] == 0 && output[4] == 0);
    assert(ma_stream_session_handed_off_frames(first) == 3);
    data_callback(nullptr, output, nullptr, 5);
    assert(ma_stream_session_handed_off_frames(first) == 3); // silence is not source PCM
    assert(ma_stream_session_pause(first) == 0);
    assert(ma_stream_session_handed_off_frames(first) == 3);
    assert(ma_stream_session_resume(first) == 0);
    assert(ma_stream_session_push(first, samples, 2) == 0);
    data_callback(nullptr, output, nullptr, 2);
    assert(ma_stream_session_handed_off_frames(first) == 5);
    assert(ma_stream_session_stop(first) == 0);
    assert(ma_stream_session_handed_off_frames(first) == -1);
    assert(ma_stream_session_uninit(first) == 0);
    auto second = ma_stream_session_new();
    assert(second > first && ma_stream_session_init(second, 64, 0, 1, 24000, 0) == 0);
    assert(ma_stream_session_handed_off_frames(first) == -1);
    assert(ma_stream_session_handed_off_frames(second) == 0);
    assert(ma_stream_session_stop(second) == 0);
    assert(ma_stream_session_uninit(second) == 0);
    std::puts("handoff counter tests passed");
}
