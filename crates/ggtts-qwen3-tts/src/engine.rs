//! The Qwen3-TTS engine behind the core's [`Engine`] trait: the talker and code predictor for
//! [`generate`](Engine::generate), the codec decoder for [`decode`](Engine::decode), and the
//! `story-v1/qwen3-tts` profile. The two own separate state, so the engine hands them out as its halves
//! ([`Engine::split`]): [`QwenGenerator`] and [`QwenDecoder`], which holds the
//! codec decoder behind its interface ([`CodecDecoder`]).

use std::cell::RefCell;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use ggtts_core::cancel::{CancelOutcome, CancelSignal};
use ggtts_core::capabilities::Capabilities;
use ggtts_core::engine::{
    ChunkDecoder, ChunkGenerator, ChunkRequest, Codes, DecodeContract, DecodeRequest, Engine, EngineError, EngineInfo,
    FrameStream, Generated, Pcm, Split, UnitFormat, UnitKind, Units, UnitsRef,
};
use ggtts_core::hooks::{Hooks, LayerStep, Step, StopTrace, TensorHook, Wants};
use ggtts_core::languages::{self, Identity, Languages};
use ggtts_core::profile::Profile;
use ggtts_core::steer::Steering;
use ggtts_core::trace::{Event, Events, NullEvents};

use crate::codec::{CodecDecoder, Decoder};
use crate::cpu::Device;
use crate::decoder_thread::DecoderThread;
use crate::stream::{Context, FrameDecoder};
use crate::talker::{FrameHook, Generation, Sampling, Talker};

/// What a request is rendered with besides its text and seed. The defaults are the reference CLI's, with the
/// model's default speaker, on CPU, untraced.
#[derive(Debug, Clone)]
pub struct Voice {
    /// A speaker the model has, case ignored. Empty (the default) is the model's default speaker
    /// ([`Talker::default_speaker`]), resolved at load.
    pub speaker: String,
    /// A value of `load.language`, for example `zh` or `auto`, or any name the talker file declares. The file's own table
    /// is asked first ([`ggtts_core::languages`]).
    pub language: String,
    /// How to learn which release the talker file is, for what a release says of its languages beyond its file. None, the
    /// default, answers from the file alone.
    pub release: Option<ReleaseLookup>,
    /// The frame cap (`--max-tokens`).
    pub max_frames: i32,
    /// Checked at [`Qwen3Tts::load`]: a temperature at or below zero (greedy decoding) is refused.
    pub sampling: Sampling,
    pub device: Device,
    /// Write the stop-probability trace here, one JSON object per talker step. It is the core's
    /// [`StopTrace`] tensor hook, which asks for `p_stop` only; the rendered output is the same with or without it.
    pub trace: Option<PathBuf>,
    /// Codes per speculative code-predictor pass (#628, `load.subtalker_speculate`): 1 is the default predictor;
    /// above 1 installs [`SpeculativeCodePredictor`](crate::talker::SpeculativeCodePredictor) with the head drafter.
    pub speculate: usize,
    /// Trained drafter offsets (#685, `load.subtalker_draft_offsets`) for the head drafter; read when `speculate` is
    /// above 1, and refused at load when they do not fit the talker.
    pub draft_offsets: Option<PathBuf>,
    /// A tree of drafted codebooks per verify pass (#724, `load.subtalker_draft_tree`), read when `speculate` is above
    /// 1 and refused at load when malformed.
    pub draft_tree: Option<PathBuf>,
    /// CPU threads for the default code predictor (#585, `load.subtalker_threads`); none runs it on the load's
    /// threads, as the talker step and the decoder always do. Defaults to [`DEFAULT_CP_THREADS`].
    pub cp_threads: Option<i32>,
    /// CPU threads for the codec decoder (#595, `load.decoder_threads`); none starts from the load's threads. Either
    /// way the decoder's threads are capped at the CPUs this process may use less generation's (the larger of the
    /// load's and the code predictor's), so a talker and a decoder running at once (`render.scheduler` `overlapped`,
    /// which `auto` picks where it can) never ask for more CPUs together than there are. At the defaults (4 and 4)
    /// the cap bites only below 8 CPUs.
    pub decoder_threads: Option<i32>,
    /// Run the talker, the code predictor and ggml's codec decoder on persistent CPU threadpools, one per backend,
    /// rather than on a disposable pool per compute (#593, `load.cpu_threadpool` `persistent`). Exact: the codes and
    /// samples do not depend on it. Defaults to [`DEFAULT_PERSISTENT_POOL`]: on for Android, off elsewhere.
    pub persistent_pool: bool,
    /// Whether `render.scheduler` `auto` batches this engine's reads (#885): set by the load from the device profile
    /// (`load.profile`'s `auto_batches`); `false` keeps `auto` overlapped.
    pub auto_batches: bool,
    /// The codec decoder's runtime (#583, `load.codec_runtime`): `ggml` is [`Decoder`]; `litert-cpu`, `litert-gpu`
    /// and `litert-gpu-fp16` are [`crate::litert::LiteRtDecoder`] over [`codec_litert`](Self::codec_litert), in builds
    /// with the `litert` feature. [`AUTO_RUNTIME`], the default, is the fastest that loads (#800): with a LiteRT file,
    /// [`AUTO_ORDER`] in turn and then `ggml`; without one, `ggml`. A named runtime is used or refused, never swapped.
    pub codec_runtime: String,
    /// The codec decoder exported to LiteRT (`load.codec_litert`), for a LiteRT `codec_runtime`.
    pub codec_litert: Option<PathBuf>,
    /// Where LiteRT keeps the decoder's packed weights between loads (`<cache root>/litert`, from `load.cache_dir`);
    /// none packs them in memory on every load, at about 0.9 GB more peak memory on a phone (#583).
    pub codec_litert_cache: Option<PathBuf>,
}

/// How a load learns which release a talker file is ([`Voice::release`]): plain data, so a voice stays cloneable.
#[derive(Debug, Clone)]
pub struct ReleaseLookup {
    /// Given the talker's path, [`cache_root`](Self::cache_root), and whether it may read the whole file to find out.
    pub identify: fn(&Path, Option<&Path>, bool) -> Identity,
    /// The root of the model files' cache, where a file that was compared before is remembered.
    pub cache_root: Option<PathBuf>,
}

/// `load.codec_runtime` not given (#800): the fastest decoder this build and device load, by [`AUTO_ORDER`].
pub const AUTO_RUNTIME: &str = "auto";

/// The runtimes an unnamed `load.codec_runtime` tries over a LiteRT file, fastest first (#800): the GPU at fp16 (about
/// 2.2x fp32 on a phone GPU, #759), then the GPU at fp32. If neither loads, `ggml` decodes. LiteRT on the CPU is not
/// tried (#818): on a Galaxy Tab S9 it took 11.6 s to decode 19 frames of the fp16 GPU-fix file, far slower than ggml,
/// and the process then crashed at exit (#823). Named, `litert-cpu` still runs.
pub const AUTO_ORDER: [&str; 2] = ["litert-gpu-fp16", "litert-gpu"];

/// The code predictor's threads when `load.subtalker_threads` is not given (#585, #984). On Android, 2, on the
/// persistent threadpool ([`DEFAULT_PERSISTENT_POOL`]). The predictor's step is about 190 small nodes. On ggml's
/// pool per compute a barrier per node across a phone's cores of different speeds cost more than the work, so it ran
/// on 1 (#782). With the pool kept between computes, 2 threads took the 1.7B q4_0 predictor on a Galaxy Z Fold5 from
/// 38-41 to 29-32 ms a frame, with identical codes (#984). Elsewhere, the load's threads: on a desktop x86 CPU
/// (i9-12900K) one thread made the predictor 3x slower (127 ms a frame against 41.5).
pub const DEFAULT_CP_THREADS: Option<i32> = default_cp_threads(cfg!(target_os = "android"));

