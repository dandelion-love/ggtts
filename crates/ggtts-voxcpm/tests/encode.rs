//! The encoder against the reference implementation, and against itself.
//!
//! `tools/dump_encode.py` encodes a short made-up signal with the upstream package's VAE in 32-bit floats; the
//! samples and the latent frames are in `fixtures/encode/`. With a float model file in
//! `GGTTS_VOXCPM_PARITY_MODEL`, this test encodes the same samples and holds the frames to the reference's: within
//! [`FRAME_TOLERANCE`] on a file whose encoder is stored in 32-bit floats, and within [`HALF_TOLERANCE`] on one
//! that stores any of it in 16-bit floats. A file that stores encoder weights quantised is not the reference's
//! arithmetic, so its frames are held only to [`QUANTISED_RATIO`] of the reference's size, which a weight read in
//! the wrong order would miss by far. Without the model file it says so and passes.
//! `GGTTS_VOXCPM_ENCODE_DUMPS` reads dumps from another folder.
//!
//! The tiny models need no file: their encoder is held to the plain arithmetic, however the clip is cut up.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ggtts_voxcpm::backend::Backend;
use ggtts_voxcpm::encoder::Encoder;
use ggtts_voxcpm::layout::{self, Version};

/// How far a latent value may sit from the reference's, on an encoder stored in 32-bit floats. Latent values are
/// of the order of 1.
const FRAME_TOLERANCE: f32 = 2e-4;
/// The same, on an encoder with weights stored in 16-bit floats.
const HALF_TOLERANCE: f32 = 2e-2;

/// On an encoder with quantised weights: the root-mean-square difference from the reference, over the reference's
/// root mean square.
const QUANTISED_RATIO: f32 = 0.15;

/// The encoder worked out the slow way, straight from the weights as the file lays them out: every convolution a
/// loop over its taps, on the whole clip with zeros before it. `cells[c][t]`.
mod plain {
    use ggtts_voxcpm::layout::{downsampling_reach, Config, ENCODER_PREFIX};

    type Cells = Vec<Vec<f32>>;

    pub struct Weights<'a>(pub &'a dyn Fn(&str) -> Vec<f32>);

    impl Weights<'_> {
        fn get(&self, name: &str) -> Vec<f32> {
            (self.0)(&format!("{ENCODER_PREFIX}{name}"))
        }
    }

    fn snake(x: &mut Cells, alpha: &[f32]) {
        for (row, a) in x.iter_mut().zip(alpha) {
            for v in row.iter_mut() {
                *v += (a * *v).sin().powi(2) / (a + 1e-9);
            }
        }
    }

    /// `kernel` taps `dilation` apart, `stride` columns a step, reading `reach` columns of zeros before the
    /// input; `w[k + kernel * (i + inputs * o)]`, or `w[k + kernel * c]` when each channel is convolved alone.
    #[allow(clippy::too_many_arguments)]
    fn conv(
        x: &Cells,
        w: &[f32],
        bias: &[f32],
        kernel: usize,
        dilation: usize,
        stride: usize,
        reach: usize,
        alone: bool,
    ) -> Cells {
        let (inputs, columns) = (x.len(), x[0].len());
        (0..bias.len())
            .map(|o| {
                (0..columns / stride)
                    .map(|j| {
                        let mut sum = bias[o];
                        for k in 0..kernel {
                            let at = j * stride + k * dilation;
                            if at < reach || at - reach >= columns {
                                continue;
                            }
                            sum += match alone {
                                true => w[k + kernel * o] * x[o][at - reach],
                                false => (0..inputs)
                                    .map(|i| w[k + kernel * (i + inputs * o)] * x[i][at - reach])
                                    .sum::<f32>(),
                            };
                        }
                        sum
                    })
                    .collect()
            })
            .collect()
    }

    /// Samples to `frames[f * channels + c]`.
    pub fn encode(config: &Config, w: &Weights, samples: &[f32]) -> Vec<f32> {
        let mut x: Cells = vec![samples.to_vec()];
        x = conv(&x, &w.get("block.0.weight"), &w.get("block.0.bias"), 7, 1, 1, 6, false);
        for (i, rate) in config.encoder_rates.iter().enumerate() {
            let m = format!("block.{}.block", i + 1);
            for (unit, dilation) in [1usize, 3, 9].into_iter().enumerate() {
                let u = format!("{m}.{unit}.block");
                let mut y = x.clone();
                snake(&mut y, &w.get(&format!("{u}.0.alpha")));
                y = conv(
                    &y,
                    &w.get(&format!("{u}.1.weight")),
                    &w.get(&format!("{u}.1.bias")),
                    7,
                    dilation,
                    1,
                    6 * dilation,
                    true,
                );
                snake(&mut y, &w.get(&format!("{u}.2.alpha")));
                y = conv(
                    &y,
                    &w.get(&format!("{u}.3.weight")),
                    &w.get(&format!("{u}.3.bias")),
                    1,
                    1,
                    1,
                    0,
                    false,
                );
                for (row, add) in x.iter_mut().zip(&y) {
                    row.iter_mut().zip(add).for_each(|(v, a)| *v += a);
                }
            }
            snake(&mut x, &w.get(&format!("{m}.3.alpha")));
            let stride = *rate as usize;
            x = conv(
                &x,
                &w.get(&format!("{m}.4.weight")),
                &w.get(&format!("{m}.4.bias")),
                2 * stride,
                1,
                stride,
                downsampling_reach(config.version, *rate) as usize,
                false,
            );
        }
        x = conv(&x, &w.get("fc_mu.weight"), &w.get("fc_mu.bias"), 3, 1, 1, 2, false);
        let frames = x[0].len();
        (0..frames).flat_map(|f| x.iter().map(move |row| row[f])).collect()
    }
}

