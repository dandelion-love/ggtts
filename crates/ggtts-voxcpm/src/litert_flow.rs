//! VoxCPM2's flow head on Google's LiteRT runtime (#1236), from the export `load.file flow_litert=PATH` names.
//!
//! The export is `scripts/litert/voxcpm_flow_export.py`'s: one `.tflite` file with two signatures for each row
//! count R, over one set of weights:
//!
//! * `r<R>g`: `args_0` x, `args_1` previous (each `R x frames x channels`, frame by frame), `args_2` steering
//!   (`R x tokens x width`) and `args_3` the time's embedding (`1 x width`, [`solver::time_embedding`]), to
//!   `output_0` the steered velocities and `output_1` the unsteered ones (`R x frames x channels`).
//! * `r<R>`: the same inputs, to the steered velocities alone (guidance 1).
//!
//! A pass with fewer rows than a signature's is padded with zero rows, whose answers are dropped: rows do not see
//! each other. A pass with more rows than the file's largest signature is refused. The solver's steps and the
//! guidance arithmetic stay with the engine.
#![cfg(unix)]

use std::path::Path;

use ggtts_core::engine::EngineError;
use ggtts_litert::{err, Accel, Compiled, Signature};

use crate::solver;

/// One signature: its row count, whether it answers unsteered too, and its buffers.
struct Pass {
    rows: usize,
    both: bool,
    sig: Signature,
}

/// VoxCPM2's flow head on LiteRT, as the runtime rule's [`crate::runtime::FlowHead`].
pub struct LiteRtFlow {
    rt: Compiled,
    passes: Vec<Pass>,
    /// Values in one row's patch (frames times channels), in its steering, and in the time's embedding.
    patch: usize,
    steer: usize,
    width: usize,
}

impl LiteRtFlow {
    /// Opens LiteRT's runtime ([`ggtts_litert::LIBRARY`]) and compiles the export `tflite` for `accel`, on the CPU
    /// with `threads` threads. Refuses a file whose signatures are not the export's.
    pub fn load(tflite: &Path, accel: Accel, threads: i32) -> Result<Self, String> {
        Self::load_from(ggtts_litert::LIBRARY, tflite, accel, threads)
    }

    /// [`load`](Self::load) with the runtime library named: for a check that a missing library is refused.
    pub fn load_from(library: &str, tflite: &Path, accel: Accel, threads: i32) -> Result<Self, String> {
        Self::load_with(library, tflite, accel, threads, None)
    }

    /// [`load_from`](Self::load_from) with a weight cache folder, as [`crate::litert::LiteRtVae::load_with`].
    pub fn load_with(
        library: &str,
        tflite: &Path,
        accel: Accel,
        threads: i32,
        cache: Option<&Path>,
    ) -> Result<Self, String> {
        Self::load_inner(library, tflite, accel, threads, cache).map_err(|e| accel.reword(e).0)
    }

    fn load_inner(
        library: &str,
        tflite: &Path,
        accel: Accel,
        threads: i32,
        cache: Option<&Path>,
    ) -> Result<Self, EngineError> {
        if !tflite.is_file() {
            return Err(err(format!(
                "the LiteRT flow head file {} does not exist (load.file flow_litert)",
                tflite.display()
            )));
        }
        let cache = match accel {
            Accel::Cpu => cache.and_then(|dir| ggtts_litert::cache_file(dir, tflite)),
            _ => None,
        };
        let rt = Compiled::load(library, tflite, accel, threads, cache.as_deref(), |_| Ok(()))?;
        // SAFETY: the model is loaded.
        let keys = unsafe { rt.signature_keys()? };
        let mut f = Self {
            rt,
            passes: Vec::new(),
            patch: 0,
            steer: 0,
            width: 0,
        };
        for key in keys {
            let Some(rest) = key.strip_prefix('r') else { continue };
            let (count, both) = match rest.strip_suffix('g') {
                Some(n) => (n, true),
                None => (rest, false),
            };
            let Some(rows) = count.parse::<usize>().ok().filter(|n| *n > 0) else {
                continue;
            };
            let sig = f.rt.signature(&key)?;
            match f.shapes(rows, both, &sig, tflite) {
                Ok(()) => f.passes.push(Pass { rows, both, sig }),
                Err(e) => {
                    f.rt.release(sig);
                    return Err(e);
                }
            }
        }
        if f.passes.is_empty() {
            return Err(err(format!(
                "{} has no r<rows> signature: it is not VoxCPM2's flow head export \
                 (scripts/litert/voxcpm_flow_export.py)",
                tflite.display()
            )));
        }
        f.passes.sort_by_key(|p| p.rows);
        Ok(f)
    }

