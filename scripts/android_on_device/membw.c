// membw.c: memory bandwidth of this phone at N threads: a read-only sum (the access a weight read makes) and a
// memcpy copy. Each thread owns buffers far larger than any cache. Prints GB/s (1e9 bytes per s) as the best of REPS.
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#define MB (1u << 20)
static size_t per = 256u * MB; // bytes per thread buffer
static int reps = 5;
typedef struct { uint8_t *a, *b; double best_read, best_copy; volatile uint64_t sink; pthread_barrier_t *bar; } T;
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec * 1e-9; }
static void *run(void *p) {
    T *t = p;
    for (int r = 0; r < reps; r++) {
        pthread_barrier_wait(t->bar);
        double t0 = now();
        uint64_t s = 0;
        const uint64_t *q = (const uint64_t *)t->a;
        size_t n = per / 8;
        uint64_t s1 = 0, s2 = 0, s3 = 0;
        for (size_t i = 0; i + 4 <= n; i += 4) { s += q[i]; s1 += q[i + 1]; s2 += q[i + 2]; s3 += q[i + 3]; }
        t->sink = s + s1 + s2 + s3;
        double d = now() - t0;
        if (r == 0 || per / d / 1e9 > t->best_read) t->best_read = per / d / 1e9;
        pthread_barrier_wait(t->bar);
        t0 = now();
        memcpy(t->b, t->a, per);
        d = now() - t0;
        // a copy moves per bytes read and per bytes written; report the traffic (read + write)
        if (r == 0 || 2.0 * per / d / 1e9 > t->best_copy) t->best_copy = 2.0 * per / d / 1e9;
    }
    return 0;
}
int main(int argc, char **argv) {
    int nt = argc > 1 ? atoi(argv[1]) : 4;
    pthread_t th[16]; T t[16]; pthread_barrier_t bar;
    pthread_barrier_init(&bar, 0, nt);
    for (int i = 0; i < nt; i++) {
        t[i].a = malloc(per); t[i].b = malloc(per); memset(t[i].a, i + 1, per); memset(t[i].b, 0, per); t[i].bar = &bar;
    }
    for (int i = 0; i < nt; i++) pthread_create(&th[i], 0, run, &t[i]);
    for (int i = 0; i < nt; i++) pthread_join(th[i], 0);
    double r = 0, c = 0;
    for (int i = 0; i < nt; i++) { r += t[i].best_read; c += t[i].best_copy; }
    printf("threads=%d read_GBps=%.1f copy_traffic_GBps=%.1f\n", nt, r, c);
    return 0;
}
