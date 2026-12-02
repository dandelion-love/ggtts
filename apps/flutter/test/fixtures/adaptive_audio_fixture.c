#include <stdint.h>
#include <stdatomic.h>
static atomic_int state, fail_queue, releases;
void fake_audio_fail_queue(int value) { atomic_store(&fail_queue, value); }
int fake_audio_releases(void) { return atomic_load(&releases); }
uint64_t ma_stream_session_new(void) { atomic_store(&state, 0); return 1; }
int64_t ma_stream_session_init(uint64_t id,int64_t a,int64_t b,int64_t c,int64_t d,int64_t e) { (void)a;(void)b;(void)c;(void)d;(void)e; if(id!=1)return -1;atomic_store(&state,1);return 0; }
int64_t ma_stream_session_state(uint64_t id) { return id==1 ? atomic_load(&state) : -1; }
int64_t ma_stream_session_pause(uint64_t id) { if(id!=1)return -1;atomic_store(&state,2);return 0; }
int64_t ma_stream_session_resume(uint64_t id) { if(id!=1)return -1;atomic_store(&state,1);return 0; }
int64_t ma_stream_session_stop(uint64_t id) { if(id!=1)return -1;atomic_store(&state,3);return 0; }
int64_t ma_stream_session_uninit(uint64_t id) { if(id!=1)return -1;atomic_store(&state,0);atomic_fetch_add(&releases,1);return 0; }
int64_t ma_stream_session_software_empty(uint64_t id) { return id==1 ? 1 : -1; }
int64_t ma_stream_session_queued_frames(uint64_t id) { return id==1 && atomic_load(&state)!=3 && !atomic_load(&fail_queue) ? 0 : -1; }
int64_t ma_stream_session_push(uint64_t id,float *p,int64_t n) { (void)p;(void)n; if(id!=1||atomic_load(&state)==3)return -3;return atomic_load(&state)==2 ? -2 : 0; }
