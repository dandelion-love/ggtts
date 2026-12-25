/* ggtts C-ABI. See docs/android/binding-api.md. Every int32_t function returns GGTTS_OK (0) or a negative code and
 * leaves the calling thread's message in ggtts_last_error(); a panic inside comes back as GGTTS_ERR_PANIC (an abort or
 * a crash in C code still ends the process). Handles are ids, never reused: a call with a freed id or 0 is
 * GGTTS_ERR_HANDLE. Engine calls do not wait on another: a second call on an engine that is rendering, including one from its own
 * stream callback, is GGTTS_ERR_BUSY, and ggtts_free never waits for a render.
 *
 * Versioning: GGTTS_ABI_VERSION goes up by one whenever a function, a struct, a struct field or a code is added, and
 * an exported function never changes its signature or its behaviour. ggtts_abi_version() is the version of the
 * library actually loaded; a caller built against a newer header checks it before calling a function the library may
 * not have, or passing a struct the library cannot read (a version-2 library refuses a version-3 ggtts_settings with
 * GGTTS_ERR_ARG).
 *   1  ggtts_load, ggtts_render, ggtts_render_stream, ggtts_pcm_free, ggtts_free, ggtts_last_error
 *   2  ggtts_load_with and ggtts_settings (a Qwen3-TTS speaker and style instruction), ggtts_abi_version
 *   3  ggtts_settings.device, .cache_dir and .allow_download (the device; the default model files)
 *   4  ggtts_load_opts and ggtts_render_opts (options documents); ggtts_settings is frozen at version 3
 *   5  ggtts_options_schema, ggtts_capabilities and ggtts_string_free, ggtts_last_error_key
 *   6  one-shot cancellation tokens and ggtts_render_opts_cancellable
 *   7  ggtts_load_opts_with_progress
 *   8  ggtts_load_opts_cancellable
 *   9  ggtts_render_document_evidence_cancellable
 *  10  ggtts_model_catalog
 *  11  ggtts_prefetch_steer
 *  12  combined evidence, boundary streaming, catalog, steering and adaptive clock APIs
 *  13  ggtts_configure
 *  14  ggtts_version
 *  15  ggtts_render_opts_adaptive_cancellable
 *  16  ggtts_book_render_offline_cancellable
 *  17  ggtts_book_export_cancellable
 *  18  ggtts_adaptive_enable_boundary_prefetch
 *  19  boundary speech-end offsets and adaptive playback defaults
 *  20  ggtts_render_opts_timing_cancellable
 *  21  ggtts_render_opts_progress_cancellable
 *  22  ggtts_boundary_event flag not spoken=16 */
#ifndef GGTTS_H
#define GGTTS_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define GGTTS_ABI_VERSION 22

#define GGTTS_OK 0
#define GGTTS_ERR_ARG (-1)
#define GGTTS_ERR_HANDLE (-2)
#define GGTTS_ERR_ENGINE (-3)
#define GGTTS_ERR_PANIC (-4)
#define GGTTS_ERR_STOPPED (-5)
#define GGTTS_ERR_BUSY (-6)

/* Return 0 to go on, anything else to stop the render (GGTTS_ERR_STOPPED). */
typedef int32_t (*ggtts_piece_fn)(void *user, const float *samples, size_t len, uint32_t rate);
/* Version 20: one NUL-terminated ggtts-read-timing/1 JSON object per callback.
 * The string is borrowed only for the callback. Return zero to continue. */
typedef int32_t (*ggtts_timing_fn)(void *user, const char *event_json);

/* engine: "qwen3-tts", "kitten-tts-2" or "fake". codec and voice may be NULL where the engine needs none. */
int32_t ggtts_load(const char *engine, const char *model, const char *codec, const char *voice, int32_t threads,
                   uint64_t *handle);

