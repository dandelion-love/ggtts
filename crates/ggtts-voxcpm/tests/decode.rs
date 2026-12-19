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

mod common;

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

/// The decoder worked out the slow way, straight from the weights as the file lays them out: every convolution a
/// loop over its taps, on a whole chunk with zeros before it. `cells[c][t]`.
mod plain {
    use ggtts_voxcpm::layout::{Config, DECODER_PREFIX};

    type Cells = Vec<Vec<f32>>;

    pub struct Weights<'a>(pub &'a dyn Fn(&str) -> Vec<f32>);

    impl Weights<'_> {
        fn get(&self, name: &str) -> Vec<f32> {
            (self.0)(&format!("{DECODER_PREFIX}{name}"))
        }
    }

    fn snake(x: &mut Cells, alpha: &[f32]) {
        for (row, a) in x.iter_mut().zip(alpha) {
            for v in row.iter_mut() {
                *v += (a * *v).sin().powi(2) / (a + 1e-9);
            }
        }
    }

    /// Seven taps `dilation` apart on each channel alone; `w[k + 7 * c]`.
    fn depthwise(x: &Cells, w: &[f32], bias: &[f32], dilation: usize) -> Cells {
        let reach = 6 * dilation;
        x.iter()
            .enumerate()
            .map(|(c, row)| {
                (0..row.len())
                    .map(|t| {
                        let taps = (0..7).filter(|k| t + k * dilation >= reach);
                        bias[c] + taps.map(|k| w[k + 7 * c] * row[t + k * dilation - reach]).sum::<f32>()
                    })
                    .collect()
            })
            .collect()
    }

    /// A matrix on each moment; `w[i + inputs * o]`.
    fn mix(x: &Cells, w: &[f32], bias: &[f32]) -> Cells {
        let inputs = x.len();
        (0..bias.len())
            .map(|o| {
                (0..x[0].len())
                    .map(|t| bias[o] + (0..inputs).map(|i| w[i + inputs * o] * x[i][t]).sum::<f32>())
                    .collect()
            })
            .collect()
    }

    /// A transposed convolution of stride `rate` and kernel twice that, cut to `rate` samples a frame;
    /// `w[k + 2 * rate * (o + outputs * i)]`.
    fn upsample(x: &Cells, w: &[f32], bias: &[f32], rate: usize) -> Cells {
        let (inputs, outputs, frames) = (x.len(), bias.len(), x[0].len());
        let mut y = vec![vec![0f32; (frames + 1) * rate]; outputs];
        for (i, row) in x.iter().enumerate() {
            for (o, out) in y.iter_mut().enumerate() {
                for (t, v) in row.iter().enumerate() {
                    for k in 0..2 * rate {
                        out[t * rate + k] += w[k + 2 * rate * (o + outputs * i)] * v;
                    }
                }
            }
        }
        let _ = inputs;
        y.into_iter()
            .zip(bias)
            .map(|(row, b)| row[..frames * rate].iter().map(|v| v + b).collect())
            .collect()
    }

    /// `latents[f * channels + c]` to samples.
    pub fn decode(config: &Config, w: &Weights, latents: &[f32]) -> Vec<f32> {
        let channels = config.vae_latent_dim as usize;
        let frames = latents.len() / channels;
        let mut x: Cells = (0..channels)
            .map(|c| (0..frames).map(|f| latents[f * channels + c]).collect())
            .collect();
        x = depthwise(&x, &w.get("model.0.weight"), &w.get("model.0.bias"), 1);
        x = mix(&x, &w.get("model.1.weight"), &w.get("model.1.bias"));
        let bucket = config.sr_bucket();
        for (i, rate) in config.decoder_rates.iter().enumerate() {
            let m = format!("model.{}.block", i + 2);
            if !config.sr_boundaries.is_empty() {
                let wide = x.len();
                let scale = w.get(&format!("sr_cond_model.{}.scale_embed.weight", i + 2));
                let offset = w.get(&format!("sr_cond_model.{}.bias_embed.weight", i + 2));
                for (c, row) in x.iter_mut().enumerate() {
                    for v in row.iter_mut() {
                        *v = *v * scale[c + wide * bucket] + offset[c + wide * bucket];
                    }
                }
            }
            snake(&mut x, &w.get(&format!("{m}.0.alpha")));
            x = upsample(
                &x,
                &w.get(&format!("{m}.1.weight")),
                &w.get(&format!("{m}.1.bias")),
                *rate as usize,
            );
            for (unit, dilation) in [1usize, 3, 9].into_iter().enumerate() {
                let u = format!("{m}.{}.block", unit + 2);
                let mut y = x.clone();
                snake(&mut y, &w.get(&format!("{u}.0.alpha")));
                y = depthwise(
                    &y,
                    &w.get(&format!("{u}.1.weight")),
                    &w.get(&format!("{u}.1.bias")),
                    dilation,
                );
                snake(&mut y, &w.get(&format!("{u}.2.alpha")));
                y = mix(&y, &w.get(&format!("{u}.3.weight")), &w.get(&format!("{u}.3.bias")));
                for (row, add) in x.iter_mut().zip(&y) {
                    row.iter_mut().zip(add).for_each(|(v, a)| *v += a);
                }
            }
        }
        let n = config.decoder_rates.len();
        snake(&mut x, &w.get(&format!("model.{}.alpha", n + 2)));
        let taps = w.get(&format!("model.{}.weight", n + 3));
        let bias = w.get(&format!("model.{}.bias", n + 3))[0];
        (0..x[0].len())
            .map(|t| {
                let mut sum = bias;
                for (c, row) in x.iter().enumerate() {
                    for k in (0..7).filter(|k| t + k >= 6) {
                        sum += taps[k + 7 * c] * row[t + k - 6];
                    }
                }
                sum.tanh()
            })
            .collect()
    }
}