/// Whether CPU computes run on persistent threadpools when `load.cpu_threadpool` is not given (#984): on Android, so
/// the code predictor's two threads ([`DEFAULT_CP_THREADS`]) are not started and joined for every compute. Off
/// elsewhere, as before. Exact either way.
pub const DEFAULT_PERSISTENT_POOL: bool = cfg!(target_os = "android");

/// [`DEFAULT_CP_THREADS`] for a target, Android or not, so a host test can check both branches (#782).
pub const fn default_cp_threads(android: bool) -> Option<i32> {
    if android {
        Some(2)
    } else {
        None
    }
}

/// The opening chunk's ceiling a plan balanced for the batch uses (#971): a first clause of up to this many characters
/// is drawn alone and heard early, the rest in batched passes.
pub const BATCH_OPENING: usize = 12;

/// `profile` with the batch's planning when `voice` batches under `auto` (#885, #971): the plan is balanced to
/// [`BATCH_ROWS`](crate::talker::BATCH_ROWS) rows ([`Profile::balance_rows`]) with a [`BATCH_OPENING`] opener. A voice
/// that does not batch (a desktop profile, or speculative codebooks, which run one row) keeps the profile as it is.
pub fn batch_planning(profile: Profile, voice: &Voice) -> Profile {
    if !voice.auto_batches || voice.speculate > 1 {
        return profile;
    }
    Profile {
        balance_rows: crate::talker::BATCH_ROWS,
        balance_opening: BATCH_OPENING,
        stream_rate: crate::BATCH_STREAM_RATE,
        hold_clause_s: crate::BATCH_HOLDS.0,
        hold_sentence_s: crate::BATCH_HOLDS.1,
        ..profile
    }
}

/// ICL replays the reference at every chunk. The short opening clauses chosen for
/// named speakers can produce silence or dropped words with that prompt. Keep the
/// sentence boundaries and use the model's shorter passage limit so longer
/// sentences can break at a clause before the model drops their last words.
/// The scheduler can still generate several of these chunks in parallel.
fn voice_profile(base: Profile, voice: &Voice, has_reference: bool) -> Profile {
    if has_reference {
        Profile {
            split_at_sentence_end: true,
            story_ceiling: base.passage_ceiling.min(base.story_ceiling),
            ..base
        }
    } else {
        batch_planning(base, voice)
    }
}

/// Whether a batched read refills a stopped chunk's row with the next chunk (#811), from `GGTTS_BATCH_REFILL`: on
/// unless it is `0`. Off, the batched scheduler draws batches of [`BATCH_ROWS`](crate::talker::BATCH_ROWS) chunks,
/// each as long as its longest. A chunk's tokens are the same either way.
pub fn batch_refill_on(env: Option<&str>) -> bool {
    env != Some("0")
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            speaker: String::new(),
            language: languages::DEFAULT.into(),
            release: None,
            max_frames: 1200,
            sampling: Sampling::default(),
            device: Device::Cpu,
            trace: None,
            speculate: 1,
            draft_offsets: None,
            draft_tree: None,
            cp_threads: DEFAULT_CP_THREADS,
            decoder_threads: None,
            persistent_pool: DEFAULT_PERSISTENT_POOL,
            auto_batches: false,
            codec_runtime: AUTO_RUNTIME.into(),
            codec_litert: None,
            codec_litert_cache: None,
        }
    }
}

/// The engine as two halves that own separate state ([`Engine::split`]): the generator and the codec decoder.
pub struct Qwen3Tts {
    info: EngineInfo,
    /// The chunking profile the talker's header declares ([`crate::profile_for`]).
    profile: Profile,
    /// What the talker file declares and which release it is, as the load found them.
    languages: Languages,
    /// The row of the load's own language, which a read that gives none is prompted with ([`Engine::read_in`]).
    loaded_language_id: i32,
    generator: QwenGenerator,
    codec: QwenDecoder,
}

/// The generator half ([`ChunkGenerator`]): the talker and code predictor, with the voice every request renders with
/// and the voice's own trace.
pub struct QwenGenerator {
    talker: Talker,
    voice: Voice,
    /// The row the next chunk is prompted with: the load's, or the one the read in progress asked for.
    language_id: i32,
    trace: Option<StopTrace<BufWriter<File>>>,
}

/// The decoder half ([`ChunkDecoder`]): the codec decoder, whole frames to 24 kHz samples.
pub struct QwenDecoder {
    /// The codec decoder, batch and streamed, on its own thread from load ([`DecoderThread`]): every call into the
    /// runtime is made on the thread that created it, whichever thread asks.
    decoder: DecoderThread,
}

impl Qwen3Tts {
    /// Loads the talker GGUF and the codec GGUF on `voice.device` with `threads` CPU threads. Refuses
    /// `voice.sampling` before reading either file if it would decode greedily ([`Sampling::check`]).
    pub fn load(talker: &Path, codec: &Path, threads: i32, voice: Voice) -> Result<Self, EngineError> {
        Self::load_for(talker, codec, threads, voice, None)
    }

    /// [`load`](Self::load) for requests that will carry `instruction`: a checkpoint that takes no style instruction
    /// refuses a non-empty one here, before the speaker is looked up or the codec read, so the error a caller sees
    /// is about the instruction ([`check_instruction`](Self::check_instruction)).
    pub fn load_for(
        talker: &Path,
        codec: &Path,
        threads: i32,
        voice: Voice,
        instruction: Option<&str>,
    ) -> Result<Self, EngineError> {
        Self::load_with_reference(talker, codec, threads, voice, instruction, None)
    }

    /// Load a prepared Qwen reference instead of selecting a named speaker.
    pub fn load_with_reference(
        talker: &Path,
        codec: &Path,
        threads: i32,
        voice: Voice,
        instruction: Option<&str>,
        reference: Option<&Path>,
    ) -> Result<Self, EngineError> {
        voice.sampling.check()?;
        let (mut talker, language) = open_talker(talker, threads, &voice, crate::talker::Plant::None)?;
        if let Some(path) = reference {
            if !voice.speaker.is_empty() {
                return Err(EngineError("choose either a speaker or a voice reference".into()));
            }
            talker.set_reference(path)?;
        }
        Self::with_talker(talker, language, codec, threads, voice, instruction)
    }

    /// [`load`](Self::load) with a planted defect in the talker, for the identity tests' expected failures.
    #[cfg(feature = "plant")]
    pub fn load_planted(
        talker: &Path,
        codec: &Path,
        threads: i32,
        voice: Voice,
        plant: crate::talker::Plant,
    ) -> Result<Self, EngineError> {
        voice.sampling.check()?;
        let (talker, language) = open_talker(talker, threads, &voice, plant)?;
        Self::with_talker(talker, language, codec, threads, voice, None)
    }