fn tiny_file(version: Version) -> PathBuf {
    static FILES: std::sync::OnceLock<[PathBuf; 2]> = std::sync::OnceLock::new();
    let write = |v: Version| {
        let model = common::tiny(v);
        model.write_bytes(
            &format!("encode-{}.gguf", v.name()),
            &model.bytes_with(&common::scatter),
        )
    };
    let files = FILES.get_or_init(|| [write(Version::One), write(Version::Two)]);
    files[(version == Version::Two) as usize].clone()
}

/// Samples that depend only on their place.
fn some_samples(n: usize) -> Vec<f32> {
    (0..n).map(|i| ((i * 37 % 101) as f32 / 50.0 - 1.0) * 0.8).collect()
}

#[test]
fn a_tiny_encoder_gives_what_the_plain_arithmetic_gives_however_it_is_fed() {
    for version in [Version::One, Version::Two] {
        let file = tiny_file(version);
        let encoder = Encoder::load(&file, Backend::cpu(2).unwrap()).unwrap();
        let config = encoder.config.clone();
        // The two architectures pad an odd stride differently, and the tiny models' second stride is odd.
        assert_eq!(
            layout::downsampling_reach(version, 5),
            if version == Version::One { 6 } else { 5 }
        );
        assert_eq!(layout::downsampling_reach(version, 4), 4);
        let shapes: BTreeMap<String, usize> = layout::encoder_tensors(&config)
            .into_iter()
            .map(|(name, dims, _)| (name, dims.iter().product::<u64>() as usize))
            .collect();
        let weights = |name: &str| common::scatter(name, shapes[name]);
        assert_eq!(encoder.samples_per_frame(), 20);
        assert_eq!(encoder.sample_rate(), 16000);
        // More frames than one block of a whole encode, and more samples than the longest reach back.
        let frames = 37;
        let samples = some_samples(frames * 20);
        let whole = encoder.encode(&samples).unwrap();
        assert_eq!(whole.len(), frames * encoder.latent_dim(), "{}", version.name());
        let plain = plain::encode(&config, &plain::Weights(&weights), &samples);
        let worst = whole.iter().zip(&plain).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(
            worst < 1e-5,
            "{}: off the plain arithmetic by {worst:e}",
            version.name()
        );
        assert!(whole.iter().any(|s| s.abs() > 1e-3), "the tiny encoder gives nothing");
        for block in [1, 2, 5, frames] {
            let mut state = Vec::new();
            let mut streamed = Vec::new();
            for part in samples.chunks(block * 20) {
                streamed.extend(encoder.encode_block(part, &mut state).unwrap());
            }
            assert!(
                streamed.len() == whole.len() && streamed.iter().zip(&whole).all(|(a, b)| a.to_bits() == b.to_bits()),
                "{}: blocks of {block} frames differ from the whole encode",
                version.name()
            );
        }
        // A later sample changes no earlier frame: nothing looks ahead.
        let mut changed = samples.clone();
        changed[20 * 20..].iter_mut().for_each(|v| *v = -*v);
        let other = encoder.encode(&changed).unwrap();
        let cut = 20 * encoder.latent_dim();
        assert!(whole[..cut].iter().zip(&other).all(|(a, b)| a.to_bits() == b.to_bits()));
        assert!(whole[cut..].iter().zip(&other[cut..]).any(|(a, b)| a != b));
    }
}

