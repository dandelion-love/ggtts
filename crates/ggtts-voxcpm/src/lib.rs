//! The VoxCPM engine family: VoxCPM 1.5 and VoxCPM2, tokenizer-free speech models that generate continuous latent
//! patches with a language model and a flow head, and decode them with a VAE.
//!
//! * [`layout`]: reads a model GGUF's header, takes every size from its metadata, and checks that the file is a
//!   VoxCPM model of a version the engine knows and holds each generator tensor at the shape those sizes give. A
//!   file that fails is refused with what is wrong. It needs no compute backend.
//! * [`tokenizer`]: the text to the tokens the model reads, from the vocabulary in the model file.
//! * [`noise`]: the noise each patch's flow starts from, drawn from the seed in a documented order, or injected.
//! * [`solver`]: the flow's time schedule, its time embedding and the guidance rule: arithmetic, no backend.
//! * [`runtime`]: which runtime the decoder or the flow head runs on, the load check a runtime other than the CPU
//!   must pass, and the rule for falling back to the CPU. No backend.
//! * [`generator`] (with the `ggml` feature): the language models, local encoder and flow head on ggml. Text
//!   tokens in, latent patches out, with a stop decision, a length cap, cancellation and component timings.
//! * [`vae`] (with the `ggml` feature): the VAE decoder on ggml. Latent frames in, audio out; it is causal, so a
//!   chunk decoded a patch at a time is the chunk decoded whole.
//! * [`engine`] (with the `ggml` feature): the two halves behind the traits the shared pipeline drives, as the
//!   `voxcpm` engine.
//!
//! See `DESIGN.md` for the file layout and where it comes from, the noise order, how each half is checked against
//! the reference implementation, and the draft story profile.

#[cfg(feature = "ggml")]
pub mod backend;
#[cfg(feature = "ggml")]
pub mod encoder;
#[cfg(feature = "ggml")]
pub mod engine;
#[cfg(feature = "ggml")]
pub mod generator;
pub mod layout;
#[cfg(all(feature = "litert", unix))]
pub mod litert;
#[cfg(all(feature = "litert", unix))]
pub mod litert_flow;
pub mod noise;
#[cfg(feature = "ggml")]
pub mod reference;
pub mod runtime;
pub mod solver;
pub mod tokenizer;
#[cfg(feature = "ggml")]
pub mod vae;