fn tiny_file(version: ggtts_voxcpm::layout::Version) -> PathBuf {
    static FILES: std::sync::OnceLock<[PathBuf; 2]> = std::sync::OnceLock::new();
    let write = |v: ggtts_voxcpm::layout::Version| {
        let model = common::tiny(v);
        model.write_bytes(
            &format!("decode-{}.gguf", v.name()),
            &model.bytes_with(&common::scatter),
        )
    };
    let files = FILES.get_or_init(|| {
        [
            write(ggtts_voxcpm::layout::Version::One),
            write(ggtts_voxcpm::layout::Version::Two),
        ]
    });
    files[(version == ggtts_voxcpm::layout::Version::Two) as usize].clone()
}

/// Latent frames that depend only on their place: `frames` of `channels` values.
fn some_latents(frames: usize, channels: usize) -> Vec<f32> {
    (0..frames * channels)
        .map(|i| ((i * 37 % 101) as f32 / 50.0 - 1.0) * 1.5)
        .collect()
}

#[test]
fn a_tiny_decoder_gives_what_the_plain_arithmetic_gives_however_it_is_fed() {
    use ggtts_voxcpm::layout::Version;
    for version in [Version::One, Version::Two] {
        let file = tiny_file(version);
        let vae = Vae::load(&file, Backend::cpu(2).unwrap(), Some(version)).unwrap();
        let config = vae.config.clone();
        let shapes: BTreeMap<String, usize> = ggtts_voxcpm::layout::decoder_tensors(&config)
            .into_iter()
            .map(|(name, dims, _)| (name, dims.iter().product::<u64>() as usize))
            .collect();
        let weights = |name: &str| common::scatter(name, shapes[name]);
        // More frames than one block of a whole decode, and than the longest reach back (54 columns).
        let frames = 37;
        let latents = some_latents(frames, vae.latent_dim());
        let whole = vae.decode(&latents).unwrap();
        assert_eq!(whole.len(), frames * 20, "{}", version.name());
        assert_eq!(vae.samples_per_frame(), 20);
        let plain = plain::decode(&config, &plain::Weights(&weights), &latents);
        let worst = whole.iter().zip(&plain).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(
            worst < 1e-5,
            "{}: off the plain arithmetic by {worst:e}",
            version.name()
        );
        assert!(whole.iter().any(|s| s.abs() > 1e-3), "the tiny decoder is silent");
        for block in [1, 2, 5, frames] {
            let mut state = Vec::new();
            let mut streamed = Vec::new();
            for part in latents.chunks(block * vae.latent_dim()) {
                streamed.extend(vae.decode_block(part, &mut state).unwrap());
            }
            assert!(
                streamed.len() == whole.len() && streamed.iter().zip(&whole).all(|(a, b)| a.to_bits() == b.to_bits()),
                "{}: blocks of {block} frames differ from the whole decode",
                version.name()
            );
        }
        // A later frame changes no earlier sample: nothing looks ahead.
        let mut changed = latents.clone();
        let from = 20 * vae.latent_dim();
        changed[from..].iter_mut().for_each(|v| *v = -*v);
        let other = vae.decode(&changed).unwrap();
        assert!(whole[..20 * 20]
            .iter()
            .zip(&other)
            .all(|(a, b)| a.to_bits() == b.to_bits()));
        assert!(whole[20 * 20..].iter().zip(&other[20 * 20..]).any(|(a, b)| a != b));
    }
}