    fn with_talker(
        talker: Talker,
        (language_id, languages): (i32, Languages),
        codec: &Path,
        threads: i32,
        mut voice: Voice,
        instruction: Option<&str>,
    ) -> Result<Self, EngineError> {
        // Speculative codebooks (#628): the same distribution in fewer code-predictor passes.
        let mut talker = talker;
        talker.set_cp_threads(voice.cp_threads);
        talker.set_persistent_pool(voice.persistent_pool)?;
        if voice.speculate > 1 {
            let offsets = match &voice.draft_offsets {
                Some(p) => Some(std::rc::Rc::new(talker.load_draft_offsets(p)?)),
                None => None,
            };
            let mut predictor = crate::talker::SpeculativeCodePredictor::new(
                voice.speculate,
                Box::new(crate::talker::HeadDrafter {
                    offsets,
                    ..Default::default()
                }),
            );
            if let Some(p) = &voice.draft_tree {
                predictor.tree = Some(std::rc::Rc::new(crate::talker::TreeShape::load(p)?));
            }
            talker.set_code_predictor(Box::new(predictor));
        }
        // A checkpoint that takes no instruction refuses one here, in the words every front end shows.
        capabilities_of(&talker)
            .check_instruction(instruction)
            .map_err(|r| EngineError(r.to_string()))?;
        // No speaker named: the model's default. Before 2026-11-13 this was always hk_cantonese_speaker, which the
        // released models do not have, so every model given by path failed without --speaker.
        if !talker.has_reference() && voice.speaker.is_empty() && !talker.skips_default_speaker() {
            voice.speaker = talker.default_speaker().ok_or_else(|| {
                EngineError("the talker has no named speakers, so there is no default speaker to use".into())
            })?;
        }
        // An unknown speaker fails here, before any text is rendered, with the model's own speaker names.
        if !talker.has_reference() {
            talker.speaker(&voice.speaker)?;
        }
        let trace = match &voice.trace {
            Some(p) => Some(StopTrace::new(BufWriter::new(
                File::create(p).map_err(|e| EngineError(format!("{}: {e}", p.display())))?,
            ))),
            None => None,
        };
        // The decoder is built on its own thread and lives there (#595), so a GPU runtime is only ever used from the
        // thread that created it; the runtime that loaded comes back with it.
        let (decoder, runtime) = {
            let (codec, decoder_voice) = (codec.to_path_buf(), voice.clone());
            DecoderThread::spawn(move || codec_decoder(&codec, threads, &decoder_voice))?
        };
        // The runtime that loaded, so the backend and every report name it rather than "auto".
        voice.codec_runtime = runtime.to_string();
        Ok(Self {
            profile: voice_profile(crate::profile_for(talker.model_size()), &voice, talker.has_reference()),
            info: EngineInfo {
                family: "qwen3-tts".into(),
                backend: match (voice.device.is_cuda(), voice.codec_runtime.as_str()) {
                    (true, _) => "ggml-cuda",
                    (false, "litert-cpu") => "ggml-cpu+litert-cpu",
                    (false, "litert-gpu") => "ggml-cpu+litert-gpu",
                    (false, "litert-gpu-fp16") => "ggml-cpu+litert-gpu-fp16",
                    (false, _) => "ggml-cpu",
                }
                .into(),
                // Exact parity is measured on CPU only (the golden fixtures). CUDA stays `unmeasured` until fixtures
                // recorded with the reference on CUDA pass both identity checks. LiteRT's decoder is a different
                // numeric path (fp16 weights; within 0.0024 RMS of ggml's on the fixtures), so it is never exact.
                parity: if voice.device.is_cuda() || voice.codec_runtime != "ggml" {
                    "unmeasured"
                } else {
                    "exact"
                }
                .into(),
            },
            languages,
            loaded_language_id: language_id,
            codec: QwenDecoder { decoder },
            generator: QwenGenerator {
                talker,
                voice,
                language_id,
                trace,
            },
        })
    }
}

/// The codec decoder `voice.codec_runtime` names (#583, #758, #759): ggml's, or LiteRT's on the CPU or the GPU (fp32,
/// or fp16 only for `litert-gpu-fp16`) over `voice.codec_litert` with the codec GGUF's configuration. A runtime this build lacks is an error naming the
/// option, never a fallback.
fn codec_decoder(
    codec: &Path,
    threads: i32,
    voice: &Voice,
) -> Result<(Box<dyn CodecDecoder>, &'static str), EngineError> {
    match voice.decoder_threads {
        Some(n) if n < 1 => {
            return Err(EngineError(format!(
                "load.decoder_threads {n}: the codec decoder needs at least one CPU thread"
            )))
        }
        _ => {}
    }
    if voice.codec_runtime == AUTO_RUNTIME {
        return first_that_loads(auto_tries_for(voice), |runtime| {
            #[cfg(test)]
            auto_runtime_tests::TRIED.with(|t| t.borrow_mut().push(runtime));
            let named = Voice {
                codec_runtime: runtime.to_string(),
                ..voice.clone()
            };
            codec_decoder(codec, threads, &named).map(|(decoder, _)| decoder)
        });
    }
    // Generation may run beside the decoder (the default scheduler overlaps where it can), so the decoder's count,
    // given or not, is capped to leave generation its CPUs. Generation is the talker's step on the load's threads,
    // then the code predictor's on its own count, one after the other, so it needs the larger of the two at once.
    // The decoded samples do not depend on the count.
    let generation = voice.cp_threads.map_or(threads, |cp| cp.max(threads));
    let beside = Some(generation);
    let threads = voice.decoder_threads.unwrap_or(threads);
    let ggml = || -> Result<Box<dyn CodecDecoder>, EngineError> {
        let mut decoder = Decoder::load_on(codec, threads, voice.device)?;
        decoder.set_persistent_pool(voice.persistent_pool)?;
        Ok(Box::new(decoder.beside(beside)))
    };
    match voice.codec_runtime.as_str() {
        "ggml" => Ok((ggml()?, "ggml")),
        runtime @ ("litert-cpu" | "litert-gpu" | "litert-gpu-fp16") => {
            if voice.device.is_cuda() {
                return Err(EngineError(format!(
                    "load.codec_runtime {runtime}: the talker runs on cuda; LiteRT's decoder is for --device cpu"
                )));
            }
            let Some(tflite) = &voice.codec_litert else {
                return Err(EngineError(format!(
                    "load.codec_runtime {runtime} needs load.codec_litert, the codec decoder exported to LiteRT"
                )));
            };
            // LiteRT fixes its CPU threads when it compiles, so the summed cap is read once, here.
            let threads = match beside {
                Some(t) => ggtts_ggml_sys::threads_beside(threads, t, ggtts_ggml_sys::allowed_cpus_now()),
                None => threads,
            };
            let runtime = AUTO_ORDER.into_iter().find(|r| *r == runtime).unwrap_or("litert-cpu");
            Ok((litert_decoder(runtime, codec, tflite, threads, voice.codec_litert_cache.as_deref())?, runtime))
        }
        other => Err(EngineError(format!(
            "load.codec_runtime {other}: not a codec runtime this engine runs (ggml, litert-cpu, litert-gpu, litert-gpu-fp16)"
        ))),
    }
}

/// The runtimes an unnamed `load.codec_runtime` tries for `voice` (#800): LiteRT needs its file and a CPU talker,
/// and, where its GPU would run on OpenGL for want of an OpenCL driver, is skipped (#853,
/// [`crate::opencl::android_without_opencl`]); otherwise ggml, as before.
fn auto_tries_for(voice: &Voice) -> Vec<&'static str> {
    let usable = voice.codec_litert.is_some() && !voice.device.is_cuda() && cfg!(all(feature = "litert", unix));
    auto_tries(usable && !crate::opencl::android_without_opencl())
}

/// The runtimes an unnamed `load.codec_runtime` tries, in order (#800): [`AUTO_ORDER`] when LiteRT can run, then
/// `ggml`, which always can.
fn auto_tries(litert_usable: bool) -> Vec<&'static str> {
    let mut tries = if litert_usable { AUTO_ORDER.to_vec() } else { Vec::new() };
    tries.push("ggml");
    tries
}

