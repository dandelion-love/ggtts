//! Whether dropping a LiteRT GPU codec decoder frees its GPU memory before the next one compiles (#847):
//! `litert_reload <codec.gguf> <decoder.tflite> <codes.json> [sequential|overlapped] [cycles] [pause_s]`.
//!
//! `sequential` loads, decodes, drops, then loads the next, as an engine reload does. `overlapped` loads the next
//! before dropping the last: the positive control, which should show two decoders' memory at once. Each step prints
//! one line (`step=... t_ms=...`) and pauses `pause_s` seconds so `dumpsys meminfo <pid>` can read the GL memory.
//! With `LITERT_RELOAD_FD=1` the decoder file is opened here and given as `/proc/self/fd/N`, as the Android app gives
//! its installed files, so LiteRT reads it from a mapped buffer rather than by path.
#![cfg_attr(not(unix), allow(unused_imports))]

use std::path::Path;
use std::time::{Duration, Instant};

use ggtts_qwen3_tts::codec::{CodecDecoder, Config};
use ggtts_qwen3_tts::fixtures::read_codes_json;
#[cfg(unix)]
use ggtts_qwen3_tts::litert::{Accel, LiteRtDecoder};

#[cfg(not(unix))]
fn main() {
    eprintln!("litert_reload runs on Android and Linux only");
}

#[cfg(unix)]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: litert_reload <codec.gguf> <decoder.tflite> <codes.json> [sequential|overlapped] [cycles] [pause_s]");
        std::process::exit(2);
    }
    let codec = Path::new(&args[1]);
    // Kept open for the whole run, so the descriptor path stays valid.
    let _held;
    let fd_path;
    let tflite = if std::env::var_os("LITERT_RELOAD_FD").is_some() {
        use std::os::fd::AsRawFd;
        let file = std::fs::File::open(&args[2]).unwrap();
        fd_path = std::path::PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
        _held = Some(file);
        fd_path.as_path()
    } else {
        _held = None;
        Path::new(&args[2])
    };
    println!("tflite={}", tflite.display());
    let (_, codes) = read_codes_json(&std::fs::read_to_string(&args[3]).unwrap()).unwrap();
    let overlapped = args.get(4).map(String::as_str) == Some("overlapped");
    let cycles: usize = args.get(5).map_or(3, |s| s.parse().unwrap());
    let pause = Duration::from_secs(args.get(6).map_or(6, |s| s.parse().unwrap()));
    let start = Instant::now();
    let say = |step: &str| {
        println!(
            "step={step} pid={} t_ms={}",
            std::process::id(),
            start.elapsed().as_millis()
        );
        std::thread::sleep(pause);
    };
    let load = || -> Box<dyn CodecDecoder> {
        let config = Config::of_file(codec).unwrap();
        Box::new(LiteRtDecoder::load(tflite, config, Accel::GpuFp16, 4, None).unwrap())
    };
    let decode = |d: &mut Box<dyn CodecDecoder>| {
        let pcm = d.decode(&codes).unwrap();
        assert!(!pcm.samples.is_empty());
    };
    say("start");
    let mut current = load();
    decode(&mut current);
    say("loaded-1");
    for n in 2..=cycles {
        if overlapped {
            let mut next = load();
            decode(&mut next);
            say(&format!("both-{n}"));
            drop(current);
            current = next;
        } else {
            drop(current);
            say(&format!("dropped-{}", n - 1));
            current = load();
            decode(&mut current);
        }
        say(&format!("loaded-{n}"));
    }
    drop(current);
    say("dropped-all");
}
