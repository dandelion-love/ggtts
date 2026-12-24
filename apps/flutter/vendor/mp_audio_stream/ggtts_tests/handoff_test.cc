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
    // A flush drops what is queued and returns the frames handed off; the
    // next push plays next, playing or paused, and the session stays as it was.
    auto flushing = ma_stream_session_new();
    assert(ma_stream_session_flush(flushing) == -1);
    assert(ma_stream_session_init(flushing, 64, 0, 1, 24000, 1) == 0); // with the exhaust fade
    float stale[] = {0.5f, 0.5f, 0.5f, 0.5f, 0.5f, 0.5f};
    assert(ma_stream_session_push(flushing, stale, 6) == 0);
    data_callback(nullptr, output, nullptr, 2);
    assert(ma_stream_session_handed_off_frames(flushing) == 2);
    assert(ma_stream_session_flush(flushing) == 2);
    assert(ma_stream_session_state(flushing) == 1);
    assert(ma_stream_session_queued_frames(flushing) == 0);
    data_callback(nullptr, output, nullptr, 3);
    assert(output[0] == 0.0f && output[1] == 0.0f && output[2] == 0.0f); // no tail of the dropped audio
    // The dropped audio is positive and the marker negative, so a sign tells
    // them apart; the first sample is 0 because the new audio fades in.
    float marker[] = {-0.875f, -0.875f, -0.875f};
    assert(ma_stream_session_push(flushing, marker, 3) == 0);
    data_callback(nullptr, output, nullptr, 3);
    assert(output[0] == 0.0f && output[1] < 0.0f && output[2] < output[1]);
    assert(ma_stream_session_handed_off_frames(flushing) == 5);
    assert(ma_stream_session_push(flushing, stale, 6) == 0);
    assert(ma_stream_session_pause(flushing) == 0);
    assert(ma_stream_session_flush(flushing) == 5);
    assert(ma_stream_session_state(flushing) == 2);
    assert(ma_stream_session_queued_frames(flushing) == 0);
    assert(ma_stream_session_resume(flushing) == 0);
    float next[] = {-0.25f, -0.25f};
    assert(ma_stream_session_push(flushing, next, 2) == 0);
    data_callback(nullptr, output, nullptr, 2);
    assert(output[0] == 0.0f && output[1] < 0.0f); // the new samples, not the dropped ones
    assert(ma_stream_session_handed_off_frames(flushing) == 7);
    assert(ma_stream_session_stop(flushing) == 0);
    assert(ma_stream_session_flush(flushing) == -1);
    assert(ma_stream_session_uninit(flushing) == 0);

    // A move's producer (#1396): taking it refuses the read's own pushes, so
    // after the flush only the new producer's audio plays.
    auto moving = ma_stream_session_new();
    assert(ma_stream_session_take_producer(moving) == -1); // not yet initialized
    assert(ma_stream_session_init(moving, 64, 0, 1, 24000, 0) == 0);
    assert(ma_stream_session_push_as(moving, 1, stale, 6) == -10);
    assert(ma_stream_session_push(moving, stale, 6) == 0);
    assert(ma_stream_session_take_producer(moving) == 1);
    assert(ma_stream_session_push(moving, stale, 2) == -10);
    assert(ma_stream_session_push_as(moving, 0, stale, 2) == -10);
    assert(ma_stream_session_push_as(moving, -1, stale, 2) == -10);
    assert(ma_stream_session_queued_frames(moving) == 6);
    assert(ma_stream_session_flush(moving) == 0);
    assert(ma_stream_session_push_as(moving, 1, marker, 3) == 0);
    data_callback(nullptr, output, nullptr, 3);
    assert(output[0] < 0.0f && output[1] < 0.0f && output[2] < 0.0f); // no fade: full level
    assert(ma_stream_session_take_producer(moving) == 2);
    assert(ma_stream_session_push_as(moving, 1, marker, 3) == -10);
    assert(ma_stream_session_stop(moving) == 0);
    assert(ma_stream_session_take_producer(moving) == -1);
    assert(ma_stream_session_push_as(moving, 2, marker, 3) == -3);
    assert(ma_stream_session_uninit(moving) == 0);
    // The next read starts again with the read itself as the producer, and the
    // old session's flush and take touch nothing.
    auto after = ma_stream_session_new();
    assert(ma_stream_session_init(after, 64, 0, 1, 24000, 0) == 0);
    assert(ma_stream_session_push(after, stale, 2) == 0);
    assert(ma_stream_session_flush(moving) == -1);
    assert(ma_stream_session_take_producer(moving) == -1);
    assert(ma_stream_session_queued_frames(after) == 2);
    assert(ma_stream_session_push(after, stale, 2) == 0);
    assert(ma_stream_session_stop(after) == 0);
    assert(ma_stream_session_uninit(after) == 0);

    auto second = ma_stream_session_new();
    assert(second > first && ma_stream_session_init(second, 64, 0, 1, 24000, 0) == 0);
    assert(ma_stream_session_handed_off_frames(first) == -1);
    assert(ma_stream_session_handed_off_frames(second) == 0);
    assert(ma_stream_session_stop(second) == 0);
    assert(ma_stream_session_uninit(second) == 0);
    std::puts("handoff counter tests passed");
}