/* Settings for ggtts_load_with. FROZEN at version 3: no field is ever added; a new option goes in an options
 * document (ggtts_load_opts, ggtts_render_opts). Set size to sizeof(ggtts_settings); start from GGTTS_SETTINGS_INIT so a field you do
 * not set is NULL or 0. Later versions accept any earlier sizeof(ggtts_settings) and treat the fields it lacks as
 * unset, so a version-2 struct (size, speaker, instruction) loads exactly as it did; a size this library does not
 * know is GGTTS_ERR_ARG. Strings are UTF-8 and NUL-terminated, owned by the caller and read only during the call. A
 * NULL or empty string is no setting.
 * Version 2, Qwen3-TTS settings (another engine refuses either one with GGTTS_ERR_ARG):
 *   speaker         a speaker the model has, case ignored (for example "hk_voice_777"); NULL: the model's default,
 *                   "hk_cantonese_speaker" if it has one, else the first of its speakers in alphabetical order
 *                   ("hk_voice_343" for the released models, given or default). A model with no named speakers
 *                   refuses with GGTTS_ERR_ENGINE.
 *                   An unknown speaker is GGTTS_ERR_ENGINE, and the message lists the model's speakers.
 *   instruction     a style instruction for every chunk (for example "Speak slowly and softly."); NULL: none. A
 *                   checkpoint that takes none (Base, or custom_voice below 1.7B) refuses it with GGTTS_ERR_ENGINE.
 * Version 3:
 *   device          "cpu" or "cuda"; NULL: "cpu". A build without the CUDA backend refuses "cuda" with
 *                   GGTTS_ERR_ENGINE before reading any file; another value is GGTTS_ERR_ARG; the fake engine takes
 *                   "cpu" only.
 *   cache_dir       the default model files' cache root; NULL: ggtts-render's (GGTTS_CACHE_DIR, else the platform's
 *                   per-user cache directory). An Android app passes its own (for example under Context.getFilesDir()).
 *   allow_download  1: download a default model file missing from the cache; 0 (the default): never download.
 * Default model files (version 3, engine "qwen3-tts"): a NULL model or codec is the pinned default ggtts-render uses
 * with no --model or --codec (the v0.0.6 4-bit talker and codec, 1.59 GB), from its cache and verified against the same
 * sha256; a path given is used as it is. With no model and no speaker, the speaker is the default model's
 * ("hk_voice_343"). A file missing from the cache with allow_download 0 is GGTTS_ERR_ENGINE naming the file and its
 * URL; with 1 it is downloaded over HTTPS inside the call, which blocks until it is verified. */
typedef struct ggtts_settings {
    size_t size;
    const char *speaker;
    const char *instruction;
    const char *device;
    const char *cache_dir;
    int32_t allow_download;
} ggtts_settings;

#define GGTTS_SETTINGS_INIT {sizeof(ggtts_settings), NULL, NULL, NULL, NULL, 0}

/* ggtts_load with settings. settings may be NULL; with no setting, the engine and its output are ggtts_load's. A
 * refused setting writes no handle. Examples:
 *   ggtts_settings s = GGTTS_SETTINGS_INIT;
 *   s.speaker = "hk_voice_777";
 *   s.instruction = "Speak slowly and softly.";
 *   s.device = "cuda";
 *   if (ggtts_load_with("qwen3-tts", talker, codec, NULL, 4, &s, &handle) != GGTTS_OK)
 *       fprintf(stderr, "%s\n", ggtts_last_error());
 *   ggtts_settings d = GGTTS_SETTINGS_INIT;      the default model and speaker, downloaded if missing
 *   d.allow_download = 1;
 *   ggtts_load_with("qwen3-tts", NULL, NULL, NULL, 4, &d, &handle); */
int32_t ggtts_load_with(const char *engine, const char *model, const char *codec, const char *voice, int32_t threads,
                        const ggtts_settings *settings, uint64_t *handle);
uint32_t ggtts_abi_version(void);
/* Version 14: this library's build, "<version> <commit>", the value a ggtts_configure report records as
 * "ggtts_build"; a host that kept a report configures again when they differ. Static UTF-8; do not free. */
const char *ggtts_version(void);
/* Static UTF-8 JSON listing verified installable releases; do not free. A release that is a newer version of another
 * one says so, for an app to offer the update:
 *   "updates": {"id": "<the older one>", "adds": "Mandarin", "files": ["<filename>", ...], "size_bytes": 1298869504}
 * files are the ones the update downloads, by their filename in the release's own "files". */
const char *ggtts_model_catalog(void);
/* Fetch a steering URL independently of a model. cache_dir may be NULL for
 * the standard cache; offline must be 0 or 1. Free *path with ggtts_string_free. */
