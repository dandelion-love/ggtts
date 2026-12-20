//! VoxCPM2's audio decoder on LiteRT (#1232), held to the CPU decoder.
//!
//! Opt-in: it needs LiteRT's runtime library on the loader's path (on a desktop, the `ai-edge-litert` 2.4.1 wheel's
//! `libLiteRt.so`, through `LD_LIBRARY_PATH`) and files this repository does not carry:
//!
//! * `GGTTS_VOXCPM_LITERT_FILE`: the decoder's export (`scripts/litert/voxcpm_vae_export.py`).
//! * `GGTTS_VOXCPM_LITERT_LINES`: a directory of lines as `scripts/litert/voxcpm_vae_parity.py` reads them: for each
//!   `<id>`, `<id>.latents.f32` (frame by frame) and `<id>.ref4.f32`, the CPU decoder's audio of it in blocks of 4.
//! * `GGTTS_VOXCPM_DECODER_MODEL`: a VoxCPM2 model file whose decoder the load check holds the export to.
//!
//! Each test skips, saying so, when what it needs is not set.
#![cfg(unix)]

use std::path::{Path, PathBuf};

use ggtts_litert::Accel;
use ggtts_voxcpm::backend::Backend;
use ggtts_voxcpm::litert::LiteRtVae;
use ggtts_voxcpm::runtime::{self, BlockDecoder};
use ggtts_voxcpm::vae::Vae;

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

fn floats(path: &Path) -> Vec<f32> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

