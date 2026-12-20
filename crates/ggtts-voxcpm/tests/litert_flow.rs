//! VoxCPM2's flow head on LiteRT (#1236), held to the engine's own flow head.
//!
//! Opt-in. It needs LiteRT's runtime library on the loader's path (on a desktop, the `ai-edge-litert` 2.4.1 wheel's
//! `libLiteRt.so`, through `LD_LIBRARY_PATH`), and two files this repository does not carry:
//!
//! * `GGTTS_VOXCPM_FLOW_LITERT_FILE`: the flow head's export (`scripts/litert/voxcpm_flow_export.py`).
//! * `GGTTS_VOXCPM_FLOW_TRACE`: the engine's flow calls on real text, as the `voxcpm_flow_trace` example writes
//!   them. Each record is x, previous, steering, the time, then the engine's steered, unsteered and unguided
//!   answers.
//!
//! * `GGTTS_VOXCPM_FLOW_MODEL` (one test): the model file whose ggml flow head the load check holds the export to.
//!
//! Each test skips, saying so, when what it needs is not set.
#![cfg(unix)]

use std::path::{Path, PathBuf};

use ggtts_litert::Accel;
use ggtts_voxcpm::backend::Backend;
use ggtts_voxcpm::engine::BATCH_ROWS;
use ggtts_voxcpm::generator::Model;
use ggtts_voxcpm::litert_flow::LiteRtFlow;
use ggtts_voxcpm::runtime::{self, FlowHead};

const PATCH: usize = 256;
const STEER: usize = 2048;
/// x, previous, steering, time, steered, unsteered, unguided.
const RECORD: [usize; 7] = [PATCH, PATCH, STEER, 1, PATCH, PATCH, PATCH];

struct Call {
    x: Vec<f32>,
    previous: Vec<f32>,
    steer: Vec<f32>,
    t: f32,
    steered: Vec<f32>,
    unsteered: Vec<f32>,
    alone: Vec<f32>,
}

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

fn trace(path: &Path) -> Vec<Call> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let values: Vec<f32> = bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let width: usize = RECORD.iter().sum();
    assert!(
        !values.is_empty() && values.len() % width == 0,
        "{}: not whole records",
        path.display()
    );
    values
        .chunks(width)
        .map(|r| {
            let mut at = 0;
            let mut part = |n: usize| {
                let p = r[at..at + n].to_vec();
                at += n;
                p
            };
            Call {
                x: part(PATCH),
                previous: part(PATCH),
                steer: part(STEER),
                t: part(1)[0],
                steered: part(PATCH),
                unsteered: part(PATCH),
                alone: part(PATCH),
            }
        })
        .collect()
}