/// The first of `tries` that `load` loads, with its name; the last one's error when none does.
fn first_that_loads<T>(
    tries: Vec<&'static str>,
    mut load: impl FnMut(&'static str) -> Result<T, EngineError>,
) -> Result<(T, &'static str), EngineError> {
    let mut last = EngineError("load.codec_runtime: no runtime to try".into());
    for runtime in tries {
        match load(runtime) {
            Ok(found) => return Ok((found, runtime)),
            Err(e) => last = e,
        }
    }
    Err(last)
}

#[cfg(all(feature = "litert", unix))]
fn litert_decoder(
    runtime: &str,
    codec: &Path,
    tflite: &Path,
    threads: i32,
    cache: Option<&Path>,
) -> Result<Box<dyn CodecDecoder>, EngineError> {
    let accel = crate::litert::Accel::of_runtime(runtime)
        .ok_or_else(|| EngineError(format!("load.codec_runtime {runtime}: not a LiteRT runtime")))?;
    let config = crate::codec::Config::of_file(codec)?;
    let litert = crate::litert::LiteRtDecoder::load(tflite, config, accel, threads, cache)?;
    // Without a stateful signature, chunks beyond the largest window fall back to ggml.
    let max_frames = litert.max_frames();
    let codec = codec.to_path_buf();
    Ok(Box::new(crate::long_chunks::LongChunks::new(
        Box::new(litert),
        max_frames,
        Box::new(move || {
            crate::codec::Decoder::load_on(&codec, threads, crate::cpu::Device::Cpu)
                .map(|d| Box::new(d) as Box<dyn CodecDecoder>)
        }),
    )))
}

#[cfg(not(all(feature = "litert", unix)))]
fn litert_decoder(
    runtime: &str,
    _: &Path,
    _: &Path,
    _: i32,
    _: Option<&Path>,
) -> Result<Box<dyn CodecDecoder>, EngineError> {
    Err(EngineError(format!(
        "load.codec_runtime {runtime}: this build of ggtts has no LiteRT (built without the litert feature)"
    )))
}

/// What a Qwen3-TTS engine on `talker` supports: everything the family does, except a style instruction on a
/// checkpoint that takes none, which then says why (its type and hidden size).
fn capabilities_of(talker: &Talker) -> Capabilities {
    let mut c = Capabilities::of("qwen3-tts")
        .expect("qwen3-tts is an engine")
        .compiled_devices(cfg!(feature = "cuda"))
        .compiled_codec_runtimes(cfg!(all(feature = "litert", unix)));
    if !talker.supports_instruction() {
        c.instruction = false;
        c.no_instruction_why = talker.check_instruction(Some("an instruction")).err().map(|e| e.0);
    }
    c
}

/// The talker at `path` with the row of the voice's language and what the file says of the others. A language it does not
/// have is refused from the header, before the weights are read. The whole, streamed and batched paths all prompt with
/// this row, until a read asks for another ([`Engine::read_in`]).
fn open_talker(
    path: &Path,
    threads: i32,
    voice: &Voice,
    plant: crate::talker::Plant,
) -> Result<(Talker, (i32, Languages)), EngineError> {
    let identify = |may_hash: bool| match &voice.release {
        Some(lookup) => (lookup.identify)(path, lookup.cache_root.as_deref(), may_hash),
        None => Identity::Unknown,
    };
    Talker::load_with(path, threads, voice.device, plant, |declared| {
        languages::settle(&voice.language, declared, identify).map_err(EngineError)
    })
}

/// What the talker must export this request: what the caller's hooks want, plus `p_stop` when the voice has its
/// own trace.
fn wants_of(hooks: &Hooks, own: bool) -> Wants {
    let w = hooks.wants();
    Wants {
        p_stop: w.p_stop || own,
        logits: w.logits,
    }
}

/// Hand one talker step to the voice's own trace and to the caller's hooks.
fn deliver(
    req: &ChunkRequest<'_>,
    own: &mut Option<StopTrace<BufWriter<File>>>,
    hooks: &mut Hooks,
    frame: i32,
    token: i32,
    p_stop: Option<f64>,
    logits: Option<&[f32]>,
) {
    let s = Step {
        chunk: req.chunk,
        draw: req.draw,
        seed: req.seed,
        frame: frame as u32,
        token: token as u32,
        p_stop,
        p_stop_semantics: p_stop.map(|_| "qwen-sampler-weights/1"),
        logits,
    };
    if let Some(t) = own.as_mut() {
        t.step(&s);
    }
    hooks.step(&s);
}

/// The voice's own trace failed to write: the request fails, as it always has.
fn own_trace_error(own: &Option<StopTrace<BufWriter<File>>>) -> Result<(), EngineError> {
    match own.as_ref().and_then(|t| t.error()) {
        Some(e) => Err(EngineError(format!("trace: {e}"))),
        None => Ok(()),
    }
}

impl Qwen3Tts {
    /// The checkpoint type: `base`, `custom_voice` or `voice_design`.
    pub fn model_type(&self) -> &str {
        self.generator.talker.model_type()
    }

    /// Whether the checkpoint takes a style instruction ([`ChunkRequest::instruction`]): custom_voice at 1.7B and
    /// voice_design. A request with an instruction on any other checkpoint is refused.
    pub fn supports_instruction(&self) -> bool {
        self.generator.talker.supports_instruction()
    }

    /// `Ok` for no instruction or a checkpoint that takes one; the error [`generate`](Engine::generate) would
    /// return otherwise, without rendering anything.
    pub fn check_instruction(&self, instruction: Option<&str>) -> Result<(), EngineError> {
        self.generator.talker.check_instruction(instruction)
    }

    /// `Ok` for steering this talker can take ([`ChunkRequest::steer`]): every layer in range and every vector of
    /// the talker's hidden size. The error [`generate`](Engine::generate) would return otherwise, without rendering
    /// anything.
    pub fn check_steer(&self, steer: &Steering) -> Result<(), EngineError> {
        self.generator.talker.check_steer(steer)
    }

    /// The talker, for checks that drive it directly ([`Talker::prefill_hidden`]).
    pub fn talker_mut(&mut self) -> &mut Talker {
        &mut self.generator.talker
    }

    /// Render one request with frame-level streaming: the talker hands each frame to the decoder's frame decoder ([`CodecDecoder::stream`]; today's is
    /// [`IncrementalDecoder`](crate::stream::IncrementalDecoder))
    /// as it is generated, and `sink` gets each batch of ready samples with the number of frames generated so far.
    /// `every` and `hold` are the decoder's (see [`crate::stream`]): at `hold = 32` the concatenated samples were
    /// measured bit-identical to [`decode`](Engine::decode) of the same codes on CPU. Returns the codes, as
    /// [`generate`](Engine::generate) would. Like `generate`, it is prompted in the language [`Engine::read_in`] set
    /// last, the load's until then.
    pub fn render_streamed(
        &mut self,
        req: &ChunkRequest<'_>,
        every: usize,
        hold: usize,
        sink: &mut dyn FnMut(&[f32], usize),
    ) -> Result<Generated, EngineError> {
        ggtts_core::engine::refuse_reference(req, "qwen3-tts")?;
        let QwenGenerator {
            talker,
            voice,
            language_id,
            trace,
        } = &mut self.generator;
        let decoder = &mut self.codec.decoder;
        let mut hooks = Hooks::new();
        let wants = wants_of(&hooks, trace.is_some());
        let mut inc = decoder.stream(every, hold);
        let mut failed: Option<EngineError> = None;
        let mut frames = 0usize;
        let mut hook = |codes: &[i32]| {
            frames += 1;
            if failed.is_some() {
                return;
            }
            match inc.push(codes) {
                Ok(Some(samples)) if !samples.is_empty() => sink(&samples, frames),
                Ok(_) => {}
                Err(e) => failed = Some(e),
            }
        };
        let mut on_step = |frame, token, p_stop, logits: Option<&[f32]>| {
            deliver(req, trace, &mut hooks, frame, token, p_stop, logits)
        };
        let g = talker.generate_steered(
            req.text,
            req.instruction(),
            &voice.speaker,
            *language_id,
            req.seed,
            voice.max_frames,
            voice.sampling,
            req.steer,
            wants.any().then_some((wants, &mut on_step as &mut _)),
            Some(&mut hook),
        )?;
        own_trace_error(trace)?;
        if let Some(e) = failed {
            return Err(e);
        }
        let tail = inc.finish()?;
        if !tail.is_empty() {
            sink(&tail, inc.frames());
        }
        let frames = g
            .codes
            .iter()
            .map(|&c| u16::try_from(c).map_err(|_| EngineError(format!("codec token {c} out of range"))))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Generated {
            units: Units::Codes(Codes { codebooks: 16, frames }),
            stop: g.stop,
        })
    }
}

impl Qwen3Tts {
    /// The speaker every request renders with: the one the voice named, or the model's default resolved at load.
    pub fn speaker(&self) -> &str {
        &self.generator.voice.speaker
    }
}