#[test]
fn a_tiny_decoder_refuses_what_is_not_its_own() {
    use ggtts_voxcpm::layout::Version;
    let file = tiny_file(Version::One);
    let err = Vae::load(&file, Backend::cpu(1).unwrap(), Some(Version::Two))
        .map(|_| ())
        .unwrap_err();
    assert!(err.contains("voxcpm2") && err.contains("a voxcpm model"), "{err}");
    let vae = Vae::load(&file, Backend::cpu(1).unwrap(), None).unwrap();
    // Not whole frames.
    let err = vae.decode_block(&[0.0; 4], &mut Vec::new()).unwrap_err();
    assert!(err.contains("frames of 3 values") && err.contains("4 values"), "{err}");
    // Another decoder's carried state.
    let err = vae.decode_block(&[0.0; 3], &mut vec![vec![0.0; 2]]).unwrap_err();
    assert!(err.contains("carried state"), "{err}");
    assert!(vae.decode(&[]).unwrap().is_empty());
    // A file that ends inside the decoder's last tensor.
    let bytes = std::fs::read(&file).unwrap();
    let cut = file.with_file_name("decode-cut.gguf");
    std::fs::write(&cut, &bytes[..bytes.len() - 30]).unwrap();
    let err = Vae::load(&cut, Backend::cpu(1).unwrap(), None).map(|_| ()).unwrap_err();
    assert!(err.contains("the file ends before"), "{err}");
}

/// A decoder that starts every block from nothing: the defect the load check has to catch.
struct Forgetful(Vae);

impl ggtts_voxcpm::runtime::BlockDecoder for Forgetful {
    fn decode_block(&mut self, latents: &[f32], _: &mut Vec<Vec<f32>>) -> Result<Vec<f32>, String> {
        self.0.decode_block(latents, &mut Vec::new())
    }
}

#[test]
fn the_load_check_passes_the_decoder_against_itself_and_refuses_one_that_forgets_its_state() {
    use ggtts_voxcpm::layout::Version;
    use ggtts_voxcpm::runtime::{check_decoder, DECODER_TOLERANCE};
    for version in [Version::One, Version::Two] {
        let file = tiny_file(version);
        let load = || Vae::load(&file, Backend::cpu(2).unwrap(), Some(version)).unwrap();
        let (mut reference, mut same) = (load(), load());
        let (channels, frames) = (reference.latent_dim(), reference.config.patch_size as usize);
        // The no-op: the same decoder twice is the same to the bit.
        assert_eq!(check_decoder(&mut same, &mut reference, channels, frames, 0.0), Ok(()));
        let err = check_decoder(
            &mut Forgetful(load()),
            &mut reference,
            channels,
            frames,
            DECODER_TOLERANCE,
        )
        .unwrap_err();
        assert!(err.starts_with("block 1: its answer is"), "{err}");
    }
}
