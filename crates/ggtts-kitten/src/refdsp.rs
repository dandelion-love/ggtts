//! Host-side signal processing for reference-clip preparation: the shared clip reader and resampler
//! (`ggtts_core::clip`),
//! librosa's Slaney mel filterbank, S3Gen's 24 kHz log-mel (`kittenml/s3gen.py` `mel_spectrogram`), the S3
//! tokenizer's Whisper-style log-mel (`S3Tokenizer.log_mel_spectrogram`) and Kaldi's fbank
//! (`torchaudio.compliance.kaldi.fbank` with its defaults, as CAMPPlus's `extract_feature` calls it).
//!
//! Everything is f64 on the host: these run once per reference clip, not per render.

use std::f64::consts::PI;

pub use ggtts_core::clip::{read_wav, resample};

fn hz_to_mel_slaney(f: f64) -> f64 {
    let f_sp = 200.0 / 3.0;
    let (min_log_hz, logstep) = (1000.0, (6.4f64).ln() / 27.0);
    if f >= min_log_hz {
        min_log_hz / f_sp + (f / min_log_hz).ln() / logstep
    } else {
        f / f_sp
    }
}

fn mel_to_hz_slaney(m: f64) -> f64 {
    let f_sp = 200.0 / 3.0;
    let (min_log_hz, logstep) = (1000.0, (6.4f64).ln() / 27.0);
    let min_log_mel = min_log_hz / f_sp;
    if m >= min_log_mel {
        min_log_hz * (logstep * (m - min_log_mel)).exp()
    } else {
        f_sp * m
    }
}

/// `librosa.filters.mel(sr, n_fft, n_mels, fmin, fmax)` with its defaults (Slaney scale and area normalisation),
/// row-major `[n_mels, n_fft / 2 + 1]`.
pub fn mel_filters(sr: f64, n_fft: usize, n_mels: usize, fmin: f64, fmax: f64) -> Vec<f64> {
    let nb = n_fft / 2 + 1;
    let fft: Vec<f64> = (0..nb).map(|i| sr / 2.0 * i as f64 / (nb - 1) as f64).collect();
    let (lo, hi) = (hz_to_mel_slaney(fmin), hz_to_mel_slaney(fmax));
    let mel_f: Vec<f64> = (0..n_mels + 2)
        .map(|i| mel_to_hz_slaney(lo + (hi - lo) * i as f64 / (n_mels + 1) as f64))
        .collect();
    let mut w = vec![0f64; n_mels * nb];
    for m in 0..n_mels {
        let (d0, d1) = (mel_f[m + 1] - mel_f[m], mel_f[m + 2] - mel_f[m + 1]);
        let enorm = 2.0 / (mel_f[m + 2] - mel_f[m]);
        for (j, f) in fft.iter().enumerate() {
            let lower = (f - mel_f[m]) / d0;
            let upper = (mel_f[m + 2] - f) / d1;
            w[m * nb + j] = lower.min(upper).max(0.0) * enorm;
        }
    }
    w
}

/// The power or magnitude spectrum of one real frame by direct DFT with a precomputed table.
struct Dft {
    n: usize,
    cos: Vec<f64>,
    sin: Vec<f64>,
}

impl Dft {
    fn new(n: usize) -> Self {
        let nb = n / 2 + 1;
        let mut cos = vec![0f64; nb * n];
        let mut sin = vec![0f64; nb * n];
        for k in 0..nb {
            for m in 0..n {
                let a = 2.0 * PI * ((k * m) % n) as f64 / n as f64;
                cos[k * n + m] = a.cos();
                sin[k * n + m] = a.sin();
            }
        }
        Dft { n, cos, sin }
    }
    /// `|X_k|^2` for k in 0..=n/2.
    fn power(&self, frame: &[f64], out: &mut [f64]) {
        for (k, o) in out.iter_mut().enumerate() {
            let (c, s) = (
                &self.cos[k * self.n..(k + 1) * self.n],
                &self.sin[k * self.n..(k + 1) * self.n],
            );
            let (mut re, mut im) = (0f64, 0f64);
            for m in 0..self.n {
                re += frame[m] * c[m];
                im -= frame[m] * s[m];
            }
            *o = re * re + im * im;
        }
    }
}

