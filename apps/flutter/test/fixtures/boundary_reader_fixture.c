/* Trial-only ABI-9 fixture; legacy exports come from the existing fixture. */
#ifndef FAKE_ABI
#define FAKE_ABI 9
#endif
#include "read_native_fixture.c"
#if FAKE_ABI >= 9 && !defined(OMIT_BOUNDARY)
static atomic_int bad_boundary, block_after_piece, bad_pcm_rate, no_pcm, empty_first;
void fake_empty_first(int value) { atomic_store(&empty_first, value); }
void fake_no_pcm(int value) { atomic_store(&no_pcm, value); }
void fake_bad_pcm_rate(int value) { atomic_store(&bad_pcm_rate, value); }
void fake_block_after_piece(int value) { atomic_store(&block_after_piece, value); }
void fake_bad_boundary(int value) { atomic_store(&bad_boundary, value); }
typedef struct boundary_event {
    uint32_t kind, flags; size_t chunk; const uint8_t *text; size_t text_len, start;
    const float *samples; size_t len; uint32_t rate;
} boundary_event;
typedef int32_t (*boundary_fn)(void *, const boundary_event *);
int32_t ggtts_render_opts_boundaries_cancellable(uint64_t h, const char *text, const char *doc,
    uint64_t id, boundary_fn callback, void *user) {
    (void)h; (void)doc;
    if (id != atomic_load(&token_id)) return -2;
    if (!callback) return -1;
    const uint8_t *t = (const uint8_t *)text; size_t n = strlen(text);
    if (atomic_load(&no_pcm)) {
        boundary_event end = {1, 2 | 4 | 8, 0, t, n, 0, NULL, 0, 0};
        return callback(user, &end) ? -5 : 0;
    }
    int empty_mode = atomic_load(&empty_first);
    if (empty_mode) {
        boundary_event empty = {0, 1, 0, t, n, 0, NULL, 0, 24000};
        if (callback(user, &empty) || atomic_load(&cancelled)) return -5;
        if (empty_mode == 2) {
            boundary_event boundary = {1, 2, 0, t, n, 0, NULL, 0, 0};
            if (callback(user, &boundary) || atomic_load(&cancelled)) return -5;
        }
        atomic_store(&stage, 42);
        while (atomic_load(&empty_first) && !atomic_load(&cancelled)) usleep(1000);
        if (atomic_load(&cancelled)) return -5;
        if (empty_mode == 3) {
            boundary_event end = {1, 2 | 4 | 8, 0, t, n, 0, NULL, 0, 0};
            return callback(user, &end) ? -5 : 0;
        }
    }
    float audio[4] = {0.1f, 0.2f, 0.3f, 0.4f};
    boundary_event piece = {0, 1, empty_mode == 2 ? 1 : 0, t, n, 0, audio, 4, 24000};
    if (atomic_load(&bad_pcm_rate)) piece.rate = 0;
    if (empty_mode == 4) piece.rate = 16000;
    if (callback(user, &piece) || atomic_load(&cancelled)) return -5;
    if (atomic_load(&block_after_piece)) {
        for (int i = 0; i < 5000 && !atomic_load(&cancelled); ++i) usleep(1000);
        if (atomic_load(&cancelled)) return -5;
        return -3;
    }
    boundary_event end = {1, 2 | 4 | 8, empty_mode == 2 ? 1 : 0, t, n, 4, NULL, 0, 0};
    if (atomic_load(&bad_boundary)) end.start = 5;
    if (callback(user, &end) || atomic_load(&cancelled)) return -5;
    return 0;
}
#endif
