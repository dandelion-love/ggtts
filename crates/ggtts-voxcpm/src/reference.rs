//! A voice to clone, from a recorded clip: what the engine is given, and the prepared form it reads.
//!
//! The engine is given a clip (WAV or FLAC), or a small record naming a clip and what is said in it:
//!
//! ```json
//! {"format": "ggtts-voxcpm-voice-v1", "clip": "me.wav", "transcript": "what the clip says"}
//! ```
//!
//! How the clip is used follows from what is given, since the two ways need different things:
//!
//! * A clip with its transcript is *continued* ([`Mode::Continuation`]): the model reads the transcript and then
//!   the text, hears the clip as if it had just said the transcript, and carries on. Both versions do this.
//! * A clip alone is a *reference* ([`Mode::Reference`]): the model hears it ahead of the text and takes its
//!   voice. VoxCPM2 only; VoxCPM 1.5 has no way to hear a clip it has no words for.
//!
//! Preparing a clip means reading it, bringing it to the rate the model's encoder reads, and encoding it to latent
//! frames with the VAE encoder ([`crate::encoder`]). That is done once: the frames are written beside the clip,
//! in a file named for the clip's content, the model and the mode, and a later load reads that file and never
//! loads the encoder. A clip the engine cannot write beside is prepared at every load.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::backend::Backend;
use crate::encoder::Encoder;
use crate::generator::Prompt;
use crate::layout::{Config, Version};

/// The `format` of a voice record.
pub const RECORD_FORMAT: &str = "ggtts-voxcpm-voice-v1";
/// The `format` of a prepared file's first line.
pub const PREPARED_FORMAT: &str = "ggtts-voxcpm-prepared-v1";
/// The shortest clip taken, in seconds. Under this there is too little voice to take.
pub const MIN_CLIP_S: f64 = 1.0;
/// The longest clip taken, in seconds: every patch of it takes a position of the model's context from the text.
pub const MAX_CLIP_S: f64 = 30.0;

/// How much of each end of the model file names the model in a prepared file's key.
const KEY_HEAD: u64 = 4 << 20;
const KEY_TAIL: u64 = 1 << 20;

/// What the engine is given: a clip, and what is said in it when that is known.
#[derive(Debug, Clone, PartialEq)]
pub struct Voice {
    pub clip: PathBuf,
    pub transcript: Option<String>,
}

/// How a clip is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Reference,
    Continuation,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Reference => "reference",
            Mode::Continuation => "continuation",
        }
    }
}

/// A clip ready for the generator.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub mode: Mode,
    /// What is said in the clip, when it is continued.
    pub transcript: Option<String>,
    /// The clip's latent patches, as [`Prompt`] holds them.
    pub patches: Vec<f32>,
    /// The clip's length before padding, in seconds.
    pub clip_s: f64,
    /// Whether the patches were read from a prepared file.
    pub cached: bool,
    /// How long preparing took: reading the prepared file, or encoding the clip.
    pub took: Duration,
}

impl Prepared {
    /// The prompt the generator takes.
    pub fn prompt(&self) -> Prompt {
        match self.mode {
            Mode::Reference => Prompt {
                reference: self.patches.clone(),
                continuation: Vec::new(),
            },
            Mode::Continuation => Prompt {
                reference: Vec::new(),
                continuation: self.patches.clone(),
            },
        }
    }
}