fn worst(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

fn inputs() -> Option<(PathBuf, Vec<Call>)> {
    let (Some(file), Some(at)) = (var("GGTTS_VOXCPM_FLOW_LITERT_FILE"), var("GGTTS_VOXCPM_FLOW_TRACE")) else {
        println!("skipped: set GGTTS_VOXCPM_FLOW_LITERT_FILE and GGTTS_VOXCPM_FLOW_TRACE to run");
        return None;
    };
    Some((file, trace(&at)))
}

#[test]
fn the_litert_flow_head_answers_every_traced_call_as_the_engine_did() {
    let Some((file, calls)) = inputs() else { return };
    let flow = LiteRtFlow::load(&file, Accel::Cpu, 4).unwrap();
    println!(
        "rows with guidance {:?}, without {:?}",
        flow.row_counts(true),
        flow.row_counts(false)
    );
    let (mut failures, mut overall) = (Vec::new(), 0f32);
    for (i, c) in calls.iter().enumerate() {
        let guided = flow.velocity(&c.x, &c.previous, &[&c.steer], c.t, true).unwrap();
        let alone = flow.velocity(&c.x, &c.previous, &[&c.steer], c.t, false).unwrap();
        assert_eq!((guided.len(), alone.len()), (2, 1), "call {i}");
        for (what, got, want) in [
            ("steered", &guided[0], &c.steered),
            ("unsteered", &guided[1], &c.unsteered),
            ("alone", &alone[0], &c.alone),
        ] {
            overall = overall.max(worst(got, want));
            if let Err(e) = runtime::within(got, want, runtime::FLOW_TOLERANCE) {
                failures.push(format!("call {i} {what}: {e}"));
            }
        }
    }
    println!(
        "{} calls, worst {overall:.3e}, {:.0e} allowed",
        calls.len(),
        runtime::FLOW_TOLERANCE
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Rows are independent: three traced calls at one time, answered in one padded pass of the four-row signature,
/// give each call's own answers.
#[test]
fn rows_answered_together_are_each_answered_as_alone() {
    let Some((file, calls)) = inputs() else { return };
    let flow = LiteRtFlow::load(&file, Accel::Cpu, 4).unwrap();
    let t = calls[0].t;
    let same: Vec<&Call> = calls.iter().filter(|c| c.t == t).take(3).collect();
    assert!(same.len() >= 2, "the trace has fewer than two calls at time {t}");
    let x: Vec<f32> = same.iter().flat_map(|c| c.x.iter().copied()).collect();
    let previous: Vec<f32> = same.iter().flat_map(|c| c.previous.iter().copied()).collect();
    let steers: Vec<&[f32]> = same.iter().map(|c| c.steer.as_slice()).collect();
    let got = flow.velocity(&x, &previous, &steers, t, true).unwrap();
    assert_eq!(got.len(), 2 * same.len());
    for (r, c) in same.iter().enumerate() {
        runtime::within(&got[2 * r], &c.steered, runtime::FLOW_TOLERANCE).unwrap();
        runtime::within(&got[2 * r + 1], &c.unsteered, runtime::FLOW_TOLERANCE).unwrap();
    }
    println!(
        "{} rows at time {t} in one pass: each within {:.0e}",
        same.len(),
        runtime::FLOW_TOLERANCE
    );
}

/// The planted fault: a flow head asked at the wrong time. The comparison must see it, or a pass above says
/// nothing about the time reaching the graph.
#[test]
fn a_flow_head_at_the_wrong_time_is_caught() {
    let Some((file, calls)) = inputs() else { return };
    let flow = LiteRtFlow::load(&file, Accel::Cpu, 4).unwrap();
    let caught = calls
        .iter()
        .take(20)
        .filter(|c| {
            let got = flow
                .velocity(&c.x, &c.previous, &[&c.steer], (c.t + 0.3) % 1.0, true)
                .unwrap();
            runtime::within(&got[0], &c.steered, runtime::FLOW_TOLERANCE).is_err()
        })
        .count();
    println!("{caught} of 20 calls caught at the wrong time");
    assert_eq!(caught, 20);
}

#[test]
fn more_rows_than_the_file_answers_are_refused() {
    let Some((file, calls)) = inputs() else { return };
    let flow = LiteRtFlow::load(&file, Accel::Cpu, 2).unwrap();
    let most = *flow.row_counts(true).last().unwrap();
    let c = &calls[0];
    let x: Vec<f32> = c.x.iter().copied().cycle().take(PATCH * (most + 1)).collect();
    let steers: Vec<&[f32]> = (0..=most).map(|_| c.steer.as_slice()).collect();
    let err = flow.velocity(&x, &x, &steers, c.t, true).unwrap_err();
    assert!(err.contains("at most"), "{err}");
}

#[test]
fn a_missing_runtime_library_or_export_is_an_error_naming_the_option() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let err = LiteRtFlow::load_from("libLiteRt-not-here.so", &file, Accel::Cpu, 1)
        .map(|_| ())
        .unwrap_err();
    assert!(
        err.contains("load.codec_runtime litert-cpu") && err.contains("libLiteRt-not-here.so"),
        "{err}"
    );
    let err = LiteRtFlow::load(Path::new("/nonexistent/flow.tflite"), Accel::GpuFp16, 1)
        .map(|_| ())
        .unwrap_err();
    assert!(
        err.contains("load.codec_runtime litert-gpu-fp16") && err.contains("flow_litert"),
        "{err}"
    );
}

/// A load with a weight cache folder writes the flow head's packed weights there, and a second load maps that file;
/// both answer the traced calls exactly as a load without one. Each load's time is printed.
#[test]
fn a_cached_flow_head_answers_the_same_as_an_uncached_one() {
    let Some((file, calls)) = inputs() else { return };
    let dir = std::env::temp_dir().join(format!("ggtts-voxcpm-flow-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let timed = |cache: Option<&Path>| {
        let start = std::time::Instant::now();
        let flow = LiteRtFlow::load_with(ggtts_litert::LIBRARY, &file, Accel::Cpu, 4, cache).unwrap();
        (flow, start.elapsed())
    };
    let (plain, t_plain) = timed(None);
    let (first, t_first) = timed(Some(&dir));
    let written: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
    assert_eq!(written.len(), 1, "one cache file: {written:?}");
    let bytes = std::fs::metadata(&written[0]).unwrap().len();
    let (second, t_second) = timed(Some(&dir));
    println!(
        "load without a cache {t_plain:?}, first with one {t_first:?} (writes {bytes} bytes), second {t_second:?}"
    );
    for (i, c) in calls.iter().take(20).enumerate() {
        let want = plain.velocity(&c.x, &c.previous, &[&c.steer], c.t, true).unwrap();
        for (which, flow) in [("first", &first), ("second", &second)] {
            let got = flow.velocity(&c.x, &c.previous, &[&c.steer], c.t, true).unwrap();
            assert_eq!(got, want, "call {i}: the {which} cached load answers the same");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn quantile(sorted: &[f32], q: f64) -> f32 {
    sorted[((sorted.len() - 1) as f64 * q).round() as usize]
}

/// The figures `runtime::FLOW_TOLERANCE` is set from, on the machine the test runs on, and the band it must sit in:
/// above every traced answer's distance from the engine and above the load check's own probe against this machine's
/// ggml flow head, and below the smallest distance the planted fault (the wrong time, on every traced call) makes.
#[test]
fn the_tolerance_sits_between_the_spread_and_the_planted_fault() {
    let Some((file, calls)) = inputs() else { return };
    let Some(model_file) = var("GGTTS_VOXCPM_FLOW_MODEL") else {
        println!("skipped: set GGTTS_VOXCPM_FLOW_MODEL to run");
        return;
    };
    let flow = LiteRtFlow::load(&file, Accel::Cpu, 4).unwrap();
    let (mut spread, mut fault) = (Vec::new(), Vec::new());
    for c in &calls {
        let guided = flow.velocity(&c.x, &c.previous, &[&c.steer], c.t, true).unwrap();
        let alone = flow.velocity(&c.x, &c.previous, &[&c.steer], c.t, false).unwrap();
        spread.extend([
            worst(&guided[0], &c.steered),
            worst(&guided[1], &c.unsteered),
            worst(&alone[0], &c.alone),
        ]);
        let wrong = flow
            .velocity(&c.x, &c.previous, &[&c.steer], (c.t + 0.3) % 1.0, true)
            .unwrap();
        fault.push(worst(&wrong[0], &c.steered));
    }
    spread.sort_by(f32::total_cmp);
    fault.sort_by(f32::total_cmp);
    let model = Model::load(&model_file, Backend::cpu(4).unwrap()).unwrap();
    let c = &model.config;
    let (patch, steer) = ((c.feat_dim * c.patch_size) as usize, 2 * c.flow.hidden as usize);
    let (probe, at) = runtime::flow_probe(&flow, &model, patch, steer, BATCH_ROWS).unwrap();
    // How far this machine's ggml flow head, the probe's reference, is from the trace itself: where the probe moves
    // between machines, this says which side moved.
    let ggml_worst = calls
        .iter()
        .map(|c| {
            let g = model.velocity(&c.x, &c.previous, &[&c.steer], c.t, true).unwrap();
            worst(&g[0], &c.steered).max(worst(&g[1], &c.unsteered))
        })
        .fold(0f32, f32::max);
    println!(
        "spread over {} answers: median {:.3e}, p99 {:.3e}, max {:.3e}",
        spread.len(),
        quantile(&spread, 0.5),
        quantile(&spread, 0.99),
        spread[spread.len() - 1]
    );
    println!(
        "load check probe: {probe:.3e} ({at}); this machine's ggml flow head from the trace: max {ggml_worst:.3e}"
    );
    println!(
        "planted wrong time over {} calls: min {:.3e}, p1 {:.3e}, median {:.3e}",
        fault.len(),
        fault[0],
        quantile(&fault, 0.01),
        quantile(&fault, 0.5)
    );
    let tolerance = runtime::FLOW_TOLERANCE;
    assert!(
        spread[spread.len() - 1] < tolerance,
        "a traced answer is outside {tolerance:.0e}"
    );
    assert!(probe < tolerance, "the load check's probe is outside {tolerance:.0e}");
    assert!(
        fault[0] > tolerance,
        "the planted fault is inside {tolerance:.0e} on a call"
    );
}
