//! Print the ids VoxCPM reads each line of a text file as: `voxcpm_tokens MODEL.gguf TEXTS.txt`, one JSON array a
//! line. Used to compare the tokenizer with the reference implementation's.

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [model, texts] = args.as_slice() else {
        eprintln!("usage: voxcpm_tokens MODEL.gguf TEXTS.txt");
        return ExitCode::from(2);
    };
    let header = match ggtts_core::gguf_meta::header(Path::new(model)) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("{model}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let tokenizer = match ggtts_voxcpm::tokenizer::Tokenizer::from_header(&header) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{model}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let text = match std::fs::read_to_string(texts) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{texts}: {e}");
            return ExitCode::FAILURE;
        }
    };
    for line in text.lines() {
        let ids: Vec<String> = tokenizer.encode(line).iter().map(u32::to_string).collect();
        println!("[{}]", ids.join(", "));
    }
    ExitCode::SUCCESS
}