int32_t ggtts_prefetch_steer(const char *url, const char *cache_dir, int32_t offline, char **path);
/* Set this install up for the device once: pick the device profile (load.profile, auto when unset), download the
 * files it needs that the cache lacks (never with load.offline), and save the choice in the cache root, so a later
 * load with load.profile unset uses it. options_json gives only load.engine, .profile, .device, .offline and
 * .cache_dir. *report gets the saved record as JSON; free it with ggtts_string_free. */
int32_t ggtts_configure(const char *options_json, char **report);
int32_t ggtts_render(uint64_t handle, const char *text, uint64_t seed, float **pcm, size_t *len, uint32_t *rate);
int32_t ggtts_render_stream(uint64_t handle, const char *text, uint64_t seed, ggtts_piece_fn on_piece, void *user);
/* Callback pointers are borrowed only during the callback. Text is UTF-8 and is
 * not NUL-terminated. Speech is [start, speech_end); the delivered piece,
 * including its trailing gap, is [start, start + len). Stop: 0 EOS, 1 cap.
 * Evidence is provisional until the render returns GGTTS_OK; nonzero callback
 * return stops the render with GGTTS_ERR_STOPPED. */
typedef struct ggtts_stream_evidence {
    size_t chunk;
    const uint8_t *text;
    size_t text_len;
    uint64_t seed;
    uint32_t draw;
    uint32_t stop;
    size_t start;
    size_t speech_end;
    const float *samples;
    size_t len;
    uint32_t rate;
} ggtts_stream_evidence;
typedef int32_t (*ggtts_evidence_fn)(void *user, const ggtts_stream_evidence *evidence);
int32_t ggtts_render_stream_evidence(uint64_t handle, const char *text, uint64_t seed,
                                    ggtts_evidence_fn callback, void *user);
int32_t ggtts_render_document_evidence(uint64_t handle, const char *text, const char *options_json,
                                      ggtts_evidence_fn callback, void *user);
/* Version 9: evidence for kept chunks with cooperative cancellation. Evidence is provisional until success.
 * Frame streaming is refused because its pieces precede a kept draw; use chunk streaming. */
int32_t ggtts_render_document_evidence_cancellable(uint64_t handle, const char *text,
    const char *options_json, uint64_t token, ggtts_evidence_fn callback, void *user);
/* One-shot cancellation tokens are independent of the engine lock. Freeing
 * the token prevents new lookups; an in-flight render retains its own clone.
 * A stopped render returns GGTTS_ERR_STOPPED. Backends that cannot poll return
 * GGTTS_ERR_ARG before generation. A current graph or external operation may
 * finish before it observes cancellation; no fixed stop latency is promised.
 * Qwen polls between frame and subtalker graphs; other engines currently refuse.
 * Input preparation, prefill, active graphs and callbacks are not preempted.
 * Pieces delivered before cancellation cannot be retracted. A callback already
 * in progress may complete; no later piece is delivered after stop is observed. */
int32_t ggtts_cancel_new(uint64_t *out);
int32_t ggtts_cancel_signal(uint64_t token);
int32_t ggtts_cancel_free(uint64_t token);
int32_t ggtts_render_opts_cancellable(uint64_t handle, const char *text,
    const char *options_json, uint64_t token, ggtts_piece_fn on_piece, void *user);
/* Raw pieces plus a separate versioned timing event stream. Existing piece APIs
 * retain their shape. Timing events are delivered after successful rendering;
 * cancel_id 0 disables cancellation, otherwise it names a one-shot token.
 * Refusal from either callback returns GGTTS_ERR_STOPPED. */
int32_t ggtts_render_opts_timing_cancellable(uint64_t handle, const char *text,
    const char *options_json, uint64_t token, ggtts_timing_fn on_timing, void *timing_user,
    ggtts_piece_fn on_piece, void *piece_user);
/* Version 21: read progress for raw chunk streams. Kind 0 is the plan before
 * audio: count, predicted generation end in milliseconds (0 unknown), rate 0.
 * Kind 1 precedes the matching PCM callback: zero-based chunk index, number of
 * samples of planned trailing hold already in that PCM (excluding punctuation
 * silence), and sample rate in Hz. The timing callback may be NULL. */
