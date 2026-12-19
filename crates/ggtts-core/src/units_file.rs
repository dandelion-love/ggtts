//! Kept draws saved to a file and decoded from it again: `ggtts-codes/1` lines for codec tokens and `ggtts-units/1`
//! lines for latent frames, one JSON line per kept chunk (`docs/codes.md`).
//!
//! A line holds what the decoder was handed, so decoding it with the same engine gives the chunk's draw before the
//! edge trim. A line of one kind is refused by an engine of the other, naming both.

use serde_json::{json, Map, Value};

use crate::engine::{Codes, Engine, EngineError, Latents, Pcm, UnitKind, Units};

/// The format of a line of codec tokens.
pub const CODES_FORMAT: &str = "ggtts-codes/1";

/// The format of a line of latent frames.
pub const UNITS_FORMAT: &str = "ggtts-units/1";

/// One kept draw as a line records it.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// The engine family that made the draw.
    pub engine: String,
    pub chunk: usize,
    pub draw: u32,
    pub seed: u64,
    pub units: Units,
}

impl Line {
    /// The line's JSON object. Codec tokens are written as `ggtts-codes/1` has always written them (`frames`,
    /// `codebooks`, `codes`, frame-major); latent frames as `ggtts-units/1` (`kind`, `frames`, `dim`, `latents`,
    /// frame-major: frame `f`, value `d` is `latents[f * dim + d]`).
    pub fn to_json(&self) -> Value {
        match &self.units {
            Units::Codes(codes) => json!({
                "format": CODES_FORMAT,
                "engine": self.engine,
                "chunk": self.chunk,
                "draw": self.draw,
                "seed": self.seed,
                "frames": codes.n_frames(),
                "codebooks": codes.codebooks,
                "codes": codes.frames,
            }),
            Units::Latents(latents) => json!({
                "format": UNITS_FORMAT,
                "engine": self.engine,
                "chunk": self.chunk,
                "draw": self.draw,
                "seed": self.seed,
                "kind": UnitKind::Latents.key(),
                "frames": latents.n_frames(),
                "dim": latents.dim,
                "latents": latents.frames,
            }),
        }
    }

    /// Reads one line of either format. A latent value is read back as the `f32` that was written.
    pub fn parse(text: &str) -> Result<Self, String> {
        let m: Map<String, Value> = serde_json::from_str(text).map_err(|e| format!("not a JSON object: {e}"))?;
        let int = |k: &str| {
            m.get(k)
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("no unsigned integer `{k}`"))
        };
        let list = |k: &str| {
            m.get(k)
                .and_then(Value::as_array)
                .ok_or_else(|| format!("no array `{k}`"))
        };
        let format = m.get("format").and_then(Value::as_str).unwrap_or("");
        let frames = int("frames")? as usize;
        let units = match format {
            CODES_FORMAT => {
                let codebooks = u16::try_from(int("codebooks")?).map_err(|_| "`codebooks` is too large".to_string())?;
                let codes = list("codes")?
                    .iter()
                    .map(|v| v.as_u64().and_then(|t| u16::try_from(t).ok()))
                    .collect::<Option<Vec<u16>>>()
                    .ok_or("`codes` holds a value that is not a token")?;
                if codes.len() != frames * usize::from(codebooks) {
                    return Err(format!(
                        "`codes` holds {} tokens, not {frames} frames of {codebooks}",
                        codes.len()
                    ));
                }
                Units::Codes(Codes {
                    codebooks,
                    frames: codes,
                })
            }
            UNITS_FORMAT => {
                let kind = m.get("kind").and_then(Value::as_str).unwrap_or("");
                if kind != UnitKind::Latents.key() {
                    return Err(format!(
                        "a {UNITS_FORMAT} line of kind {kind:?}; this build reads `latents`"
                    ));
                }
                let dim = u16::try_from(int("dim")?).map_err(|_| "`dim` is too large".to_string())?;
                let latents = list("latents")?
                    .iter()
                    .map(|v| v.as_f64().map(|x| x as f32))
                    .collect::<Option<Vec<f32>>>()
                    .ok_or("`latents` holds a value that is not a number")?;
                if latents.len() != frames * usize::from(dim) {
                    return Err(format!(
                        "`latents` holds {} values, not {frames} frames of {dim}",
                        latents.len()
                    ));
                }
                Units::Latents(Latents { dim, frames: latents })
            }
            other => return Err(format!("format {other:?} is neither {CODES_FORMAT} nor {UNITS_FORMAT}")),
        };
        Ok(Self {
            engine: m.get("engine").and_then(Value::as_str).unwrap_or("").to_string(),
            chunk: int("chunk")? as usize,
            draw: u32::try_from(int("draw")?).map_err(|_| "`draw` is too large".to_string())?,
            seed: int("seed")?,
            units,
        })
    }

    /// Decodes the line's draw with `engine`: the chunk's audio before the edge trim. Refused, naming both kinds,
    /// when the line holds one kind of unit and the engine decodes the other.
    pub fn decode(&self, engine: &mut dyn Engine) -> Result<Pcm, EngineError> {
        if let Some(format) = engine.unit_format() {
            if format.kind != self.units.kind() {
                return Err(EngineError(format!(
                    "the file holds {}, and the {} engine decodes {}: decode it with an engine of {}",
                    self.units.kind().as_str(),
                    engine.info().family,
                    format.kind.as_str(),
                    self.units.kind().as_str()
                )));
            }
        }
        crate::pipeline::decode_kept(engine, &self.units, self.seed)
    }
}

/// Writes one kept draw as a line of its kind's format.
pub fn write_line(
    w: &mut dyn std::io::Write,
    engine: &str,
    chunk: usize,
    draw: u32,
    seed: u64,
    units: &Units,
) -> std::io::Result<()> {
    let line = Line {
        engine: engine.to_string(),
        chunk,
        draw,
        seed,
        units: units.clone(),
    };
    writeln!(w, "{}", line.to_json())
}

/// Every line of a file's text, in order; a blank line is skipped. An error names the line by its number.
pub fn parse(text: &str) -> Result<Vec<Line>, String> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| Line::parse(l).map_err(|e| format!("line {}: {e}", i + 1)))
        .collect()
}