#[test]
fn a_tiny_encoder_refuses_what_it_cannot_read() {
    let file = tiny_file(Version::Two);
    let encoder = Encoder::load(&file, Backend::cpu(1).unwrap()).unwrap();
    // Not whole frames.
    let err = encoder.encode_block(&[0.0; 21], &mut Vec::new()).unwrap_err();
    assert!(
        err.contains("20 samples for a latent frame") && err.contains("21 samples"),
        "{err}"
    );
    let mut bad = vec![0.0; 20];
    bad[7] = f32::NAN;
    let err = encoder.encode_block(&bad, &mut Vec::new()).unwrap_err();
    assert!(err.contains("not a number"), "{err}");
    // Another encoder's carried state.
    let err = encoder.encode_block(&[0.0; 20], &mut vec![vec![0.0; 2]]).unwrap_err();
    assert!(err.contains("carried state"), "{err}");
    assert!(encoder.encode(&[]).unwrap().is_empty());

    // A file that speaks and states no encoder.
    let mut model = common::tiny(Version::Two);
    model.drop_key("voxcpm_audio_vae_config_encoder_dim");
    model.drop_key("voxcpm_audio_vae_config_encoder_rates");
    model.tensors.retain(|(n, _, _)| !n.starts_with(layout::ENCODER_PREFIX));
    let silent = model.write_bytes("encode-none.gguf", &model.bytes_with(&common::scatter));
    let config = layout::inspect(&silent).unwrap().config;
    assert_eq!((config.encoder_dim, config.samples_per_frame_in()), (None, None));
    assert!(layout::encoder_tensors(&config).is_empty());
    let err = Encoder::load(&silent, Backend::cpu(1).unwrap())
        .map(|_| ())
        .unwrap_err();
    assert!(
        err.contains("no encoder to read a clip with") && err.contains("voxcpm_audio_vae_config_encoder_dim"),
        "{err}"
    );
    // A file that states one and lacks a tensor of it.
    let mut model = common::tiny(Version::Two);
    model.tensors.retain(|(n, _, _)| !n.ends_with("fc_mu.weight"));
    let partial = model.write_bytes("encode-partial.gguf", &model.bytes_with(&common::scatter));
    let err = Encoder::load(&partial, Backend::cpu(1).unwrap())
        .map(|_| ())
        .unwrap_err();
    assert!(err.contains("audio_vae.encoder.fc_mu.weight"), "{err}");
}