typedef void (*ggtts_progress_fn)(void *user, uint32_t kind, uint64_t index_or_count,
    uint64_t value, uint32_t rate);
int32_t ggtts_render_opts_progress_cancellable(uint64_t handle, const char *text,
    const char *options_json, uint64_t token, ggtts_timing_fn on_timing, void *timing_user,
    ggtts_piece_fn on_piece, void *piece_user, ggtts_progress_fn on_progress, void *progress_user);
/* Version 9: ordered raw PCM and planned chunk completion. The text is UTF-8,
 * not NUL-terminated; all pointers are borrowed only for the callback. PCM start
 * is a sample offset, not bytes; on completion it is the end of all preceding
 * PCM including gaps. First-chunk frame PCM is provisional:
 * it is delivered before judgment; all output is provisional until success.
 * Completion flags identify profile-recognized sentence, paragraph and input
 * ends independently. A missing sentence flag means no boundary was recognized
 * by this plan; it is not proof of a forced cut or absence of a sentence.
 * Exact-seed one-chunk plans do not classify sentence punctuation.
 * Ignore completion flags you do not know: a later ABI may add one.
 * Levelled streams are refused; callback return nonzero stops. Cancellation
 * cannot preempt a callback; a blocked consumer must wake it on Stop. No
 * original-input byte spans or total count are provided. */
typedef struct ggtts_boundary_event {
    uint32_t kind, flags; /* kind: PCM=0, complete=1; flags: provisional=1, sentence=2, paragraph=4, input=8, not spoken=16 (ABI 22) */
    size_t chunk;
    const uint8_t *text;
    size_t text_len, start;
    const float *samples;
    size_t len;
    uint32_t rate;
    size_t speech_end; /* ABI 19: end of speech before trailing gap on completion */
} ggtts_boundary_event;
typedef int32_t (*ggtts_boundary_fn)(void *user, const ggtts_boundary_event *event);
int32_t ggtts_render_opts_boundaries_cancellable(uint64_t handle, const char *text,
    const char *options_json, uint64_t token, ggtts_boundary_fn callback, void *user);
/* Shared maximum startup/rebuffer wait for interactive playback, in ms. */
uint32_t ggtts_adaptive_default_wait_ms(void);
/* Incremental raw playback using reserve from an adaptive clock. Zero selects
 * the shared model-relative opening ceiling; positive values must be smaller
 * than the configured story ceiling. */
int32_t ggtts_render_opts_adaptive_cancellable(uint64_t handle, const char *text,
    const char *options_json, uint64_t cancel_id, uint64_t clock_id,
    uint32_t opening_ceiling, ggtts_boundary_fn callback, void *user);
/* Render an EPUB without playback pacing, with cancellable resumable chunks. */
int32_t ggtts_book_render_offline_cancellable(uint64_t handle, const char *epub_path,
    const char *out_dir, const char *options_json, uint64_t cancel_id);
/* Publish a completed book to a new .flac or .m4b without replacing a file. */
int32_t ggtts_book_export_cancellable(const char *work_dir, const char *output_path, uint64_t cancel_id);
void ggtts_pcm_free(float *pcm, size_t len);
int32_t ggtts_free(uint64_t handle);
const char *ggtts_last_error(void);

/* Version 4: options documents. Every option in the shared options table (schemas/ggtts-options-1.schema.json) as
 * JSON, so a new option needs no new field, function or ABI version. A document and a ggtts_settings never meet in one
 * call. An unknown key, a wrong type, a malformed document, or an option the engine does not support is
 * GGTTS_ERR_ARG, before anything is loaded or rendered.
 *
 * ggtts_load_opts: the load section ({"load": {"engine": "qwen3-tts", "model": ..., "speaker": ..., "device": ...,
 * "threads": ..., "offline": ..., "cache_dir": ...}}), and render defaults every render on the handle starts from
 * (for example {"render": {"instruction": "Speak slowly."}}). "engine" may be "auto" (the default): the model's
 * architecture, read from its GGUF, and with no model "qwen3-tts" (the struct loads take no "auto"). A document with no
 * model loads the engine's default files, downloading a missing one unless "offline" is true (the struct's
 * allow_download, negated). */
int32_t ggtts_load_opts(const char *options_json, uint64_t *handle);

/* Synchronous load notice. The message is valid only during the callback.
 * The callback and context must remain valid until the load returns. */
