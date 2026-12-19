//! Print what a VoxCPM model file declares, or why it is refused: `voxcpm_inspect MODEL.gguf [MODEL.gguf ...]`.

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        eprintln!("usage: voxcpm_inspect MODEL.gguf [MODEL.gguf ...]");
        return ExitCode::from(2);
    }
    let mut refused = false;
    for path in &paths {
        match ggtts_voxcpm::layout::inspect(Path::new(path)) {
            Ok(layout) => {
                let c = &layout.config;
                println!("{path}");
                println!(
                    "  model: {} ({})",
                    layout.name.as_deref().unwrap_or("unnamed"),
                    c.version.name()
                );
                for (what, s) in [
                    ("base LM", &c.base_lm),
                    ("residual LM", &c.residual_lm),
                    ("local encoder", &c.encoder),
                    ("flow head", &c.flow),
                ] {
                    println!(
                        "  {what}: {} layers, hidden {}, {} heads of {} ({} key-value), feed-forward {}",
                        s.layers, s.hidden, s.heads, s.head_dim, s.kv_heads, s.ffn
                    );
                }
                println!(
                    "  latents: {} channels, {} frames a patch, {:.3} s of audio a patch at {} Hz",
                    c.feat_dim,
                    c.patch_size,
                    c.seconds_per_patch(),
                    c.out_sample_rate
                );
                println!(
                    "  guidance {}, vocabulary {}, length limit {}",
                    c.guidance, c.vocab, c.max_length
                );
                println!(
                    "  tensors: {} generator, {} VAE",
                    layout.generator_tensors(),
                    layout.vae_tensors()
                );
            }
            Err(refusal) => {
                refused = true;
                println!("{path}\n  refused: {refusal}");
            }
        }
    }
    match refused {
        true => ExitCode::FAILURE,
        false => ExitCode::SUCCESS,
    }
}
