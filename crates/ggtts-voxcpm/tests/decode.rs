//! The decoder against the reference implementation, and against itself.
//!
//! `tools/dump_decode.py` decodes the first eight patches of two fixture texts a model with the upstream package's
//! VAE in 32-bit floats; the latents and the audio are in `fixtures/decode/`. With a float model file in
//! `GGTTS_VOXCPM_PARITY_MODEL`, this test decodes the same latents and holds:
//!
//! * the audio to the reference's: within [`AUDIO_TOLERANCE`] on a file whose decoder is stored in 32-bit floats,
//!   and within [`HALF_TOLERANCE`] on one that stores any of it in 16-bit floats, whose rounded weights are the
//!   difference;
//! * a decode in blocks of one frame, of one patch and of the whole chunk to the samples of [`Vae::decode`], bit
//!   for bit;
//! * the start of a chunk decoded from a fresh state to no click: the largest step in the first 5 ms, the step
//!   from silence to the first sample included, is at most [`CLICK_RATIO`] times the largest step after them.
//!
//! Without the model file it says so and passes. `GGTTS_VOXCPM_DECODE_DUMPS` reads dumps from another folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ggtts_voxcpm::backend::Backend;
use ggtts_voxcpm::vae::Vae;

/// How far a sample may sit from the reference's, on a decoder stored in 32-bit floats. Samples are in -1..1.
const AUDIO_TOLERANCE: f32 = 1e-4;
/// The same, on a decoder with weights stored in 16-bit floats.
const HALF_TOLERANCE: f32 = 5e-3;
/// The largest step in a chunk's first 5 ms may be at most this many times the largest step after them.
const CLICK_RATIO: f32 = 1.0;

struct Dump {
    meta: serde_json::Value,
    arrays: BTreeMap<String, Vec<f32>>,
}

fn load(json: &Path) -> Dump {
    let meta: serde_json::Value = serde_json::from_slice(&std::fs::read(json).unwrap()).unwrap();
    let raw = std::fs::read(json.with_extension("f32")).unwrap();
    let mut at = 0;
    let mut arrays = BTreeMap::new();
    for a in meta["arrays"].as_array().unwrap() {
        let n: usize = a["shape"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d.as_u64().unwrap() as usize)
            .product();
        let values = raw[at..at + n * 4]
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        arrays.insert(a["name"].as_str().unwrap().to_string(), values);
        at += n * 4;
    }
    assert_eq!(at, raw.len());
    Dump { meta, arrays }
}

/// Channel by channel to frame by frame.
fn by_frame(x: &[f32], channels: usize) -> Vec<f32> {
    let frames = x.len() / channels;
    (0..frames)
        .flat_map(|f| (0..channels).map(move |c| x[c * frames + f]))
        .collect()
}