/// The engine is its halves: every generate method is the generator's and `decode` is the codec's, so a render through
/// [`Engine`] and one through [`Engine::split`] run the same code.
impl Engine for Qwen3Tts {
    fn capabilities(&self) -> Capabilities {
        capabilities_of(&self.generator.talker)
    }
    fn speakers(&self) -> Vec<String> {
        self.generator.talker.speaker_names()
    }
    fn languages(&self) -> languages::Listing {
        languages::listing(&self.languages)
    }
    /// The prompt is built from the row on every request, so nothing a read before it prepared has to be dropped.
    fn read_in(&mut self, language: Option<&str>) -> Result<(), String> {
        self.generator.language_id = languages::for_read(language, self.loaded_language_id, &self.languages)?;
        Ok(())
    }
    fn info(&self) -> &EngineInfo {
        &self.info
    }

    fn p_stop_semantics(&self) -> Option<&'static str> {
        Some("qwen-sampler-weights/1")
    }

    fn supports_layer_hooks(&self) -> bool {
        true
    }

    fn profile(&self) -> &Profile {
        &self.profile
    }

    /// A talker and its code predictor, each with its prefill.
    fn component_names(&self) -> &'static [&'static str] {
        ggtts_core::components::TALKER_COMPONENTS
    }

    /// Sixteen codebooks of codec tokens, one frame a step, at the codec's own frame and sample rates.
    fn unit_format(&self) -> Option<UnitFormat> {
        let config = self.codec.decoder.config();
        Some(UnitFormat {
            kind: UnitKind::Codes,
            width: 16,
            frames_per_step: 1,
            step_audio_s: crate::BATCH_STREAM_RATE.step_audio_s,
            sample_rate: config.sample_rate as u32,
        })
    }

    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.generator.generate(req)
    }

    fn generate_traced(&mut self, req: &ChunkRequest<'_>, events: &mut dyn Events) -> Result<Generated, EngineError> {
        self.generator.generate_traced(req, events)
    }

    fn generate_hooked(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        hooks: &mut Hooks,
    ) -> Result<Generated, EngineError> {
        self.generator.generate_hooked(req, events, hooks)
    }

    fn supports_cancellation(&self) -> bool {
        self.generator.supports_cancellation()
    }

    fn generate_cancellable(
        &mut self,
        req: &ChunkRequest<'_>,
        signal: &ggtts_core::cancel::CancelSignal,
    ) -> Result<ggtts_core::cancel::CancelOutcome<Generated>, EngineError> {
        self.generator.generate_cancellable(req, signal)
    }

    fn decode(&mut self, req: &DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        self.codec.decode(req)
    }

    fn decode_contract(&mut self) -> DecodeContract {
        self.codec.contract()
    }

    fn split(&mut self) -> Option<Split<'_>> {
        Some(Split {
            generator: &mut self.generator,
            decoder: &mut self.codec,
        })
    }
}

impl ChunkGenerator for QwenGenerator {
    fn family(&self) -> &str {
        "qwen3-tts"
    }

    /// The talker's component timers ([`crate::timers`]), as the core reports them; `None` in an `untimed` build.
    fn take_component_times(&mut self) -> Option<ggtts_core::components::ComponentTimings> {
        self.talker
            .take_component_times()
            .map(|t| ggtts_core::components::ComponentTimings {
                talker_prefill_ns: Some(t.talker_prefill_ns),
                talker_step_ns: Some(t.talker_step_ns),
                talker_steps: Some(t.talker_steps),
                code_predictor_ns: Some(t.code_predictor_ns),
                code_predictor_calls: Some(t.code_predictor_calls),
                code_predictor_prefill_ns: t.code_predictor_prefill_ns,
                batch_by_live_rows: t.batch_by_live_rows,
                named: ggtts_core::components::NO_NAMED,
            })
    }

    fn generate(&mut self, req: &ChunkRequest<'_>) -> Result<Generated, EngineError> {
        self.generate_hooked(req, &mut NullEvents, &mut Hooks::new())
    }

    fn generate_traced(&mut self, req: &ChunkRequest<'_>, events: &mut dyn Events) -> Result<Generated, EngineError> {
        self.generate_hooked(req, events, &mut Hooks::new())
    }

    fn generate_hooked(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        hooks: &mut Hooks,
    ) -> Result<Generated, EngineError> {
        match self.generate_with(req, events, hooks, None, None)? {
            CancelOutcome::Completed(g) => Ok(g),
            _ => unreachable!("generation without a cancel signal cannot stop or be unsupported"),
        }
    }

