#include <stdint.h>
#include <stdatomic.h>
static atomic_int state, fail_queue, releases, push_limit, largest_push, push_count, pushed_frames, forced_push_result;
void fake_audio_force_push(int value) { atomic_store(&forced_push_result,value); }
void fake_audio_push_limit(int n) { atomic_store(&push_limit,n); atomic_store(&largest_push,0); atomic_store(&push_count,0); atomic_store(&pushed_frames,0); }
int fake_audio_largest_push(void) { return atomic_load(&largest_push); }
int fake_audio_push_count(void) { return atomic_load(&push_count); }
int fake_audio_pushed_frames(void) { return atomic_load(&pushed_frames); }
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
int64_t ma_stream_session_push(uint64_t id,float *p,int64_t n) { (void)p;(void)n; if(id!=1||atomic_load(&state)==3)return -3; if(atomic_load(&forced_push_result)!=0)return atomic_load(&forced_push_result); atomic_fetch_add(&push_count,1); int prev=atomic_load(&largest_push); if(n>prev) atomic_store(&largest_push,(int)n); if(atomic_load(&push_limit)>0 && n>atomic_load(&push_limit))return -1;if(atomic_load(&state)==2)return -2; atomic_fetch_add(&pushed_frames,(int)n); return 0; }