    /// Checks one signature's tensors against the export's layout and the signatures before it.
    fn shapes(&mut self, rows: usize, both: bool, sig: &Signature, file: &Path) -> Result<(), EngineError> {
        let bad = |what: String| err(format!("{}: signature {}: {what}", file.display(), sig.key));
        let (x, previous, steer, time) = (
            sig.input("args_0")?,
            sig.input("args_1")?,
            sig.input("args_2")?,
            sig.input("args_3")?,
        );
        let want_out = if both { 2 } else { 1 };
        if sig.inputs.len() != 4 || sig.outputs.len() != want_out {
            return Err(bad(format!(
                "has {} inputs and {} outputs, not 4 and {want_out}",
                sig.inputs.len(),
                sig.outputs.len()
            )));
        }
        let per_row = |n: usize| (n % rows == 0).then_some(n / rows);
        let (Some(patch), Some(steer_n)) = (per_row(x.len()), per_row(steer.len())) else {
            return Err(bad(format!("its inputs are not {rows} rows")));
        };
        if x.ty.dims().first() != Some(&(rows as i32)) || previous.len() != x.len() || time.is_empty() {
            return Err(bad(format!(
                "takes x {:?}, previous {:?} and time {:?}, not {rows} rows of patches and one time",
                x.ty.dims(),
                previous.ty.dims(),
                time.ty.dims()
            )));
        }
        for o in &sig.outputs {
            if o.len() != x.len() {
                return Err(bad(format!(
                    "gives {} {:?}, not one velocity per value of x",
                    o.name,
                    o.ty.dims()
                )));
            }
        }
        if self.passes.is_empty() {
            (self.patch, self.steer, self.width) = (patch, steer_n, time.len());
        } else if (patch, steer_n, time.len()) != (self.patch, self.steer, self.width) {
            return Err(bad("disagrees with the file's other signatures on a row's shape".into()));
        }
        Ok(())
    }

    /// The row counts the file answers, smallest first, with guidance (`both`) or without.
    pub fn row_counts(&self, both: bool) -> Vec<usize> {
        self.passes.iter().filter(|p| p.both == both).map(|p| p.rows).collect()
    }

    fn run(
        &self,
        x: &[f32],
        previous: &[f32],
        steers: &[&[f32]],
        t: f32,
        both: bool,
    ) -> Result<Vec<Vec<f32>>, EngineError> {
        let r = steers.len();
        if r == 0 || x.len() != r * self.patch || previous.len() != x.len() {
            return Err(err(format!(
                "the flow head takes rows of {} values and was handed {} rows with {} and {} values",
                self.patch,
                r,
                x.len(),
                previous.len()
            )));
        }
        if let Some(bad) = steers.iter().find(|s| s.len() != self.steer) {
            return Err(err(format!(
                "the flow head takes a steering of {} values and was handed {}",
                self.steer,
                bad.len()
            )));
        }
        let Some(pass) = self.passes.iter().find(|p| p.both == both && p.rows >= r) else {
            return Err(err(format!(
                "the LiteRT flow head answers at most {:?} rows {} guidance, and was handed {r}",
                self.row_counts(both),
                if both { "with" } else { "without" }
            )));
        };
        let pad = |v: &[f32], per: usize| {
            let mut out = v.to_vec();
            out.resize(pass.rows * per, 0.0);
            out
        };
        let mut steer: Vec<f32> = steers.iter().flat_map(|s| s.iter().copied()).collect();
        steer.resize(pass.rows * self.steer, 0.0);
        self.rt.write_f32(pass.sig.input("args_0")?, &pad(x, self.patch))?;
        self.rt
            .write_f32(pass.sig.input("args_1")?, &pad(previous, self.patch))?;
        self.rt.write_f32(pass.sig.input("args_2")?, &steer)?;
        self.rt
            .write_f32(pass.sig.input("args_3")?, &solver::time_embedding(t, self.width))?;
        self.rt.run(&pass.sig)?;
        let steered = self.rt.read_f32(pass.sig.output("output_0")?)?;
        let unsteered = match both {
            true => Some(self.rt.read_f32(pass.sig.output("output_1")?)?),
            false => None,
        };
        let mut out = Vec::with_capacity(r * if both { 2 } else { 1 });
        for row in 0..r {
            let at = row * self.patch..(row + 1) * self.patch;
            out.push(steered[at.clone()].to_vec());
            if let Some(u) = &unsteered {
                out.push(u[at].to_vec());
            }
        }
        Ok(out)
    }
}

impl crate::runtime::FlowHead for LiteRtFlow {
    fn velocity(
        &self,
        x: &[f32],
        previous: &[f32],
        steers: &[&[f32]],
        t: f32,
        both: bool,
    ) -> Result<Vec<Vec<f32>>, String> {
        self.run(x, previous, steers, t, both).map_err(|e| e.0)
    }
}

impl Drop for LiteRtFlow {
    fn drop(&mut self) {
        // Every signature's buffers go before the compiled model, which `rt` releases after this.
        for p in self.passes.drain(..) {
            self.rt.release(p.sig);
        }
    }
}