    fn generate_framed(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        hooks: &mut Hooks,
        cancel: Option<&CancelSignal>,
        on_frame: &mut dyn FnMut(UnitsRef<'_>),
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        // As generate_cancellable: the voice's own trace cannot be stopped part way.
        if cancel.is_some() && self.trace.is_some() {
            return Ok(CancelOutcome::Unsupported);
        }
        let mut frame = Vec::with_capacity(16);
        let mut hook = |codes: &[i32]| {
            frame.clear();
            // A code the codec cannot take is refused when the generation's codes are read back, below.
            frame.extend(codes.iter().map(|&c| u16::try_from(c).unwrap_or(u16::MAX)));
            on_frame(UnitsRef::code_frame(&frame));
        };
        self.generate_with(req, events, hooks, Some(&mut hook), cancel)
    }

    fn auto_batches(&self) -> bool {
        self.voice.auto_batches
    }

    fn batch_refills(&self) -> bool {
        batch_refill_on(std::env::var("GGTTS_BATCH_REFILL").ok().as_deref())
    }

    fn batch_rows(&self) -> usize {
        // A batch runs the plain code predictor, so a voice that drafts speculative codebooks is drawn alone.
        if self.voice.speculate > 1 {
            1
        } else {
            crate::talker::BATCH_ROWS
        }
    }

    /// [`Talker::generate_refilled`] at [`BATCH_ROWS`](crate::talker::BATCH_ROWS) rows: any number of requests, each
    /// later one taking the row of the first to stop (#811); with no more requests than rows it is
    /// [`Talker::generate_batch`]. A single request runs on a graph of one row, so it steps at the cost of one row
    /// rather than of four padded ones (#672: a live read draws its first chunks alone as passes of one row).
    /// Steering and the voice's own trace are refused: neither has a batched path.
    fn generate_batch(
        &mut self,
        reqs: &[ChunkRequest<'_>],
        cancel: Option<&CancelSignal>,
        on_frame: &mut dyn FnMut(usize, UnitsRef<'_>),
        on_row_end: &mut dyn FnMut(usize, &Generated),
    ) -> Result<CancelOutcome<Vec<Generated>>, EngineError> {
        if self.trace.is_some() {
            return Err(EngineError(
                "a voice with its own trace cannot generate chunks in a batch".into(),
            ));
        }
        if self.voice.speculate > 1 {
            return Err(EngineError(format!(
                "a voice with speculative codebooks (speculate {}) cannot generate chunks in a batch",
                self.voice.speculate
            )));
        }
        for req in reqs {
            ggtts_core::engine::refuse_reference(req, "qwen3-tts")?;
        }
        if let Some(i) = reqs.iter().position(|r| r.steer.is_some()) {
            return Err(EngineError(format!("request {i} is steered; a batch cannot steer")));
        }
        let chunks: Vec<crate::talker::BatchChunk<'_>> = reqs
            .iter()
            .map(|r| crate::talker::BatchChunk {
                text: r.text,
                instruction: r.instruction(),
                seed: r.seed,
            })
            .collect();
        let mut frame = Vec::with_capacity(16);
        let mut hook = |i: usize, codes: &[i32]| {
            frame.clear();
            // A code the codec cannot take is refused when the codes are read back, below.
            frame.extend(codes.iter().map(|&c| u16::try_from(c).unwrap_or(u16::MAX)));
            on_frame(i, UnitsRef::code_frame(&frame));
        };
        // A chunk whose codes the codec cannot take is not handed out early; the same error ends the call below.
        let mut end = |i: usize, g: &crate::talker::Generation| {
            if let Ok(generated) = generated_of(g.clone()) {
                on_row_end(i, &generated);
            }
        };
        let outcome = self.talker.generate_refilled(
            &chunks,
            &self.voice.speaker,
            self.language_id,
            self.voice.max_frames,
            self.voice.sampling,
            crate::batch_graph_rows(reqs.len(), crate::talker::BATCH_ROWS),
            &mut hook,
            &mut end,
            cancel,
        )?;
        Ok(match outcome {
            CancelOutcome::Completed(gs) => {
                CancelOutcome::Completed(gs.into_iter().map(generated_of).collect::<Result<_, _>>()?)
            }
            CancelOutcome::Stopped => CancelOutcome::Stopped,
            CancelOutcome::Unsupported => CancelOutcome::Unsupported,
        })
    }

    fn supports_cancellation(&self) -> bool {
        self.trace.is_none()
    }

    fn generate_cancellable(
        &mut self,
        req: &ChunkRequest<'_>,
        signal: &ggtts_core::cancel::CancelSignal,
    ) -> Result<ggtts_core::cancel::CancelOutcome<Generated>, EngineError> {
        use ggtts_core::cancel::CancelOutcome;
        ggtts_core::engine::refuse_reference(req, "qwen3-tts")?;
        if self.trace.is_some() {
            return Ok(CancelOutcome::Unsupported);
        }
        match self.talker.generate_cancellable(
            req.text,
            req.instruction(),
            &self.voice.speaker,
            self.language_id,
            req.seed,
            self.voice.max_frames,
            self.voice.sampling,
            req.steer,
            signal,
        )? {
            CancelOutcome::Stopped => Ok(CancelOutcome::Stopped),
            CancelOutcome::Unsupported => Ok(CancelOutcome::Unsupported),
            CancelOutcome::Completed(g) => Ok(CancelOutcome::Completed(generated_of(g)?)),
        }
    }
}

/// The talker's generation as the core's: frame-major `u16` codes, 16 codebooks.
fn generated_of(g: Generation) -> Result<Generated, EngineError> {
    let frames = g
        .codes
        .iter()
        .map(|&c| u16::try_from(c).map_err(|_| EngineError(format!("codec token {c} out of range"))))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Generated {
        units: Units::Codes(Codes { codebooks: 16, frames }),
        stop: g.stop,
    })
}

impl QwenGenerator {
    /// The body of [`generate_hooked`](ChunkGenerator::generate_hooked) and
    /// [`generate_framed`](ChunkGenerator::generate_framed): the trace's step events, the hooks' steps and layers,
    /// and, when given, each frame to `on_frame` and `cancel` polled.
    fn generate_with(
        &mut self,
        req: &ChunkRequest<'_>,
        events: &mut dyn Events,
        hooks: &mut Hooks,
        on_frame: Option<&mut FrameHook<'_>>,
        cancel: Option<&CancelSignal>,
    ) -> Result<CancelOutcome<Generated>, EngineError> {
        ggtts_core::engine::refuse_reference(req, "qwen3-tts")?;
        let tracing = events.level() > 0;
        let wants = wants_of(hooks, self.trace.is_some() || tracing);
        let layers = hooks.layers();
        let hooks = RefCell::new(hooks);
        let trace = &mut self.trace;
        let mut on_step = |frame, token, p_stop, logits: Option<&[f32]>| {
            if tracing {
                if let Ok(token) = u16::try_from(token) {
                    events.emit(Event::Step {
                        chunk: req.chunk,
                        frame: frame as u32,
                        token,
                        p_stop,
                        entropy: None,
                        top1_p: None,
                        rank: None,
                        cb: None,
                        cb_p: None,
                    });
                }
            }
            deliver(req, trace, *hooks.borrow_mut(), frame, token, p_stop, logits);
        };
        let mut on_layer = |frame: i32, token: i32, layer: usize, is_eos: bool, values: &[f32]| {
            let step = LayerStep {
                chunk: req.chunk,
                draw: req.draw,
                seed: req.seed,
                frame: frame as u32,
                token: token as u32,
                is_eos,
                layer,
                values,
            };
            hooks.borrow_mut().layer(&step);
        };
        let layer_callback = (!layers.is_empty()).then_some(&mut on_layer as &mut _);
        let outcome = self.talker.generate_steered_inner(
            req.text,
            req.instruction(),
            &self.voice.speaker,
            self.language_id,
            req.seed,
            self.voice.max_frames,
            self.voice.sampling,
            req.steer,
            &layers,
            layer_callback,
            wants.any().then_some((wants, &mut on_step as &mut _)),
            on_frame,
            cancel,
        )?;
        own_trace_error(&self.trace)?;
        Ok(match outcome {
            CancelOutcome::Completed(g) => CancelOutcome::Completed(generated_of(g)?),
            CancelOutcome::Stopped => CancelOutcome::Stopped,
            CancelOutcome::Unsupported => CancelOutcome::Unsupported,
        })
    }
}

// The decoder half holds only the channels to its decoder thread, so it is `Send` without an `unsafe impl`: the
// overlapped scheduler's worker may ask it to decode, and the runtime still runs on the thread that created it.

/// The decoder's name in a refusal of units it does not take.
const CODEC_DECODER: &str = "the qwen3-tts codec decoder";

impl ChunkDecoder for QwenDecoder {
    fn sendable(&mut self) -> Option<&mut (dyn ChunkDecoder + Send)> {
        Some(self)
    }

    fn decode(&mut self, req: &DecodeRequest<'_>) -> Result<Pcm, EngineError> {
        let codes = req.units.codes_for(CODEC_DECODER)?;
        if codes.codebooks != 16 {
            return Err(EngineError(format!(
                "{} codebooks; the codec needs 16",
                codes.codebooks
            )));
        }
        if codes.frames.is_empty() {
            return Ok(Pcm {
                samples: Vec::new(),
                sample_rate: self.decoder.config().sample_rate as u32,
            });
        }
        let c: Vec<i32> = codes.frames.iter().map(|&x| i32::from(x)).collect();
        self.decoder.decode(&c)
    }

    /// The codec decoder's contract. It draws no noise, so it ignores a request's seed, and it may run on another
    /// thread. Carried-state blocks ([`ChunkDecoder::carried_block`], for `render.batch_decode` `carried`, #977) are
    /// the LiteRT file's carried-state signature, of that signature's block; the ggml decoder has none through
    /// this trait. Without them the contract is the exact-prefix stream: every earlier frame as left context,
    /// [`DEFAULT_HOLD`](crate::stream::DEFAULT_HOLD) frames held back, in blocks of
    /// [`DEFAULT_EVERY`](crate::stream::DEFAULT_EVERY). Its own frame stream
    /// ([`native_frame_stream`](ChunkDecoder::native_frame_stream)) is used in place of either.
    fn contract(&mut self) -> DecodeContract {
        let sample_rate = self.decoder.config().sample_rate as u32;
        match self.decoder.carried_block_frames() {
            Some(block) => DecodeContract::carried(block, sample_rate).on_another_thread(),
            None => DecodeContract {
                carried_state: false,
                block_frames: crate::stream::DEFAULT_EVERY,
                lookahead_frames: crate::stream::DEFAULT_HOLD,
                left_context_frames: DecodeContract::ALL,
                sendable: true,
                sample_rate,
            },
        }
    }

    fn carried_block(
        &mut self,
        state: &mut ggtts_core::engine::CarriedState,
        units: &Units,
        pos: usize,
    ) -> Result<Vec<f32>, EngineError> {
        let codes = units.codes_for(CODEC_DECODER)?;
        if codes.codebooks != 16 {
            return Err(EngineError(format!(
                "{} codebooks; the codec needs 16",
                codes.codebooks
            )));
        }
        let c: Vec<i32> = codes.frames.iter().map(|&x| i32::from(x)).collect();
        self.decoder.carried_block(state, &c, pos)
    }

    /// The carried-state frame decoder ([`Context::Carried`], #597) in blocks of
    /// [`DEFAULT_EVERY`](crate::stream::DEFAULT_EVERY) frames (about a second), for `render.stream_unit` `frame`. A
    /// decoder that cannot carry state (the LiteRT decoder) streams by the exact prefix instead (#863), which
    /// re-decodes the chunk so far at each block: the frame modes run on every backend rather than failing the read.
    fn has_native_frame_stream(&self) -> bool {
        true
    }

    fn native_frame_stream(&mut self, _seed: u64) -> Option<Result<Box<dyn FrameStream + '_>, EngineError>> {
        Some(self.carried_or_prefix_stream())
    }
}

impl QwenDecoder {
    /// [`ChunkDecoder::native_frame_stream`].
    fn carried_or_prefix_stream(&mut self) -> Result<Box<dyn FrameStream + '_>, EngineError> {
        let sample_rate = self.decoder.config().sample_rate as u32;
        let (inner, context) = self
            .decoder
            .stream_carried_or_prefix(crate::stream::DEFAULT_EVERY, crate::stream::DEFAULT_HOLD)?;
        if context != Context::Carried {
            tracing::debug!(
                target: "ggtts",
                component = "codec",
                event = "frame_stream_prefix",
                "this codec decoder carries no state between blocks; the frame stream re-decodes the prefix"
            );
        }
        Ok(Box::new(CarriedFrames {
            inner,
            sample_rate,
            frame: Vec::with_capacity(16),
        }))
    }
}