/// A convolution's weight may be stored with its taps and inputs as one dimension, which is how a quantised export
/// keeps it: the encoder reads both to the same frames.
#[test]
fn a_tiny_encoder_reads_a_weight_stored_flat() {
    let version = Version::One;
    let nested = Encoder::load(&tiny_file(version), Backend::cpu(1).unwrap()).unwrap();
    let mut model = common::tiny(version);
    let mut flattened = 0;
    for (name, dims, _) in model.tensors.iter_mut() {
        if name.starts_with(layout::ENCODER_PREFIX) && name.ends_with(".weight") && dims.len() == 3 && dims[1] > 1 {
            *dims = vec![dims[0] * dims[1], dims[2]];
            flattened += 1;
        }
    }
    assert!(flattened >= 3, "{flattened}");
    let file = model.write_bytes("encode-flat.gguf", &model.bytes_with(&common::scatter));
    let flat = Encoder::load(&file, Backend::cpu(1).unwrap()).unwrap();
    let samples = some_samples(6 * 20);
    assert_eq!(nested.encode(&samples).unwrap(), flat.encode(&samples).unwrap());
}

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

#[test]
fn the_encoder_matches_the_reference() {
    let Ok(model) = std::env::var("GGTTS_VOXCPM_PARITY_MODEL") else {
        println!("skipped: set GGTTS_VOXCPM_PARITY_MODEL to a 32-bit float model file to run the encoder check");
        return;
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).max(1);
    let started = std::time::Instant::now();
    let encoder = Encoder::load(Path::new(&model), Backend::cpu(threads).unwrap()).unwrap();
    println!("encoder loaded in {:.2?}", started.elapsed());
    let arch = encoder.config.version.name();
    let dumps = std::env::var("GGTTS_VOXCPM_ENCODE_DUMPS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/encode").join(arch));
    let layout = layout::inspect(Path::new(&model)).unwrap();
    let stored = |ty: &dyn Fn(u32) -> bool| {
        layout
            .tensors
            .values()
            .any(|t| t.name.starts_with(layout::ENCODER_PREFIX) && ty(t.ggml_type))
    };
    let quantised = stored(&|ty| ty > 1);
    let tolerance = if stored(&|ty| ty == 1) {
        HALF_TOLERANCE
    } else {
        FRAME_TOLERANCE
    };
    let mut cases = 0;
    for entry in std::fs::read_dir(&dumps).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let d = load(&path);
        assert_eq!(d.meta["architecture"].as_str(), Some(arch), "{}", path.display());
        assert_eq!(d.meta["sample_rate"].as_u64(), Some(u64::from(encoder.sample_rate())));
        let samples = &d.arrays["samples"];
        // The reference's frames are channel by channel.
        let reference = &d.arrays["frames"];
        let channels = encoder.latent_dim();
        let frames = reference.len() / channels;
        let started = std::time::Instant::now();
        let ours = encoder.encode(samples).unwrap();
        let took = started.elapsed();
        assert_eq!(ours.len(), reference.len(), "{}", path.display());
        let (mut worst, mut off, mut size) = (0f32, 0f64, 0f64);
        for f in 0..frames {
            for c in 0..channels {
                let (a, b) = (ours[f * channels + c], reference[c * frames + f]);
                worst = worst.max((a - b).abs());
                off += f64::from(a - b).powi(2);
                size += f64::from(b).powi(2);
            }
        }
        let ratio = (off / size).sqrt() as f32;
        let peak = reference.iter().fold(0f32, |m, v| m.max(v.abs()));
        println!(
            "{}: {} samples to {frames} frames in {took:.2?}, worst difference {worst:.2e} (largest value {peak:.2}), \
             {ratio:.2e} of the reference's size",
            d.meta["id"].as_str().unwrap_or("?"),
            samples.len()
        );
        match quantised {
            true => assert!(
                ratio <= QUANTISED_RATIO,
                "{}: {ratio} of the reference's size",
                path.display()
            ),
            false => assert!(worst <= tolerance, "{}: {worst:e} from the reference", path.display()),
        }
        // In blocks of one frame, the same frames bit for bit.
        let mut state = Vec::new();
        let mut streamed = Vec::new();
        for part in samples.chunks(encoder.samples_per_frame()) {
            streamed.extend(encoder.encode_block(part, &mut state).unwrap());
        }
        assert!(streamed.iter().zip(&ours).all(|(a, b)| a.to_bits() == b.to_bits()));
        cases += 1;
    }
    assert!(cases > 0, "no dumps in {}", dumps.display());
}