impl Voice {
    /// Read what `load.voice` names: a voice record, or a clip.
    pub fn read(path: &Path) -> Result<Voice, String> {
        let mut head = [0u8; 16];
        let n = {
            use std::io::Read;
            let mut f = std::fs::File::open(path).map_err(|e| format!("the voice {}: {e}", path.display()))?;
            f.read(&mut head)
                .map_err(|e| format!("the voice {}: {e}", path.display()))?
        };
        let text = head[..n].iter().find(|b| !b.is_ascii_whitespace());
        if text != Some(&b'{') {
            return Ok(Voice {
                clip: path.to_path_buf(),
                transcript: None,
            });
        }
        let bytes = std::fs::read(path).map_err(|e| format!("the voice {}: {e}", path.display()))?;
        let v: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("the voice record {}: {e}", path.display()))?;
        let format = v.get("format").and_then(|f| f.as_str()).unwrap_or("");
        if format != RECORD_FORMAT {
            return Err(format!(
                "the voice record {} has format {format:?}; the voxcpm engine reads {RECORD_FORMAT:?} (a clip and \
                 its transcript), or a WAV or FLAC clip",
                path.display()
            ));
        }
        let clip = v
            .get("clip")
            .and_then(|c| c.as_str())
            .filter(|c| !c.is_empty())
            .ok_or_else(|| format!("the voice record {} names no clip", path.display()))?;
        let transcript = match v.get("transcript") {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(s)) if s.trim().is_empty() => None,
            Some(serde_json::Value::String(s)) => Some(s.trim().to_string()),
            Some(_) => {
                return Err(format!(
                    "the voice record {} has a transcript that is not text",
                    path.display()
                ))
            }
        };
        Ok(Voice {
            // A clip is named relative to its record.
            clip: path.parent().unwrap_or(Path::new("")).join(clip),
            transcript,
        })
    }

    /// How this voice is used on a model of `version`, or why it cannot be.
    pub fn mode(&self, version: Version) -> Result<Mode, String> {
        match (&self.transcript, version) {
            (Some(_), _) => Ok(Mode::Continuation),
            (None, Version::Two) => Ok(Mode::Reference),
            (None, Version::One) => Err(format!(
                "the voice {} has no transcript, and VoxCPM 1.5 clones a voice only by continuing a clip it has \
                 the words of; give a voice record ({RECORD_FORMAT:?}) with the clip's transcript",
                self.clip.display()
            )),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What names a model in a prepared file: the file's length, its first [`KEY_HEAD`] bytes (its keys, and every
/// tensor's name, type, shape and place) and its last [`KEY_TAIL`] bytes. Hashing a whole model would take longer
/// than encoding the clip.
pub fn model_key(model: &Path) -> Result<String, String> {
    use std::io::{Read, Seek, SeekFrom};
    let err = |e: std::io::Error| format!("{}: {e}", model.display());
    let mut f = std::fs::File::open(model).map_err(err)?;
    let len = f.metadata().map_err(err)?.len();
    let mut h = Sha256::new();
    h.update(len.to_le_bytes());
    let mut buf = Vec::new();
    f.by_ref().take(KEY_HEAD).read_to_end(&mut buf).map_err(err)?;
    h.update(&buf);
    if len > KEY_HEAD {
        f.seek(SeekFrom::Start(len - KEY_TAIL.min(len - KEY_HEAD)))
            .map_err(err)?;
        buf.clear();
        f.read_to_end(&mut buf).map_err(err)?;
        h.update(&buf);
    }
    Ok(hex(&h.finalize()))
}

/// Where a clip's prepared file lives: beside the clip, named for the clip's content, the model and the mode.
pub fn prepared_path(clip: &Path, clip_sha: &str, model_key: &str, mode: Mode) -> PathBuf {
    let mut name = clip.file_name().unwrap_or_default().to_os_string();
    name.push(format!(
        ".{}-{}-{}.voxcpm",
        &clip_sha[..12],
        &model_key[..12],
        mode.name()
    ));
    clip.with_file_name(name)
}

struct Header {
    clip_sha: String,
    model_key: String,
    mode: Mode,
    feat_dim: usize,
    patch_size: usize,
    patches: usize,
    clip_s: f64,
}

impl Header {
    fn line(&self) -> String {
        serde_json::json!({
            "format": PREPARED_FORMAT,
            "clip_sha256": self.clip_sha,
            "model_key": self.model_key,
            "mode": self.mode.name(),
            "feat_dim": self.feat_dim,
            "patch_size": self.patch_size,
            "patches": self.patches,
            "clip_s": self.clip_s,
        })
        .to_string()
    }
}

/// Read a prepared file, if it is one for exactly this clip, model and mode. Anything else is `None`: the clip is
/// prepared again and the file replaced.
fn read_prepared(path: &Path, want: &Header) -> Option<(Vec<f32>, f64)> {
    let bytes = std::fs::read(path).ok()?;
    let end = bytes.iter().position(|b| *b == b'\n')?;
    let v: serde_json::Value = serde_json::from_slice(&bytes[..end]).ok()?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str());
    let n = |k: &str| v.get(k).and_then(|x| x.as_u64()).map(|x| x as usize);
    if s("format")? != PREPARED_FORMAT
        || s("clip_sha256")? != want.clip_sha
        || s("model_key")? != want.model_key
        || s("mode")? != want.mode.name()
        || n("feat_dim")? != want.feat_dim
        || n("patch_size")? != want.patch_size
    {
        return None;
    }
    let patches = n("patches")?;
    let body = &bytes[end + 1..];
    if patches == 0 || body.len() != patches * want.feat_dim * want.patch_size * 4 {
        return None;
    }
    let values: Vec<f32> = body
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    values
        .iter()
        .all(|x| x.is_finite())
        .then(|| (values, v.get("clip_s").and_then(|x| x.as_f64()).unwrap_or(0.0)))
}

/// Write a prepared file whole or not at all. A clip in a place that cannot be written is not an error: it is
/// prepared again at the next load.
fn write_prepared(path: &Path, header: &Header, patches: &[f32]) -> bool {
    let mut bytes = header.line().into_bytes();
    bytes.push(b'\n');
    bytes.extend(patches.iter().flat_map(|x| x.to_le_bytes()));
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let done = std::fs::write(&tmp, &bytes).is_ok() && std::fs::rename(&tmp, path).is_ok();
    if !done {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// Samples of a clip at the encoder's rate, as whole patches: a reference is padded after its end, and a clip to
/// continue before its start, so that its last sample is the last the model hears before it carries on.
pub fn pad_to_patches(mut samples: Vec<f32>, per_patch: usize, mode: Mode) -> Vec<f32> {
    let short = (per_patch - samples.len() % per_patch) % per_patch;
    match mode {
        Mode::Reference => samples.resize(samples.len() + short, 0.0),
        Mode::Continuation => {
            samples.splice(0..0, std::iter::repeat_n(0.0, short));
        }
    }
    samples
}

/// Latent frames (`f * dim + c`) as the generator's patches (each `c * patch_size + f`).
pub fn frames_to_patches(frames: &[f32], dim: usize, patch_size: usize) -> Vec<f32> {
    let mut out = vec![0f32; frames.len()];
    for (patch, to) in frames
        .chunks_exact(dim * patch_size)
        .zip(out.chunks_exact_mut(dim * patch_size))
    {
        for f in 0..patch_size {
            for c in 0..dim {
                to[c * patch_size + f] = patch[f * dim + c];
            }
        }
    }
    out
}

/// Prepare `voice` for the model at `model`: read its prepared file, or encode the clip and write one.
pub fn prepare(voice: &Voice, model: &Path, config: &Config, threads: usize) -> Result<Prepared, String> {
    let started = Instant::now();
    let mode = voice.mode(config.version)?;
    let clip = &voice.clip;
    let bytes = std::fs::read(clip).map_err(|e| format!("the voice clip {}: {e}", clip.display()))?;
    let (dim, patch_size) = (config.feat_dim as usize, config.patch_size as usize);
    let mut header = Header {
        clip_sha: hex(&Sha256::digest(&bytes)),
        model_key: model_key(model)?,
        mode,
        feat_dim: dim,
        patch_size,
        patches: 0,
        clip_s: 0.0,
    };
    drop(bytes);
    let at = prepared_path(clip, &header.clip_sha, &header.model_key, mode);
    if let Some((patches, clip_s)) = read_prepared(&at, &header) {
        return Ok(Prepared {
            mode,
            transcript: voice.transcript.clone(),
            patches,
            clip_s,
            cached: true,
            took: started.elapsed(),
        });
    }
    let (samples, rate) =
        ggtts_core::clip::read_wav(clip).map_err(|e| format!("the voice clip cannot be read: {e}"))?;
    if rate == 0 {
        return Err(format!("the voice clip {} states no sample rate", clip.display()));
    }
    if samples.iter().any(|x| !x.is_finite()) {
        return Err(format!(
            "the voice clip {} holds a sample that is not a number",
            clip.display()
        ));
    }
    let clip_s = samples.len() as f64 / f64::from(rate);
    if clip_s < MIN_CLIP_S {
        return Err(format!(
            "the voice clip {} is {clip_s:.2} s long; a voice is cloned from at least {MIN_CLIP_S} s",
            clip.display()
        ));
    }
    if clip_s > MAX_CLIP_S {
        return Err(format!(
            "the voice clip {} is {clip_s:.1} s long; a voice is cloned from at most {MAX_CLIP_S} s, since the \
             clip takes its length from what the model can read of the text",
            clip.display()
        ));
    }
    let encoder = Encoder::load(model, Backend::cpu(threads)?)?;
    let samples = ggtts_core::clip::resample(&samples, rate, encoder.sample_rate());
    let samples = pad_to_patches(samples, encoder.samples_per_frame() * patch_size, mode);
    let frames = encoder.encode(&samples)?;
    drop(encoder);
    let patches = frames_to_patches(&frames, dim, patch_size);
    header.patches = patches.len() / (dim * patch_size);
    header.clip_s = clip_s;
    write_prepared(&at, &header, &patches);
    Ok(Prepared {
        mode,
        transcript: voice.transcript.clone(),
        patches,
        clip_s,
        cached: false,
        took: started.elapsed(),
    })
}