/// [`QwenDecoder`]'s own frame stream: the codec's frame decoder, taking the core's `u16` codes.
struct CarriedFrames<'d> {
    inner: Box<dyn FrameDecoder + 'd>,
    sample_rate: u32,
    frame: Vec<i32>,
}

impl FrameStream for CarriedFrames<'_> {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn push(&mut self, frame: UnitsRef<'_>) -> Result<Vec<f32>, EngineError> {
        let frame = frame.codes_for(CODEC_DECODER)?;
        self.frame.clear();
        self.frame.extend(frame.iter().map(|&c| i32::from(c)));
        Ok(self.inner.push(&self.frame)?.unwrap_or_default())
    }

    fn finish(&mut self) -> Result<Vec<f32>, EngineError> {
        self.inner.finish()
    }
}

/// The #869 failure on real files, opt-in: `GGTTS_TEST_LITERT_TFLITE` (a decoder file whose largest decode size is
/// under 241 frames, such as the default 64-192 export), `GGTTS_TEST_CODEC` (the codec GGUF) and LiteRT's library on
/// the loader path; `GGTTS_TEST_LITERT_RUNTIME` picks the runtime (default `litert-cpu`). A 241-frame chunk through the LiteRT runtime decodes, and its samples are ggml's one-shot decode
/// of the same codes exactly (it is decoded whole on ggml); a chunk that fits still decodes on LiteRT.
#[cfg(all(test, feature = "litert", unix))]
mod long_chunk_files {
    use super::*;

    #[test]
    #[ignore = "needs LiteRT's library, a decoder file and the codec GGUF; see the module doc"]
    fn a_241_frame_chunk_on_litert_decodes_as_ggml_does() {
        let (Ok(tflite), Ok(codec)) = (
            std::env::var("GGTTS_TEST_LITERT_TFLITE"),
            std::env::var("GGTTS_TEST_CODEC"),
        ) else {
            panic!("set GGTTS_TEST_LITERT_TFLITE and GGTTS_TEST_CODEC");
        };
        let (tflite, codec) = (Path::new(&tflite), Path::new(&codec));
        // The runtime the read uses: `litert-cpu` unless `GGTTS_TEST_LITERT_RUNTIME` names another (`litert-gpu-fp16`).
        let runtime = std::env::var("GGTTS_TEST_LITERT_RUNTIME").unwrap_or_else(|_| "litert-cpu".into());
        let mut litert = litert_decoder(&runtime, codec, tflite, 4, None).unwrap();
        let nq = litert.config().n_codebooks as usize;
        let mut state = 12345u32;
        let codes: Vec<i32> = (0..241 * nq)
            .map(|_| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
                ((state >> 16) % 2048) as i32
            })
            .collect();
        let long = litert.decode(&codes).expect("a 241-frame chunk decodes");
        let mut ggml = Decoder::load_on(codec, 4, crate::cpu::Device::Cpu).unwrap();
        let reference = ggml.decode(&codes).unwrap();
        assert_eq!(long.samples.len(), reference.samples.len());
        assert!(
            long.samples == reference.samples,
            "the long chunk is ggml's decode exactly"
        );
        let short = litert
            .decode(&codes[..150 * nq])
            .expect("a chunk that fits decodes on LiteRT");
        assert_eq!(short.samples.len(), 150 * long.samples.len() / 241);
    }
}

#[cfg(test)]
mod auto_runtime_tests {
    use super::{auto_tries, first_that_loads, EngineError, AUTO_ORDER, AUTO_RUNTIME};
    use std::cell::RefCell;

