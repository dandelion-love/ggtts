//! The VoxCPM engine family: VoxCPM 1.5 and VoxCPM2, tokenizer-free speech models that generate continuous latent
//! patches with a language model and a flow head, and decode them with a VAE.
//!
//! This crate so far holds the first step of a load, which needs no compute backend:
//!
//! * [`layout`]: reads a model GGUF's header, takes every size from its metadata, and checks that the file is a
//!   VoxCPM model of a version the engine knows and holds each generator tensor at the shape those sizes give. A
//!   file that fails is refused with what is wrong.
//!
//! See `DESIGN.md` for the file layout, where it comes from, and what is not built yet.

pub mod layout;
pub mod tokenizer;
