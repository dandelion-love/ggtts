//! Bounded-memory chapter join. The scratch stream holds only above-floor
//! squared samples, so the reference pairwise reduction can be reproduced.
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use crate::manifest::{chunk_file, SampleSpan};
use crate::plan::ChapterPlan;
use ggtts_core::cancel::CancelSignal;
use ggtts_core::pipeline::gap_samples;
use ggtts_core::profile::Profile;
use sha2::{Digest, Sha256};

fn check(cancel: Option<&CancelSignal>) -> Result<(), String> {
    if cancel.is_some_and(CancelSignal::is_cancelled) {
        Err("offline render cancelled; completed chunks can be resumed".into())
    } else {
        Ok(())
    }
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

// Same grouping as numeric::pairwise_sum_f32, reading leaves in order.
fn pairwise(reader: &mut impl Read, count: usize, cancel: Option<&CancelSignal>) -> Result<f32, String> {
    if count <= 128 {
        check(cancel)?;
        let mut values = [0f32; 128];
        for value in &mut values[..count] {
            let mut bytes = [0u8; 4];
            reader.read_exact(&mut bytes).map_err(|e| e.to_string())?;
            *value = f32::from_le_bytes(bytes);
        }
        return Ok(ggtts_core::numeric::pairwise_sum_f32(&values[..count]));
    }
    let middle = (count / 2) & !7;
    Ok(pairwise(reader, middle, cancel)? + pairwise(reader, count - middle, cancel)?)
}

pub(crate) fn hash_file(path: &Path, cancel: Option<&CancelSignal>) -> Result<String, String> {
    let mut input = BufReader::new(File::open(path).map_err(|e| format!("{}: {e}", path.display()))?);
    let mut hash = Sha256::new();
    let mut block = [0u8; 65536];
    loop {
        check(cancel)?;
        let n = input.read(&mut block).map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hash.update(&block[..n]);
    }
    Ok(ggtts_core::seed::hex(&hash.finalize()))
}

pub(crate) fn join(
    profile: &Profile,
    dir: &Path,
    plan: &ChapterPlan,
    out: &Path,
    tags: &[(String, String)],
    cancel: Option<&CancelSignal>,
) -> Result<(PathBuf, u32, u64, Vec<SampleSpan>), String> {
    let scratch = Scratch(out.with_extension("level.partial"));
    let mut squares = BufWriter::new(File::create(&scratch.0).map_err(|e| e.to_string())?);
    let mut rate = None;
    let mut at = 0u64;
    let mut count = 0usize;
    let mut spans = Vec::with_capacity(plan.chunks.len());
    for (i, chunk) in plan.chunks.iter().enumerate() {
        check(cancel)?;
        let path = dir.join(chunk_file(i));
        let mut reader = claxon::FlacReader::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let sr = reader.streaminfo().sample_rate;
        if *rate.get_or_insert(sr) != sr {
            return Err(format!(
                "{}: sample rate {sr}, not {}",
                path.display(),
                rate.unwrap_or(sr)
            ));
        }
        let start = at;
        for (n, sample) in reader.samples().enumerate() {
            if n % 4096 == 0 {
                check(cancel)?;
            }
            let x = sample.map_err(|e| format!("{}: {e}", path.display()))? as f32 / 32768.0;
            if x.abs() > profile.level_floor {
                squares.write_all(&(x * x).to_le_bytes()).map_err(|e| e.to_string())?;
                count = count.checked_add(1).ok_or("chapter sample count overflow")?;
            }
            at = at.checked_add(1).ok_or("chapter sample count overflow")?;
        }
        if at == start {
            return Err(format!("{}: empty chunk audio", path.display()));
        }
        spans.push(SampleSpan { start, end: at });
        if i + 1 < plan.chunks.len() {
            let gap = gap_samples(profile, &chunk.punct, chunk.last_in_para, sr);
            if profile.level_floor < 0.0 {
                for _ in 0..gap {
                    squares.write_all(&0f32.to_le_bytes()).map_err(|e| e.to_string())?;
                }
                count = count.checked_add(gap).ok_or("chapter sample count overflow")?;
            }
            at = at.checked_add(gap as u64).ok_or("chapter sample count overflow")?;
        }
    }
    squares.flush().map_err(|e| e.to_string())?;
    drop(squares);
    let rate = rate.ok_or_else(|| format!("chapter {} has no chunks", plan.chapter_id))?;
    let gain = if count == 0 {
        None
    } else {
        let mut input = BufReader::new(File::open(&scratch.0).map_err(|e| e.to_string())?);
        let sum = 0.0f32 + pairwise(&mut input, count, cancel)?;
        let mean = (sum as f64 / count as f64) as f32;
        let rms = f64::from(mean.sqrt());
        Some(ggtts_core::numeric::pow(
            10.0,
            (profile.target_rms_db - 20.0 * ggtts_core::numeric::log10(rms + 1e-9)) / 20.0,
        ))
    };
    let partial = Scratch(out.with_extension("join.partial"));
    let mut output = crate::flac::StreamWriter::create(&partial.0, rate, at, tags).map_err(|e| e.to_string())?;
    let mut block = Vec::with_capacity(4096);
    for (i, chunk) in plan.chunks.iter().enumerate() {
        check(cancel)?;
        let path = dir.join(chunk_file(i));
        let mut reader = claxon::FlacReader::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        for (n, sample) in reader.samples().enumerate() {
            if n % 4096 == 0 {
                check(cancel)?;
            }
            let mut x = sample.map_err(|e| format!("{}: {e}", path.display()))? as f32 / 32768.0;
            if let Some(gain) = gain {
                x = (f64::from(x) * gain).clamp(-profile.clip, profile.clip) as f32;
            }
            block.push(ggtts_core::flac::to_i16(x));
            if block.len() == 4096 {
                output.push(&block).map_err(|e| e.to_string())?;
                block.clear();
            }
        }
        if !block.is_empty() {
            output.push(&block).map_err(|e| e.to_string())?;
            block.clear();
        }
        if i + 1 < plan.chunks.len() {
            output
                .push_silence(gap_samples(profile, &chunk.punct, chunk.last_in_para, rate))
                .map_err(|e| e.to_string())?;
        }
    }
    check(cancel)?;
    output.finish().map_err(|e| e.to_string())?;
    check(cancel)?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&partial.0)
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())?;
    std::fs::rename(&partial.0, out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok((out.to_path_buf(), rate, at, spans))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn streamed_pairwise_matches_reference_grouping() {
        for n in [1, 7, 8, 127, 128, 129, 257, 1001, 65537] {
            let values: Vec<f32> = (0..n).map(|i| (((i * 37) % 1009) as f32 / 1009.0).powi(2)).collect();
            let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            assert_eq!(
                pairwise(&mut &bytes[..], n, None).unwrap().to_bits(),
                ggtts_core::numeric::pairwise_sum_f32(&values).to_bits()
            );
        }
    }
}