    thread_local! {
        /// The runtimes the unnamed branch of `codec_decoder` tried on this thread, in order.
        pub(super) static TRIED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    /// #853: the app binds the export as a file, so the engine is what keeps it off LiteRT. With the export given,
    /// the runtime unset and no OpenCL driver (forced), `codec_decoder` tries ggml alone; unforced, a LiteRT build
    /// tries the GPU first. Neither codec exists, so every try fails; what is checked is which runtimes were tried.
    #[test]
    fn without_opencl_a_given_export_decodes_with_ggml() {
        let voice = super::Voice {
            codec_litert: Some("missing-codec.tflite".into()),
            ..Default::default()
        };
        let tried = |forced: bool| {
            crate::opencl::force_android_without_opencl(forced);
            TRIED.with(|t| t.borrow_mut().clear());
            let _ = super::codec_decoder(std::path::Path::new("missing-codec.gguf"), 1, &voice);
            crate::opencl::force_android_without_opencl(false);
            TRIED.with(|t| std::mem::take(&mut *t.borrow_mut()))
        };
        assert_eq!(tried(true), ["ggml"], "no OpenCL: ggml alone");
        let (_, loaded) = first_that_loads(super::auto_tries_for(&voice), |_| Ok::<_, EngineError>(())).unwrap();
        if cfg!(all(feature = "litert", unix)) {
            assert_eq!(tried(false), auto_tries(true), "with OpenCL: the GPU first, as before");
            assert_eq!(loaded, "litert-gpu-fp16");
        }
        crate::opencl::force_android_without_opencl(true);
        let (_, loaded) = first_that_loads(super::auto_tries_for(&voice), |_| Ok::<_, EngineError>(())).unwrap();
        crate::opencl::force_android_without_opencl(false);
        assert_eq!(loaded, "ggml", "no OpenCL: ggml is the backend that loads");
    }

    /// #800 AC1: unnamed, with LiteRT usable, the fp16 GPU decoder is tried first, then the fp32 GPU, then LiteRT on
    /// the CPU, then ggml; a planted failure of each falls through to the next, and the result names the one that loaded.
    #[test]
    fn an_unnamed_runtime_is_the_fastest_that_loads() {
        assert_eq!(super::Voice::default().codec_runtime, AUTO_RUNTIME);
        assert_eq!(auto_tries(true), ["litert-gpu-fp16", "litert-gpu", "ggml"]);
        assert_eq!(auto_tries(false), ["ggml"]);
        assert_eq!(AUTO_ORDER[0], "litert-gpu-fp16");
        // #818: LiteRT on the CPU is never tried unnamed, so a device whose GPU does not load falls to ggml.
        assert!(!auto_tries(true).contains(&"litert-cpu"));
        assert_eq!(auto_tries(true).last(), Some(&"ggml"));
        for failing in 0..3 {
            let mut tried = Vec::new();
            let (_, loaded) = first_that_loads(auto_tries(true), |r| {
                tried.push(r);
                if tried.len() <= failing {
                    Err(EngineError(format!("load.codec_runtime {r}: planted failure")))
                } else {
                    Ok(())
                }
            })
            .unwrap();
            assert_eq!(loaded, auto_tries(true)[failing], "{failing} planted failures");
            assert_eq!(tried, auto_tries(true)[..=failing]);
        }
    }

    /// #800 AC2: when nothing loads, not even ggml, the error is ggml's, the last tried.
    #[test]
    fn when_nothing_loads_the_error_is_the_last_runtimes() {
        let e = first_that_loads(auto_tries(true), |r| -> Result<(), _> {
            Err(EngineError(format!("{r} failed")))
        })
        .unwrap_err();
        assert_eq!(e.0, "ggml failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #782, #984: Android runs the code predictor on two threads when `load.subtalker_threads` is unset; other
    /// targets run it on the load's threads (none).
    #[test]
    fn the_code_predictor_defaults_to_two_threads_on_android_only() {
        assert_eq!(default_cp_threads(true), Some(2));
        assert_eq!(default_cp_threads(false), None);
        assert_eq!(DEFAULT_CP_THREADS, default_cp_threads(cfg!(target_os = "android")));
        assert_eq!(Voice::default().cp_threads, DEFAULT_CP_THREADS);
        assert_eq!(Voice::default().persistent_pool, DEFAULT_PERSISTENT_POOL);
    }

    /// #782, #984: the build for Android carries the two-thread, persistent-pool default (Android test build only).
    #[cfg(target_os = "android")]
    #[test]
    fn an_android_build_defaults_the_code_predictor_to_two_threads_on_a_persistent_pool() {
        assert_eq!(DEFAULT_CP_THREADS, Some(2));
        assert!(DEFAULT_PERSISTENT_POOL);
    }

    /// #782, #984: every other build leaves the code predictor on the load's threads and ggml's pool per compute.
    #[cfg(not(target_os = "android"))]
    #[test]
    fn a_non_android_build_leaves_the_code_predictor_on_the_load_threads() {
        assert_eq!(DEFAULT_CP_THREADS, None);
        assert!(!DEFAULT_PERSISTENT_POOL);
    }

    /// #351 AC4: a greedy sub-talker is refused at load too, with the reason.
    #[test]
    fn greedy_subtalker_sampling_is_refused_at_load() {
        for t in [0.0, -1.0, f32::NAN] {
            let voice = Voice {
                sampling: Sampling {
                    subtalker_temperature: Some(t),
                    ..Sampling::default()
                },
                ..Voice::default()
            };
            let e = Qwen3Tts::load(Path::new("no-talker.gguf"), Path::new("no-codec.gguf"), 1, voice)
                .err()
                .expect("a greedy sub-talker must be refused");
            assert!(e.0.contains("greedy decoding of the sub-talker"), "{t}: {}", e.0);
        }
    }

    /// Review of #351: a top-k of 1 is greedy decoding, refused at load for the talker and the sub-talker.
    #[test]
    fn a_top_k_of_1_is_refused_at_load() {
        for (sampling, says) in [
            (
                Sampling {
                    top_k: 1,
                    ..Sampling::default()
                },
                "top-k 1 refused",
            ),
            (
                Sampling {
                    subtalker_top_k: Some(1),
                    ..Sampling::default()
                },
                "sub-talker top-k 1 refused",
            ),
        ] {
            let voice = Voice {
                sampling,
                ..Voice::default()
            };
            let e = Qwen3Tts::load(Path::new("no-talker.gguf"), Path::new("no-codec.gguf"), 1, voice)
                .err()
                .expect("top-k 1 must be refused");
            assert!(e.0.contains(says) && e.0.contains("greedy decoding"), "{}", e.0);
        }
        assert!(Sampling {
            top_k: 2,
            subtalker_top_k: Some(0),
            ..Sampling::default()
        }
        .check()
        .is_ok());
    }

    #[test]
    fn greedy_sampling_is_refused_at_load() {
        for temperature in [0.0, -1.0, f32::NAN] {
            let voice = Voice {
                sampling: Sampling {
                    temperature,
                    ..Sampling::default()
                },
                ..Voice::default()
            };
            // The files do not exist: the refusal comes first, before either is read.
            let e = Qwen3Tts::load(Path::new("no-talker.gguf"), Path::new("no-codec.gguf"), 1, voice)
                .err()
                .expect("greedy sampling must be refused");
            assert!(e.0.contains("greedy decoding"), "{temperature}: {}", e.0);
        }
    }

    #[test]
    fn the_default_sampling_passes() {
        assert!(Sampling::default().check().is_ok());
    }
}

#[cfg(test)]
mod batch_planning_tests {
    use super::{batch_planning, Voice, BATCH_OPENING};

    #[test]
    fn reference_keeps_whole_sentences_in_playback_and_export() {
        use ggtts_core::{options::Options, planning::PlanningMode, text::plan};
        let voice = Voice {
            auto_batches: true,
            ..Voice::default()
        };
        let opening = "落咗成晚雨，朝早六點，阿晴照舊去碼頭開舖。";
        let next = "佢打開咗把紅遮。";
        let paragraphs = [format!("{opening}{next}").repeat(3)];
        for base in [crate::PROFILE, crate::PROFILE_0B6] {
            let named = super::voice_profile(base, &voice, false);
            assert_eq!(named, batch_planning(base, &voice));
            let cloned = super::voice_profile(base, &voice, true);
            assert_eq!(cloned.story_ceiling, base.passage_ceiling);
            for mode in [PlanningMode::Playback, PlanningMode::Offline] {
                let options = Options::default();
                let p = options.chunk_profile_for(&cloned, mode);
                let chunks = plan(&p, &paragraphs, p.story_ceiling).unwrap();
                assert_eq!(
                    chunks.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
                    [opening, next, opening, next, opening, next]
                );
                let p = options.chunk_profile_for(&named, mode);
                let control = plan(&p, &paragraphs, p.story_ceiling).unwrap();
                assert_ne!(control[0].text, opening);
            }
        }
    }

    #[test]
    fn reference_splits_a_long_question_at_a_clause() {
        let p = super::voice_profile(crate::PROFILE, &Voice::default(), true);
        let text = "直到對面賣報紙嘅伯伯行過嚟，笑住問佢，仲記唔記得舊年打風嗰晚呀？";
        let chunks = ggtts_core::text::plan(&p, &[text.into()], p.story_ceiling).unwrap();
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[1].text, "仲記唔記得舊年打風嗰晚呀？");
        assert_eq!(chunks.iter().map(|c| c.text.as_str()).collect::<String>(), text);
    }

    #[test]
    fn reference_respects_shorter_explicit_ceiling_for_long_sentences() {
        use ggtts_core::{options::Options, text::plan};
        let base = super::voice_profile(crate::PROFILE, &Voice::default(), true);
        let mut opts = Options::default();
        opts.render.chunk_ceiling = Some(12);
        let p = opts.chunk_profile(&base);
        let text = "落咗成晚雨，朝早六點，阿晴照舊去碼頭開舖。";
        let chunks = plan(&p, &[text.into()], p.story_ceiling).unwrap();
        assert!(chunks.len() > 1);
        assert!(chunks.iter().all(|c| c.text.chars().count() <= 12));
        assert_eq!(chunks.iter().map(|c| c.text.as_str()).collect::<String>(), text);
    }

    /// #971: a voice that batches under `auto` plans for its rows with a short opener, and #1003 its hold caps; one that
    /// does not, or one drawn a row at a time (speculative codebooks), keeps the protocol profile as it is.
    #[test]
    fn only_a_batching_voice_balances_its_plan() {
        let base = crate::PROFILE;
        assert_eq!(batch_planning(base, &Voice::default()), base);
        let batching = Voice {
            auto_batches: true,
            ..Voice::default()
        };
        let p = batch_planning(base, &batching);
        assert_eq!(p.balance_rows, crate::talker::BATCH_ROWS);
        assert_eq!(p.balance_opening, BATCH_OPENING);
        assert_eq!(p.stream_rate, crate::BATCH_STREAM_RATE);
        assert_eq!((p.hold_clause_s, p.hold_sentence_s), crate::BATCH_HOLDS);
        assert_eq!(
            Profile {
                balance_rows: 0,
                balance_opening: 0,
                stream_rate: ggtts_core::planning::StreamRate::UNKNOWN,
                hold_clause_s: base.hold_clause_s,
                hold_sentence_s: base.hold_sentence_s,
                ..p
            },
            base,
            "nothing else changes"
        );
        let speculating = Voice {
            speculate: 2,
            ..batching
        };
        assert_eq!(batch_planning(base, &speculating), base);
    }

    use ggtts_core::profile::Profile;
}