typedef void (*ggtts_load_progress_fn)(const char *message, void *context);
int32_t ggtts_load_opts_with_progress(const char *options_json, uint64_t *handle,
                                      ggtts_load_progress_fn callback, void *context);

/* Stopped returns GGTTS_ERR_STOPPED if cancellation is observed before the
 * load is registered. A cancellation racing the final check may lose to
 * successful registration. A blocked network call or model load can delay
 * stopping; a verified file may remain cached if publication wins a race. */
int32_t ggtts_load_opts_cancellable(const char *options_json, uint64_t *handle,
                                    uint64_t token, ggtts_load_progress_fn callback, void *context);

/* ggtts_render_opts: render text with a render document, laid over the load's render defaults; NULL is the empty
 * document. Without "output": {"stream": "raw"} it is a whole read: on_piece must be NULL, and pcm, len and rate get
 * the samples (free them with ggtts_pcm_free). With it, each kept chunk goes to on_piece before the level step, as
 * ggtts_render_stream; on_piece is required, and pcm, len and rate are all NULL or all set (then they also get the
 * whole read). A load option in a render document is
 * GGTTS_ERR_ARG. The seed of ggtts_render is "seed_salt" (a string) here. */
int32_t ggtts_render_opts(uint64_t handle, const char *text, const char *options_json, ggtts_piece_fn on_piece,
                          void *user, float **pcm, size_t *len, uint32_t *rate);

/* Version 5: what the library and a loaded engine take, read from the library itself.
 *
 * ggtts_options_schema: the JSON schema of the options documents, as built into this library (the text of
 * schemas/ggtts-options-1.schema.json). Static: never freed, valid for the life of the process. */
const char *ggtts_options_schema(void);

/* ggtts_capabilities: the capability statement of a loaded engine, as JSON in *json (free it with ggtts_string_free):
 *   {"format": "ggtts-capabilities/1", "cancellable": true, "family": "qwen3-tts", "instruction": true, "no_instruction_why": null,
 *    "steering": true, "speakers": true, "speaker_names": ["...", ...], "devices": ["cpu", "cuda"],
 *    "hooks": {"p_stop": true, "logits": true}, "step_events": true,
 *    "languages": [{"code": "yue", "id": 2055, "names": ["chinese"], "asked_as": ["yue", "zh"], "default": true}, ...],
 *    "languages_missing": [{"code": "cmn", "why": "..."}], "languages_unchecked": [], "languages_defect": null}
 * speaker_names are the loaded model's (empty for an engine without speakers); no_instruction_why says why a
 * checkpoint takes no instruction, when instruction is false. languages are the loaded model's (empty for an engine
 * that takes no language): asked_as are the load.language values that ask for each. languages_missing gives the reason
 * for each value the model refuses. Offer a value in languages_unchecked: the model may have it, and asking for it
 * checks. languages_defect says why the file's own table was not used. ggtts_model_catalog lists each release's
 * languages under the same four keys. A freed or unknown handle is GGTTS_ERR_HANDLE, an
 * engine that is rendering GGTTS_ERR_BUSY; *json is NULL on any error. */
int32_t ggtts_capabilities(uint64_t handle, char **json);
/* EPUB inspect: qwen3-tts default profile and seed.
 * Input <= 32 MiB; inflated data and output <= 16 MiB; at most 10,000 blocks.
 * Retain the private regular-file snapshot until return; free success using ggtts_string_free.
 * Output is NULL on failure; read ggtts_last_error on the calling thread.
 * Cancellation is cooperative between stages, not inside a parser call. */
int32_t ggtts_book_inspect(const char *path, uint64_t token, char **json);
void ggtts_string_free(char *s);

/* ggtts_last_error_key: the schema key of the option the calling thread's last call refused, when it returned
 * GGTTS_ERR_ARG for one option ("render.steer" for steering an engine that cannot steer; an unknown key, itself);
 * NULL after a success or any other error (a missing file, a NULL argument, a document that is not JSON). It is the
 * key ggtts_last_error()'s message starts with. Valid until the thread's next call. */
const char *ggtts_last_error_key(void);