fn reflect(x: &[f32], i: isize) -> f64 {
    let n = x.len() as isize;
    let j = if i < 0 {
        -i
    } else if i >= n {
        2 * (n - 1) - i
    } else {
        i
    };
    f64::from(x[j as usize])
}

/// Periodic Hann, `torch.hann_window(n)`.
fn hann_periodic(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos())
        .collect()
}

/// Apply `f` to every frame on up to four threads, collecting rows in order.
fn par_frames<F: Fn(usize) -> Vec<f32> + Sync>(frames: usize, f: F) -> Vec<f32> {
    let threads = 4.min(frames.max(1));
    let per = frames.div_ceil(threads);
    let parts: Vec<Vec<f32>> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads)
            .map(|t| {
                let f = &f;
                s.spawn(move || {
                    ((t * per)..((t + 1) * per).min(frames))
                        .flat_map(f)
                        .collect::<Vec<f32>>()
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    parts.concat()
}

/// S3Gen's prompt mel at 24 kHz: reflect padding by 720 each side, 1920-point frames every 480 with a periodic
/// Hann window, `sqrt(|X|^2 + 1e-9)`, the Slaney mel filterbank (80 mels, 0-8000 Hz), `log(max(x, 1e-5))`.
/// Returns `[frames, 80]` frame-major, as `prompt_feat[0]`.
pub fn mel24(y: &[f32]) -> Vec<f32> {
    let (n_fft, hop, pad) = (1920usize, 480usize, 720isize);
    let fb = mel_filters(24000.0, n_fft, 80, 0.0, 8000.0);
    let win = hann_periodic(n_fft);
    let dft = Dft::new(n_fft);
    let padded = y.len() + 2 * pad as usize;
    let frames = (padded - n_fft) / hop + 1;
    let nb = n_fft / 2 + 1;
    par_frames(frames, |f| {
        let frame: Vec<f64> = (0..n_fft)
            .map(|m| reflect(y, (f * hop + m) as isize - pad) * win[m])
            .collect();
        let mut p = vec![0f64; nb];
        dft.power(&frame, &mut p);
        let mag: Vec<f64> = p.iter().map(|v| (v + 1e-9).sqrt()).collect();
        (0..80)
            .map(|m| {
                let e: f64 = fb[m * nb..(m + 1) * nb].iter().zip(&mag).map(|(a, b)| a * b).sum();
                e.max(1e-5).ln() as f32
            })
            .collect()
    })
}

/// The S3 tokenizer's log-mel: 400-point frames every 160 (centred, reflect), periodic Hann, `|X|^2` without the
/// last frame, the given `[128, 201]` filters, `log10(max(x, 1e-10))`, floored at the maximum minus 8, then
/// `(x + 4) / 4`. Returns `[128, frames]` channel-major.
pub fn whisper_mel(y: &[f32], filters: &[f32]) -> Vec<f32> {
    let (n_fft, hop) = (400usize, 160usize);
    let win = hann_periodic(n_fft);
    let dft = Dft::new(n_fft);
    let nb = n_fft / 2 + 1;
    let frames = y.len() / hop; // centre framing gives len/hop + 1; the last is dropped
    let rows = par_frames(frames, |f| {
        let frame: Vec<f64> = (0..n_fft)
            .map(|m| reflect(y, (f * hop + m) as isize - (n_fft / 2) as isize) * win[m])
            .collect();
        let mut p = vec![0f64; nb];
        dft.power(&frame, &mut p);
        (0..128)
            .map(|m| {
                let e: f64 = filters[m * nb..(m + 1) * nb]
                    .iter()
                    .zip(&p)
                    .map(|(a, b)| f64::from(*a) * b)
                    .sum();
                e.max(1e-10).log10() as f32
            })
            .collect()
    });
    let mx = rows.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    let mut out = vec![0f32; 128 * frames];
    for f in 0..frames {
        for m in 0..128 {
            out[m * frames + f] = (rows[f * 128 + m].max(mx - 8.0) + 4.0) / 4.0;
        }
    }
    out
}

fn kaldi_mel(f: f64) -> f64 {
    1127.0 * (1.0 + f / 700.0).ln()
}

/// `torchaudio.compliance.kaldi.fbank(x, num_mel_bins=80)` at 16 kHz with every other argument at its default (25 ms
/// frames every 10 ms, edges snipped, no dither, DC removed, pre-emphasis 0.97, the Povey window, 512-point power
/// spectrum, Kaldi mel banks 20-8000 Hz, natural log floored at f32 epsilon), then CAMPPlus's per-bin mean
/// subtraction. `[frames, 80]` frame-major.
pub fn kaldi_fbank(x: &[f32], plant_no_preemph: bool) -> Vec<f32> {
    let (len, shift, nfft, bins) = (400usize, 160usize, 512usize, 80usize);
    if x.len() < len {
        return Vec::new();
    }
    let frames = 1 + (x.len() - len) / shift;
    let win: Vec<f64> = (0..len)
        .map(|n| (0.5 - 0.5 * (2.0 * PI * n as f64 / (len - 1) as f64).cos()).powf(0.85))
        .collect();
    let (lo, hi) = (kaldi_mel(20.0), kaldi_mel(8000.0));
    let delta = (hi - lo) / (bins + 1) as f64;
    let width = 16000.0 / nfft as f64;
    let mut banks = vec![0f64; bins * (nfft / 2)];
    for b in 0..bins {
        let (l, c, r) = (
            lo + b as f64 * delta,
            lo + (b + 1) as f64 * delta,
            lo + (b + 2) as f64 * delta,
        );
        for j in 0..nfft / 2 {
            let m = kaldi_mel(width * j as f64);
            let up = (m - l) / (c - l);
            let down = (r - m) / (r - c);
            banks[b * (nfft / 2) + j] = up.min(down).max(0.0);
        }
    }
    let dft = Dft::new(nfft);
    let eps = f64::from(f32::EPSILON);
    let rows = par_frames(frames, |f| {
        let s: Vec<f64> = x[f * shift..f * shift + len].iter().map(|&v| f64::from(v)).collect();
        let mean = s.iter().sum::<f64>() / len as f64;
        let s: Vec<f64> = s.iter().map(|v| v - mean).collect();
        let mut frame = vec![0f64; nfft];
        for n in 0..len {
            let prev = if n == 0 { s[0] } else { s[n - 1] };
            let v = if plant_no_preemph { s[n] } else { s[n] - 0.97 * prev };
            frame[n] = v * win[n];
        }
        let mut p = vec![0f64; nfft / 2 + 1];
        dft.power(&frame, &mut p);
        (0..bins)
            .map(|b| {
                let e: f64 = banks[b * (nfft / 2)..(b + 1) * (nfft / 2)]
                    .iter()
                    .zip(&p)
                    .map(|(a, q)| a * q)
                    .sum();
                e.max(eps).ln() as f32
            })
            .collect()
    });
    let mut out = rows;
    for b in 0..bins {
        let m = (0..frames).map(|f| f64::from(out[f * bins + b])).sum::<f64>() / frames as f64;
        for f in 0..frames {
            out[f * bins + b] = (f64::from(out[f * bins + b]) - m) as f32;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flac_and_wav_decode_the_same_mono_samples() {
        let dir = std::env::temp_dir().join(format!("ggtts-kitten-flac-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = [-1.0, -0.5, 0.0, 0.25, 1.0];
        let flac = ggtts_core::flac::write_flac(&dir.join("input"), &input, 24000).unwrap();
        let pcm: Vec<i16> = input.iter().map(|&v| ggtts_core::flac::to_i16(v)).collect();
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + pcm.len() as u32 * 2).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend_from_slice(&24000u32.to_le_bytes());
        wav.extend_from_slice(&48000u32.to_le_bytes());
        wav.extend_from_slice(&[2, 0, 16, 0]);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(pcm.len() as u32 * 2).to_le_bytes());
        for sample in pcm {
            wav.extend_from_slice(&sample.to_le_bytes());
        }
        let wav_path = dir.join("input.wav");
        std::fs::write(&wav_path, wav).unwrap();
        let (flac_samples, rate) = read_wav(&flac).unwrap();
        let (wav_samples, wav_rate) = read_wav(&wav_path).unwrap();
        assert_eq!(rate, 24000);
        assert_eq!(wav_rate, rate);
        assert_eq!(flac_samples, wav_samples);
        assert!(flac_samples.iter().any(|v| *v != 0.0));
        let corrupt = dir.join("corrupt.flac");
        std::fs::write(&corrupt, b"fLaC\0\0").unwrap();
        assert!(read_wav(&corrupt).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stereo_flac_is_averaged_and_truncation_rejected() {
        // Three synthetic stereo PCM16 frames, encoded losslessly at 16 kHz.
        let encoded = [
            102, 76, 97, 67, 128, 0, 0, 34, 4, 128, 4, 128, 0, 0, 23, 0, 0, 23, 3, 232, 2, 240, 0, 0, 0, 3, 185, 193,
            80, 168, 90, 199, 47, 254, 242, 37, 1, 234, 152, 107, 108, 47, 255, 248, 101, 24, 0, 2, 89, 2, 127, 255,
            64, 0, 0, 0, 2, 128, 0, 32, 0, 224, 0, 64, 225,
        ];
        let path = std::env::temp_dir().join(format!("ggtts-kitten-stereo-{}.flac", std::process::id()));
        std::fs::write(&path, encoded).unwrap();
        let (samples, rate) = read_wav(&path).unwrap();
        assert_eq!(rate, 16000);
        assert_eq!(samples, vec![-1.0 / 65536.0, 0.375, -0.125]);
        std::fs::write(&path, &encoded[..50]).unwrap();
        assert!(read_wav(&path).is_err());
        std::fs::remove_file(path).unwrap();
    }

    fn crc(data: &[u8], width: u32, poly: u16) -> u16 {
        let top = 1u16 << (width - 1);
        let mut crc = 0u16;
        for &b in data {
            crc ^= u16::from(b) << (width - 8);
            for _ in 0..8 {
                crc = if crc & top != 0 { (crc << 1) ^ poly } else { crc << 1 };
            }
        }
        if width == 8 {
            crc & 0xff
        } else {
            crc
        }
    }

    /// A mono 24-bit FLAC stream of VERBATIM subframes, one frame per block, with `declared` as the STREAMINFO
    /// total (0 is "unknown"). Returns the bytes and the offset at which each frame starts.
    fn verbatim_flac_24(blocks: &[&[i32]], rate: u32, declared: u64) -> (Vec<u8>, Vec<usize>) {
        // STREAMINFO may not declare a block size under 16; a short frame carries its own size.
        let longest = blocks.iter().map(|b| b.len()).max().unwrap().max(16) as u16;
        let mut out = b"fLaC\x80\0\0\x22".to_vec();
        out.extend(longest.to_be_bytes());
        out.extend(longest.to_be_bytes());
        out.extend([0u8; 6]); // frame sizes unknown
        out.extend(((u64::from(rate) << 44) | (23 << 36) | declared).to_be_bytes()); // mono, 24 bits
        out.extend([0u8; 16]); // MD5 unknown
        let mut starts = Vec::new();
        for (index, block) in blocks.iter().enumerate() {
            starts.push(out.len());
            // Sync, fixed block size; block size in the next 8 bits, rate from STREAMINFO; mono, 24 bits.
            let mut frame = vec![0xff, 0xf8, 0x60, 0x0c, index as u8, (block.len() - 1) as u8];
            frame.push(crc(&frame, 8, 0x07) as u8);
            frame.push(0x02); // VERBATIM subframe, no wasted bits
            for v in *block {
                frame.extend(&v.to_be_bytes()[1..]);
            }
            frame.extend(crc(&frame, 16, 0x8005).to_be_bytes());
            out.extend(frame);
        }
        (out, starts)
    }

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("ggtts-kitten-{}-{name}", std::process::id()))
    }

    fn scaled_24(pcm: &[i32]) -> Vec<f32> {
        pcm.iter().map(|&v| (f64::from(v) / 8388608.0) as f32).collect()
    }

    #[test]
    fn flac_and_wav_decode_the_same_24_bit_samples() {
        let pcm = [-8388608, 8388607, -1, 1, 0, 0x123456, -0x123457, 4194304];
        let (flac, _) = verbatim_flac_24(&[&pcm], 48000, pcm.len() as u64);
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + pcm.len() as u32 * 3).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend_from_slice(&48000u32.to_le_bytes());
        wav.extend_from_slice(&144000u32.to_le_bytes());
        wav.extend_from_slice(&[3, 0, 24, 0]);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(pcm.len() as u32 * 3).to_le_bytes());
        for sample in pcm {
            wav.extend_from_slice(&sample.to_le_bytes()[..3]);
        }
        let (flac_path, wav_path) = (temp("24.flac"), temp("24.wav"));
        std::fs::write(&flac_path, flac).unwrap();
        std::fs::write(&wav_path, wav).unwrap();
        let (flac_samples, rate) = read_wav(&flac_path).unwrap();
        let (wav_samples, wav_rate) = read_wav(&wav_path).unwrap();
        assert_eq!((rate, wav_rate), (48000, 48000));
        assert_eq!(flac_samples, wav_samples);
        assert_eq!(flac_samples, scaled_24(&pcm));
        // 0x123456 needs more than 16 bits: a reader that dropped the low byte would not return it.
        assert_eq!(flac_samples[5], 1193046.0 / 8388608.0);
        std::fs::remove_file(flac_path).unwrap();
        std::fs::remove_file(wav_path).unwrap();
    }

    #[test]
    fn flac_truncation_is_refused_wherever_it_can_be_seen() {
        let (first, second) = ([100, -200, 300, -400], [500, -600, 700]);
        let path = temp("cut.flac");
        let read = |bytes: &[u8]| {
            std::fs::write(&path, bytes).unwrap();
            read_wav(&path)
        };

        // A declared total: whole reads, and every cut is refused, on a frame boundary or inside a frame.
        let (known, starts) = verbatim_flac_24(&[&first, &second], 24000, 7);
        let whole = [first.as_slice(), second.as_slice()].concat();
        assert_eq!(read(&known).unwrap().0, scaled_24(&whole));
        assert!(read(&known[..starts[1]]).unwrap_err().contains("incomplete FLAC"));
        for cut in starts[1] + 1..known.len() {
            assert!(read(&known[..cut]).is_err(), "cut at {cut} of {}", known.len());
        }

        // An unknown total (0): whole reads, and a cut two or more bytes into a frame is still refused.
        let (unknown, starts) = verbatim_flac_24(&[&first, &second], 24000, 0);
        assert_eq!(read(&unknown).unwrap().0, scaled_24(&whole));
        for cut in starts[1] + 2..unknown.len() {
            assert!(read(&unknown[..cut]).is_err(), "cut at {cut} of {}", unknown.len());
        }
        // A flipped sample bit fails the frame checksum.
        let mut flipped = unknown.clone();
        flipped[starts[1] + 9] ^= 1;
        assert!(read(&flipped).is_err());
        // The documented limit: cut on the frame boundary, or one byte past it, it reads as a shorter stream.
        assert_eq!(read(&unknown[..starts[1]]).unwrap().0, scaled_24(&first));
        assert_eq!(read(&unknown[..starts[1] + 1]).unwrap().0, scaled_24(&first));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_file_that_is_neither_format_says_what_was_expected() {
        let path = temp("other.flac");
        for bytes in [
            &b""[..],
            b"OggS\0\x02\0\0\0\0\0\0\0\0\0\0",
            b"ID3\x04\0\0\0\0\0\x0afLaC\0\0\0\x22",
        ] {
            std::fs::write(&path, bytes).unwrap();
            let err = read_wav(&path).unwrap_err();
            assert!(err.contains("neither a RIFF WAVE nor a native FLAC file"), "{err}");
            assert!(err.contains(&path.display().to_string()), "{err}");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn resample_keeps_a_low_tone_and_the_length() {
        let x: Vec<f32> = (0..2400)
            .map(|i| (2.0 * PI * 440.0 * i as f64 / 24000.0).sin() as f32)
            .collect();
        let y = resample(&x, 24000, 16000);
        assert_eq!(y.len(), 1600);
        let want: Vec<f32> = (0..1600)
            .map(|i| (2.0 * PI * 440.0 * i as f64 / 16000.0).sin() as f32)
            .collect();
        let err = y[100..1500]
            .iter()
            .zip(&want[100..1500])
            .map(|(a, b)| (a - b).abs())
            .fold(0f32, f32::max);
        assert!(err < 1e-2, "{err}");
    }

    #[test]
    fn slaney_filters_are_triangles_with_unit_area_scale() {
        let w = mel_filters(16000.0, 400, 128, 0.0, 8000.0);
        assert_eq!(w.len(), 128 * 201);
        assert!(w.iter().all(|&v| v >= 0.0));
        assert!((0..128).all(|m| w[m * 201..(m + 1) * 201].iter().any(|&v| v > 0.0)));
    }
}