#[test]
fn the_decoder_matches_the_reference_and_streams_to_the_same_samples() {
    let Ok(model) = std::env::var("GGTTS_VOXCPM_PARITY_MODEL") else {
        println!("skipped: set GGTTS_VOXCPM_PARITY_MODEL to a 32-bit float model file to run the decoder check");
        return;
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).max(1);
    let started = std::time::Instant::now();
    let vae = Vae::load(Path::new(&model), Backend::cpu(threads).unwrap(), None).unwrap();
    println!("decoder loaded in {:.2?}", started.elapsed());
    let dumps = std::env::var("GGTTS_VOXCPM_DECODE_DUMPS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("fixtures/decode")
                .join(vae.config.version.name())
        });
    let mut cases: Vec<PathBuf> = std::fs::read_dir(&dumps)
        .unwrap_or_else(|e| panic!("{}: {e}", dumps.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    cases.sort();
    assert!(!cases.is_empty(), "{} holds no dumps", dumps.display());
    let channels = vae.latent_dim();
    let layout = ggtts_voxcpm::layout::inspect(Path::new(&model)).unwrap();
    let halves = layout
        .tensors
        .iter()
        .filter(|(name, t)| name.starts_with(ggtts_voxcpm::layout::DECODER_PREFIX) && t.ggml_type == 1)
        .count();
    let tolerance = if halves == 0 { AUDIO_TOLERANCE } else { HALF_TOLERANCE };
    println!("{halves} decoder tensors are 16-bit floats: holding the audio to {tolerance:.0e}");
    let mut failures = Vec::new();
    for case in &cases {
        let d = load(case);
        let id = d.meta["id"].as_str().unwrap();
        assert_eq!(
            d.meta["architecture"].as_str().unwrap(),
            vae.config.version.name(),
            "{id}"
        );
        assert_eq!(
            d.meta["sample_rate"].as_u64().unwrap() as u32,
            vae.sample_rate(),
            "{id}"
        );
        let latents = by_frame(&d.arrays["latents"], channels);
        let reference = &d.arrays["audio"];
        let frames = latents.len() / channels;

        let started = std::time::Instant::now();
        let whole = vae.decode(&latents).unwrap();
        let took = started.elapsed();
        assert_eq!(whole.len(), reference.len(), "{id}: {frames} frames");
        assert_eq!(whole.len(), frames * vae.samples_per_frame());
        let worst = whole
            .iter()
            .zip(reference)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        let seconds = whole.len() as f64 / f64::from(vae.sample_rate());
        println!(
            "{id}: {frames} frames, {seconds:.2} s of audio decoded in {took:.2?} ({:.2} x its length); worst sample \
             difference {worst:.1e}",
            took.as_secs_f64() / seconds
        );
        if worst > tolerance {
            failures.push(format!("{id}: a sample is off by {worst:.3e}, past {tolerance:.0e}"));
        }

        // The same chunk in blocks of other sizes, state carried between them.
        for block in [1, 4, frames] {
            let mut state = Vec::new();
            let mut streamed = Vec::new();
            for part in latents.chunks(block * channels) {
                streamed.extend(vae.decode_block(part, &mut state).unwrap());
            }
            let differing = streamed
                .iter()
                .zip(&whole)
                .filter(|(a, b)| a.to_bits() != b.to_bits())
                .count();
            if streamed.len() != whole.len() || differing > 0 {
                let worst = streamed
                    .iter()
                    .zip(&whole)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0, f32::max);
                failures.push(format!(
                    "{id}: in blocks of {block} frames, {differing} of {} samples differ from the whole decode (by \
                     at most {worst:.1e})",
                    whole.len()
                ));
            }
        }

        // The start of a chunk: no step in its first 5 ms, the one from silence included, louder than the rest.
        let early = vae.sample_rate() as usize / 200;
        let steps: Vec<f32> = std::iter::once(whole[0].abs())
            .chain(whole.windows(2).map(|w| (w[1] - w[0]).abs()))
            .collect();
        let start = steps[..early].iter().copied().fold(0.0, f32::max);
        let rest = steps[early..].iter().copied().fold(0.0, f32::max);
        println!("  start: largest step in the first 5 ms {start:.1e}, after them {rest:.1e}");
        if start > CLICK_RATIO * rest {
            failures.push(format!(
                "{id}: the chunk starts with a step of {start:.2e}, past {CLICK_RATIO} x the largest later step \
                 {rest:.2e}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_decoder_of_the_other_version_is_refused_naming_both() {
    let Ok(model) = std::env::var("GGTTS_VOXCPM_PARITY_MODEL") else {
        return;
    };
    let layout = ggtts_voxcpm::layout::inspect(Path::new(&model)).unwrap();
    let other = match layout.config.version {
        ggtts_voxcpm::layout::Version::One => ggtts_voxcpm::layout::Version::Two,
        ggtts_voxcpm::layout::Version::Two => ggtts_voxcpm::layout::Version::One,
    };
    let err = Vae::load(Path::new(&model), Backend::cpu(1).unwrap(), Some(other))
        .map(|_| ())
        .unwrap_err();
    assert!(
        err.contains(layout.config.version.name()) && err.contains(other.name()),
        "{err}"
    );
}