/* ABI 10: bounded software buffer. This does not report audible playback.
 * Use one logical producer and one logical consumer. Stop the output session
 * independently: a successful take does not fence a later device submission.
 * Acknowledge only proven downstream progress, monotonically and no further
 * than frames returned by take. IDs stay valid until users stop and join.
 * Push can block; free stops and wakes waiters. All config fields are required.
 * Output ID remains unchanged on new failure. take initializes out/len to
 * null/zero; success with len zero means EOF, GGTTS_ERR_STOPPED means Stop.
 * The returned PCM is owned by the caller and freed with ggtts_pcm_free.
 * The input PCM is borrowed until push returns; concurrent push calls and
 * concurrent take calls are refused. The one producer must order its push,
 * boundary and end calls; boundary's exclusive offset must equal accepted PCM.
 * Queue capacity includes taken but unacknowledged samples. Acknowledgement
 * denotes actual downstream software progress, not device admission or sound.
 * The controller never takes a device lock or stops a device. Callers must
 * fence device Stop separately and cancel render on output failure.
 * Use the single clock below for active generation. Exclude model load,
 * callback work and backpressure; pause invalidates an in-progress window. Stale or insufficient rate is
 * unknown (-1), not zero. Metrics do not establish audible presentation.
 * A non-empty config starts with size; only that field is read if its size is
 * unsupported. Rates must be 1..768000 Hz, capacity at most 10000000 frames,
 * and each configured duration at most 3600000 ms. See the config and tests
 * for all relational bounds. */
typedef struct ggtts_adaptive_config {
    size_t size; uint32_t rate_hz; size_t capacity_frames, min_frames, initial_frames;
    size_t horizon_frames, hysteresis_frames;
    uint64_t max_wait_ms, downstream_stall_ms, rate_window_min_ms, rate_stale_ms;
} ggtts_adaptive_config;
typedef struct ggtts_adaptive_snapshot {
    size_t pending, in_flight, target; int64_t rate_millionths;
    uint64_t pause_epoch; int32_t rate_stale;
} ggtts_adaptive_snapshot;
uint32_t ggtts_adaptive_available(void);
int32_t ggtts_adaptive_new(const ggtts_adaptive_config *config, uint64_t *out);
/* Must be enabled before the first PCM; release the next sentence early only
 * when enough reserve is queued or input has ended. */
int32_t ggtts_adaptive_enable_boundary_prefetch(uint64_t id);
int32_t ggtts_adaptive_push(uint64_t id, const float *pcm, size_t len, uint32_t rate_hz);
int32_t ggtts_adaptive_take(uint64_t id, size_t limit, float **out, size_t *len);
int32_t ggtts_adaptive_boundary(uint64_t id, uint64_t offset);
int32_t ggtts_adaptive_end(uint64_t id);
int32_t ggtts_adaptive_ack(uint64_t id, uint64_t offset);
int32_t ggtts_adaptive_metrics(uint64_t id, ggtts_adaptive_snapshot *out);
/* One native monotonic clock: create before render, bind after the first PCM
 * supplies its real rate, tick at callback entry and during long generation.
 * Ticks before binding do not consume initial elapsed time. Control must use
 * clock_pause on every pause/resume; crossed windows are discarded. The
 * producer restarts only after callback copying and backpressure return. */
int32_t ggtts_adaptive_clock_new(uint64_t *out);
int32_t ggtts_adaptive_clock_start(uint64_t clock);
int32_t ggtts_adaptive_clock_bind(uint64_t clock, uint64_t buffer);
/* ABI 11: record first validated PCM against the frozen pre-bind interval once. */
int32_t ggtts_adaptive_clock_record_first(uint64_t clock, size_t frames);
int32_t ggtts_adaptive_clock_tick(uint64_t clock, size_t frames, int32_t end, int32_t *accepted);
int32_t ggtts_adaptive_clock_pause(uint64_t clock, int32_t pause);
/* Snapshot only; it cannot prove the cause of an earlier output failure. */
int32_t ggtts_adaptive_clock_is_stopped(uint64_t clock, int32_t *out);
int32_t ggtts_adaptive_clock_stop(uint64_t clock);
int32_t ggtts_adaptive_clock_free(uint64_t clock);
int32_t ggtts_adaptive_stop(uint64_t id);
int32_t ggtts_adaptive_free(uint64_t id);

#ifdef __cplusplus
}
#endif

#endif