fn worst(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

/// Decode `latents` in blocks of `block` frames, carrying the state, as the engine's carried decode does.
fn by_blocks(dec: &mut dyn BlockDecoder, latents: &[f32], channels: usize, block: usize) -> Vec<f32> {
    let mut state = Vec::new();
    let mut audio = Vec::new();
    for b in latents.chunks(block * channels) {
        audio.extend(dec.decode_block(b, &mut state).unwrap());
    }
    audio
}

#[test]
fn the_litert_decoder_matches_the_cpu_decoder_on_every_line() {
    let (Some(file), Some(lines)) = (var("GGTTS_VOXCPM_LITERT_FILE"), var("GGTTS_VOXCPM_LITERT_LINES")) else {
        println!("skipped: set GGTTS_VOXCPM_LITERT_FILE and GGTTS_VOXCPM_LITERT_LINES to run");
        return;
    };
    let mut dec = LiteRtVae::load(&file, Accel::Cpu, 4).unwrap();
    let channels = dec.latent_dim();
    println!(
        "block sizes {:?}, {channels} channels, {} samples a frame",
        dec.block_sizes(),
        dec.samples_per_frame()
    );
    let mut ids: Vec<String> = std::fs::read_dir(&lines)
        .unwrap()
        .filter_map(|e| {
            e.unwrap()
                .file_name()
                .to_str()?
                .strip_suffix(".latents.f32")
                .map(str::to_string)
        })
        .collect();
    ids.sort();
    assert!(!ids.is_empty(), "{} holds no lines", lines.display());
    let mut failures = Vec::new();
    let mut overall = 0f32;
    for id in &ids {
        let latents = floats(&lines.join(format!("{id}.latents.f32")));
        let reference = floats(&lines.join(format!("{id}.ref4.f32")));
        let frames = latents.len() / channels;
        // As the engine streams, a patch (4 frames) at a time; and the whole line at once, in the file's largest
        // blocks with a padded tail.
        let streamed = by_blocks(&mut dec, &latents, channels, 4);
        let mut state = Vec::new();
        let whole = dec.decode_block(&latents, &mut state).unwrap();
        for (how, audio) in [("by patch", &streamed), ("whole", &whole)] {
            if audio.len() != reference.len() {
                failures.push(format!(
                    "{id} {how}: {} samples, the CPU decoder {}",
                    audio.len(),
                    reference.len()
                ));
                continue;
            }
            let w = worst(audio, &reference);
            overall = overall.max(w);
            if runtime::within(audio, &reference, runtime::DECODER_TOLERANCE).is_err() {
                failures.push(format!("{id} {how}: {w:.3e} from the CPU decoder"));
            }
        }
        println!(
            "{id}: {frames} frames, worst {:.3e} by patch, {:.3e} whole",
            worst(&streamed, &reference),
            worst(&whole, &reference)
        );
    }
    println!(
        "{} lines, worst {overall:.3e}, {:.0e} allowed",
        ids.len(),
        runtime::DECODER_TOLERANCE
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The planted fault: a decoder that drops its state at every block. The comparison above must see it, or a pass
/// there says nothing about the state being carried.
#[test]
fn a_decoder_that_forgets_its_state_is_caught() {
    let (Some(file), Some(lines)) = (var("GGTTS_VOXCPM_LITERT_FILE"), var("GGTTS_VOXCPM_LITERT_LINES")) else {
        return;
    };
    let mut dec = LiteRtVae::load(&file, Accel::Cpu, 4).unwrap();
    let channels = dec.latent_dim();
    let id = std::fs::read_dir(&lines)
        .unwrap()
        .filter_map(|e| {
            e.unwrap()
                .file_name()
                .to_str()?
                .strip_suffix(".latents.f32")
                .map(str::to_string)
        })
        .min()
        .unwrap();
    let latents = floats(&lines.join(format!("{id}.latents.f32")));
    let reference = floats(&lines.join(format!("{id}.ref4.f32")));
    let mut audio = Vec::new();
    for b in latents.chunks(4 * channels) {
        audio.extend(dec.decode_block(b, &mut Vec::new()).unwrap());
    }
    let w = worst(&audio, &reference);
    println!("{id}: forgetting the state puts it {w:.3e} from the CPU decoder");
    assert!(
        runtime::within(&audio, &reference, runtime::DECODER_TOLERANCE).is_err(),
        "{w:.3e}"
    );
}

#[test]
fn the_load_check_passes_the_export_and_fails_a_planted_offset() {
    let (Some(file), Some(model)) = (var("GGTTS_VOXCPM_LITERT_FILE"), var("GGTTS_VOXCPM_DECODER_MODEL")) else {
        println!("skipped: set GGTTS_VOXCPM_LITERT_FILE and GGTTS_VOXCPM_DECODER_MODEL to run");
        return;
    };
    let mut cpu = Vae::load(&model, Backend::cpu(4).unwrap(), None).unwrap();
    let mut dec = LiteRtVae::load(&file, Accel::Cpu, 4).unwrap();
    let (channels, patch) = (cpu.latent_dim(), cpu.config.patch_size as usize);
    runtime::check_decoder(&mut dec, &mut cpu, channels, patch, runtime::DECODER_TOLERANCE).unwrap();

    struct Off<'a>(&'a mut LiteRtVae);
    impl BlockDecoder for Off<'_> {
        fn decode_block(&mut self, latents: &[f32], state: &mut Vec<Vec<f32>>) -> Result<Vec<f32>, String> {
            Ok(self.0.decode_block(latents, state)?.iter().map(|v| v + 0.05).collect())
        }
    }
    let mut cpu = Vae::load(&model, Backend::cpu(4).unwrap(), None).unwrap();
    let err = runtime::check_decoder(
        &mut Off(&mut dec),
        &mut cpu,
        channels,
        patch,
        runtime::DECODER_TOLERANCE,
    )
    .unwrap_err();
    assert!(err.contains("block 0"), "{err}");
}

#[test]
fn a_block_after_a_padded_last_block_is_refused() {
    let Some(file) = var("GGTTS_VOXCPM_LITERT_FILE") else {
        return;
    };
    let mut dec = LiteRtVae::load(&file, Accel::Cpu, 2).unwrap();
    let c = dec.latent_dim();
    let mut state = Vec::new();
    // Three frames: no sum of 4 and 16, so one padded block of 4, cut to three frames' audio.
    let audio = dec.decode_block(&vec![0.1; 3 * c], &mut state).unwrap();
    assert_eq!(audio.len(), 3 * dec.samples_per_frame());
    let err = dec.decode_block(&vec![0.1; 4 * c], &mut state).unwrap_err();
    assert!(err.contains("padded"), "{err}");
}

/// A load with a weight cache folder writes its packed weights there and decodes the same samples as a load without
/// one; a second load maps that file. Each load's time is printed.
#[test]
fn a_cached_load_writes_its_weights_once_and_decodes_the_same() {
    let Some(file) = var("GGTTS_VOXCPM_LITERT_FILE") else {
        println!("skipped: set GGTTS_VOXCPM_LITERT_FILE to run");
        return;
    };
    let dir = std::env::temp_dir().join(format!("ggtts-voxcpm-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let timed = |cache: Option<&Path>| {
        let start = std::time::Instant::now();
        let dec = LiteRtVae::load_with(ggtts_litert::LIBRARY, &file, Accel::Cpu, 4, cache).unwrap();
        (dec, start.elapsed())
    };
    let (mut plain, t_plain) = timed(None);
    let (mut first, t_first) = timed(Some(&dir));
    let written: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
    assert_eq!(written.len(), 1, "one cache file: {written:?}");
    let bytes = std::fs::metadata(&written[0]).unwrap().len();
    let (mut second, t_second) = timed(Some(&dir));
    println!(
        "load without a cache {t_plain:?}, first with one {t_first:?} (writes {bytes} bytes), second {t_second:?}"
    );
    let c = plain.latent_dim();
    let latents: Vec<f32> = (0..20 * c).map(|i| (i as f32 * 0.37).sin() * 0.5).collect();
    let want = by_blocks(&mut plain, &latents, c, 4);
    assert_eq!(
        by_blocks(&mut first, &latents, c, 4),
        want,
        "the first cached load decodes the same"
    );
    assert_eq!(
        by_blocks(&mut second, &latents, c, 4),
        want,
        "the second cached load decodes the same"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A decoder dropped on a thread that then exits leaves LiteRT's runtime mapped, and the thread ends cleanly. The
/// destructors LiteRT's GPU accelerator registers run as the thread ends; with it unmapped they crashed on Android (#823).
#[test]
fn a_decoder_dropped_on_a_thread_that_then_exits_leaves_the_runtime_mapped() {
    let Some(file) = var("GGTTS_VOXCPM_LITERT_FILE") else {
        println!("skipped: set GGTTS_VOXCPM_LITERT_FILE to run");
        return;
    };
    std::thread::spawn(move || {
        let mut dec = LiteRtVae::load(&file, Accel::Cpu, 2).unwrap();
        let c = dec.latent_dim();
        dec.decode_block(&vec![0.1; 4 * c], &mut Vec::new()).unwrap();
    })
    .join()
    .expect("the thread ends cleanly");
    assert!(
        ggtts_litert::is_loaded(ggtts_litert::LIBRARY),
        "the runtime stays mapped after its last model drops"
    );
    println!(
        "GPU accelerator mapped after the drop: {}",
        ggtts_litert::is_loaded(ggtts_litert::GPU_ACCELERATOR)
    );
}

#[test]
fn a_missing_runtime_library_is_an_error_naming_the_option_and_the_library() {
    // Any file that exists: the library is opened before the file is read.
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let err = LiteRtVae::load_from("libLiteRt-not-here.so", &file, Accel::Cpu, 1)
        .map(|_| ())
        .unwrap_err();
    assert!(
        err.contains("load.codec_runtime litert-cpu") && err.contains("libLiteRt-not-here.so"),
        "{err}"
    );
}

#[test]
fn a_missing_export_is_an_error_naming_the_option() {
    let err = LiteRtVae::load(Path::new("/nonexistent/voxcpm2_vae.tflite"), Accel::Gpu, 1)
        .map(|_| ())
        .unwrap_err();
    assert!(
        err.contains("load.codec_runtime litert-gpu") && err.contains("load.codec_litert"),
        "{err}"
    );
}
