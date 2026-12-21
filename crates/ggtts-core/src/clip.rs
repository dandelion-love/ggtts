//! Reading a recorded clip: mono samples from a WAV or FLAC file, and the resampler that brings them to the rate
//! an engine reads. Every engine that takes a reference clip reads it through here.

use std::f64::consts::PI;
use std::path::Path;

/// Mono samples and their rate from a native FLAC or RIFF WAV file, chosen by content. Channels are averaged.
///
/// A FLAC stream that fails to decode is refused: a frame cut part-way, a failed frame checksum, or a sample
/// count that differs from the total STREAMINFO declares. One truncation cannot be seen. An encoder that
/// writes to a pipe leaves the STREAMINFO total at 0, meaning unknown, and frames carry no end-of-stream
/// marker, so such a file cut exactly on a frame boundary is a valid, shorter stream and is read as one. So
/// is one cut a single byte past a boundary: the decoder takes a lone trailing byte for the end of the stream.
/// The STREAMINFO MD5 signature is not checked.
pub fn read_wav(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if b.starts_with(b"fLaC") {
        let mut reader = claxon::FlacReader::new(std::io::Cursor::new(&b))
            .map_err(|e| format!("{}: invalid FLAC: {e}", path.display()))?;
        let info = reader.streaminfo();
        let channels = info.channels as usize;
        if channels == 0 || info.sample_rate == 0 || !(4..=32).contains(&info.bits_per_sample) {
            return Err(format!("{}: unsupported FLAC stream parameters", path.display()));
        }
        let scale = 2f64.powi(info.bits_per_sample as i32 - 1);
        let mut mono = Vec::new();
        let (mut sum, mut count) = (0f64, 0usize);
        for sample in reader.samples() {
            let value = sample.map_err(|e| format!("{}: invalid FLAC samples: {e}", path.display()))?;
            sum += f64::from(value) / scale;
            count += 1;
            if count == channels {
                mono.push((sum / channels as f64) as f32);
                sum = 0.0;
                count = 0;
            }
        }
        if count != 0 || info.samples.is_some_and(|expected| expected != mono.len() as u64) {
            return Err(format!("{}: incomplete FLAC frame", path.display()));
        }
        return Ok((mono, info.sample_rate));
    }
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(format!(
            "{}: neither a RIFF WAVE nor a native FLAC file",
            path.display()
        ));
    }
    let (mut fmt, mut channels, mut rate, mut bits, mut data) = (0u16, 0u16, 0u32, 0u16, None);
    let mut p = 12;
    while p + 8 <= b.len() {
        let id = &b[p..p + 4];
        let n = u32::from_le_bytes(b[p + 4..p + 8].try_into().unwrap()) as usize;
        let body = &b[p + 8..(p + 8 + n).min(b.len())];
        if id == b"fmt " && body.len() >= 16 {
            fmt = u16::from_le_bytes([body[0], body[1]]);
            channels = u16::from_le_bytes([body[2], body[3]]);
            rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            bits = u16::from_le_bytes([body[14], body[15]]);
            if fmt == 0xfffe && body.len() >= 26 {
                fmt = u16::from_le_bytes([body[24], body[25]]); // WAVE_FORMAT_EXTENSIBLE: the sub-format
            }
        } else if id == b"data" {
            data = Some(body);
        }
        p += 8 + n + (n & 1);
    }
    let data = data.ok_or("no data chunk")?;
    let ch = usize::from(channels.max(1));
    let samples: Vec<f64> = match (fmt, bits) {
        (1, 16) => data
            .chunks_exact(2)
            .map(|c| f64::from(i16::from_le_bytes([c[0], c[1]])) / 32768.0)
            .collect(),
        (1, 24) => data
            .chunks_exact(3)
            .map(|c| f64::from(i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) / 8388608.0)
            .collect(),
        (1, 32) => data
            .chunks_exact(4)
            .map(|c| f64::from(i32::from_le_bytes([c[0], c[1], c[2], c[3]])) / 2147483648.0)
            .collect(),
        (3, 32) => data
            .chunks_exact(4)
            .map(|c| f64::from(f32::from_le_bytes([c[0], c[1], c[2], c[3]])))
            .collect(),
        _ => return Err(format!("unsupported WAV format {fmt} with {bits} bits")),
    };
    let mono = samples
        .chunks_exact(ch)
        .map(|f| (f.iter().sum::<f64>() / ch as f64) as f32)
        .collect();
    Ok((mono, rate))
}

/// Write `samples` at `rate` to `path`, a new file, as mono 32-bit float WAV: [`read_wav`] reads it back exactly.
pub fn write_float_wav(path: &Path, samples: &[f32], rate: u32) -> Result<(), String> {
    use std::io::Write;
    let data = u32::try_from(samples.len() * 4).map_err(|_| format!("{}: too long for a WAV", path.display()))?;
    let mut b = Vec::with_capacity(44 + samples.len() * 4);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for x in samples {
        b.extend_from_slice(&x.to_le_bytes());
    }
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(&b).map_err(|e| format!("{}: {e}", path.display()))
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// `torchaudio.functional.resample` with its defaults: windowed sinc, Hann window, `lowpass_filter_width` 6,
/// `rolloff` 0.99.
pub fn resample(x: &[f32], orig: u32, new: u32) -> Vec<f32> {
    if orig == new {
        return x.to_vec();
    }
    let g = gcd(orig, new);
    let (o, n) = ((orig / g) as usize, (new / g) as usize);
    let lpw = 6.0f64;
    let base = f64::from(o.min(n) as u32) * 0.99;
    let width = (lpw * o as f64 / base).ceil() as usize;
    let klen = 2 * width + o;
    let scale = base / o as f64;
    let mut kernels = vec![0f64; n * klen];
    for ph in 0..n {
        for (j, k) in kernels[ph * klen..(ph + 1) * klen].iter_mut().enumerate() {
            let idx = (j as f64 - width as f64) / o as f64;
            let mut t = (-(ph as f64) / n as f64 + idx) * base;
            t = t.clamp(-lpw, lpw);
            let w = (t * PI / lpw / 2.0).cos().powi(2);
            let t = t * PI;
            *k = if t == 0.0 { 1.0 } else { t.sin() / t } * w * scale;
        }
    }
    // Pad (width, width + orig), then strided correlation, phases interleaved.
    let len = x.len();
    let at = |i: isize| -> f64 {
        if i < 0 || i as usize >= len {
            0.0
        } else {
            f64::from(x[i as usize])
        }
    };
    let frames = (len + 2 * width + o - klen) / o + 1;
    let target = (n * len).div_ceil(o);
    let mut out = Vec::with_capacity(frames * n);
    for f in 0..frames {
        for ph in 0..n {
            let k = &kernels[ph * klen..(ph + 1) * klen];
            let start = (f * o) as isize - width as isize;
            let v: f64 = k.iter().enumerate().map(|(j, w)| w * at(start + j as isize)).sum();
            out.push(v as f32);
        }
    }
    out.truncate(target);
    out
}
