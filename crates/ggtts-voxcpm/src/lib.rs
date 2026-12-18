//! The VoxCPM engine family: VoxCPM 1.5 and VoxCPM2, tokenizer-free speech models that generate continuous latent
//! patches with a language model and a flow head, and decode them with a VAE.
//!
//! * [`layout`]: reads a model GGUF's header, takes every size from its metadata, and checks that the file is a
//!   VoxCPM model of a version the engine knows and holds each generator tensor at the shape those sizes give. A
//!   file that fails is refused with what is wrong. It needs no compute backend.
//! * [`tokenizer`]: the text to the tokens the model reads, from the vocabulary in the model file.
//! * [`noise`]: the noise each patch's flow starts from, drawn from the seed in a documented order, or injected.
//! * [`solver`]: the flow's time schedule, its time embedding and the guidance rule: arithmetic, no backend.
//! * [`generator`] (with the `ggml` feature): the language models, local encoder and flow head on ggml. Text
//!   tokens in, latent patches out, with a stop decision, a length cap, cancellation and component timings.
//!
//! The decoder (the VAE) is not built yet, so nothing here makes audio. See `DESIGN.md` for the file layout and
//! where it comes from, the noise order, and how the generator is checked against the reference implementation.

#[cfg(feature = "ggml")]
pub mod backend;
#[cfg(feature = "ggml")]
pub mod generator;
pub mod layout;
pub mod noise;
pub mod solver;
pub mod tokenizer;
#[cfg(feature = "ggml")]
pub mod vae;
