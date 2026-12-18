//! What a render of latent frames records: its trace steps, its component times, the unit of its frame counts, and
//! its kept draws in a units file. Each replays or decodes with the engine that made it, and is refused by an
//! engine of the other kind of unit, naming both kinds.

use ggtts_core::components::ComponentTimings;
use ggtts_core::engine::{DecodeRequest, Engine, UnitKind, Units};
use ggtts_core::hooks::Hooks;
use ggtts_core::pipeline::{
    plan_story, render_plan, DrawRecord, DurationJudge, Observers, Output, Read, RenderOptions, StorySeeds,
};
use ggtts_core::trace::{self, emit_header, Header, Recorder};
use ggtts_core::units_file::{self, Line, CODES_FORMAT, UNITS_FORMAT};
use ggtts_fake::latent::{LatentFake, COMPONENTS, DIM, FRAMES_PER_STEP, FRAME_RATE};
use ggtts_fake::FakeEngine;
use serde_json::{Map, Value};

fn story() -> Vec<String> {
    vec![
        "今日天氣好好，我哋一齊去公園散步啦。".into(),
        "公園入面有好多人，有啲喺度跑步，有啲喺度打太極。".into(),
        "好。".into(),
    ]
}

/// A kept draw as the units observer is handed it: the chunk, the draw and its units.
type Kept = (usize, DrawRecord, Units);

/// A sequential render of the story at trace level 1: the read, the trace's lines and each kept draw's units.
fn render(engine: &mut dyn Engine) -> (Read, Vec<Map<String, Value>>, Vec<Kept>) {
    let chunks = plan_story(engine.profile(), &story()).unwrap();
    let seeds = StorySeeds {
        story_id: "records",
        salt: "",
    };
    let mut opts = RenderOptions::for_profile(engine.profile());
    opts.scheduler = "sequential".into();
    opts.measure_timings = true;
    let mut rec = Recorder::new(1);
    emit_header(&mut rec, &Header::for_engine(engine, 1));
    let mut hooks = Hooks::new();
    let mut kept = Vec::new();
    let mut keep = |chunk: usize, draw: &DrawRecord, units: &Units| kept.push((chunk, *draw, units.clone()));
    let read = {
        let obs = &mut Observers::new(&mut rec, &mut hooks).with_units(&mut keep);
        render_plan(engine, &chunks, &seeds, &mut DurationJudge, &opts, obs, Output::Whole).unwrap()
    };
    let lines = trace::parse(&rec.to_jsonl()).unwrap();
    (read, lines, kept)
}

#[test]
fn a_latent_step_carries_a_norm_and_a_stop_probability_and_no_token() {
    let (_, lines, kept) = render(&mut LatentFake::new(1));
    let head = &lines[0];
    // The header says what the units are, and what a frame count counts.
    assert_eq!(head["units"]["kind"], "latents");
    assert_eq!(head["units"]["width"], u64::from(DIM));
    assert_eq!(head["units"]["frames_per_step"], u64::from(FRAMES_PER_STEP));
    assert_eq!(head["units"]["frame_s"], 1.0 / FRAME_RATE);
    let steps: Vec<_> = lines.iter().filter(|m| m["ev"] == "step").collect();
    assert!(!steps.is_empty());
    for s in &steps {
        assert!(!s.contains_key("token") && !s.contains_key("cb"), "{s:?}");
        assert!(s["norm"].as_f64().unwrap() > 0.0, "{s:?}");
        let p = s["p_stop"].as_f64().unwrap();
        assert!(p > 0.0 && p <= 1.0, "{s:?}");
        assert_eq!(
            s["frame"].as_u64().unwrap() % u64::from(FRAMES_PER_STEP),
            0,
            "a step's first frame"
        );
    }
    // One step line a generation step of every draw, and the last one of a draw stops.
    let frames: usize = lines
        .iter()
        .filter(|m| m["ev"] == "chunk_end")
        .map(|m| m["frames"].as_u64().unwrap() as usize)
        .sum();
    assert_eq!(steps.len(), frames / usize::from(FRAMES_PER_STEP));
    assert_eq!(kept.len(), story().len());

    // A token engine's trace is of codec tokens, and its steps carry the token.
    let (_, lines, _) = render(&mut FakeEngine::default());
    assert_eq!(lines[0]["units"]["kind"], "codes");
    assert!(lines
        .iter()
        .filter(|m| m["ev"] == "step")
        .all(|m| m.contains_key("token")));
}

#[test]
fn a_latent_trace_replays_and_the_other_kind_of_engine_refuses_it() {
    let (_, latent_lines, _) = render(&mut LatentFake::new(1));
    let report = trace::replay(&mut LatentFake::new(1), &latent_lines).unwrap();
    assert_eq!(report.mismatch, None);
    assert!(report.draws >= story().len() && report.events > report.draws);
    // A replay that differs is seen: another latent stream is not the recorded one.
    let mut other = latent_lines.clone();
    let step = other.iter_mut().find(|m| m["ev"] == "step").unwrap();
    step.insert("norm".into(), 123.0.into());
    assert!(trace::replay(&mut LatentFake::new(1), &other)
        .unwrap()
        .mismatch
        .is_some());

    let (_, token_lines, _) = render(&mut FakeEngine::default());
    assert_eq!(
        trace::replay(&mut FakeEngine::default(), &token_lines)
            .unwrap()
            .mismatch,
        None
    );

    // Each kind into the other engine: refused, naming both kinds.
    let e = trace::replay(&mut FakeEngine::default(), &latent_lines)
        .unwrap_err()
        .to_string();
    assert_eq!(
        e,
        "the trace is of latent frames, and the fake engine makes codec tokens: replay it with an engine of latent \
         frames"
    );
    let e = trace::replay(&mut LatentFake::new(1), &token_lines)
        .unwrap_err()
        .to_string();
    assert_eq!(
        e,
        "the trace is of codec tokens, and the fake-latent engine makes latent frames: replay it with an engine of \
         codec tokens"
    );
    // A trace written before the header recorded its units is known by its steps.
    let mut old = token_lines.clone();
    old[0].remove("units");
    assert_eq!(trace::replay(&mut FakeEngine::default(), &old).unwrap().mismatch, None);
    let e = trace::replay(&mut LatentFake::new(1), &old).unwrap_err().to_string();
    assert!(
        e.starts_with("the trace is of codec tokens, and the fake-latent engine makes latent frames"),
        "{e}"
    );
}

#[test]
fn a_latent_draw_is_saved_to_a_units_file_and_decoded_from_it() {
    let mut engine = LatentFake::new(1);
    let (_, _, kept) = render(&mut engine);
    let mut file = Vec::new();
    for (chunk, draw, units) in &kept {
        units_file::write_line(&mut file, "fake-latent", *chunk, draw.draw, draw.seed, units).unwrap();
    }
    let text = String::from_utf8(file).unwrap();
    let lines = units_file::parse(&text).unwrap();
    assert_eq!(lines.len(), kept.len());
    for (line, (chunk, draw, units)) in lines.iter().zip(&kept) {
        let json: Value = serde_json::from_str(&line.to_json().to_string()).unwrap();
        assert_eq!(json["format"], UNITS_FORMAT);
        assert_eq!(json["kind"], "latents");
        assert_eq!(json["dim"], u64::from(DIM));
        assert_eq!(json["frames"].as_u64().unwrap() as usize, units.n_frames());
        assert_eq!((line.chunk, line.draw, line.seed), (*chunk, draw.draw, draw.seed));
        // Every latent value comes back as the float that was written.
        assert_eq!(&line.units, units);
        // Decoded from the file, the draw is the audio the render decoded.
        let from_file = line.decode(&mut engine).unwrap();
        let direct = engine.decode(&DecodeRequest::new(units, draw.seed)).unwrap();
        assert_eq!(from_file, direct);
        assert!(!from_file.samples.is_empty());
    }

    // The same file API writes a token engine's draws as the codes format always was.
    let mut tokens = FakeEngine::default();
    let (_, _, kept_codes) = render(&mut tokens);
    let (chunk, draw, units) = &kept_codes[0];
    let mut file = Vec::new();
    units_file::write_line(&mut file, "fake", *chunk, draw.draw, draw.seed, units).unwrap();
    let text = String::from_utf8(file).unwrap();
    let json: Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(json["format"], CODES_FORMAT);
    let codes = units.as_codes().unwrap();
    assert_eq!(json["codebooks"], u64::from(codes.codebooks));
    assert_eq!(json["codes"].as_array().unwrap().len(), codes.frames.len());
    let keys: Vec<&str> = json.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "chunk",
            "codebooks",
            "codes",
            "draw",
            "engine",
            "format",
            "frames",
            "seed"
        ],
        "the codes line has the keys it always had"
    );
    // Read back, the line holds the tokens that were written.
    let codes_line = Line::parse(text.trim()).unwrap();
    assert_eq!(&codes_line.units, units);

    // Each kind into the other engine: refused, naming both kinds.
    let e = lines[0].decode(&mut tokens).unwrap_err().to_string();
    assert!(
        e.contains("the file holds latent frames, and the fake engine decodes codec tokens"),
        "{e}"
    );
    let e = codes_line.decode(&mut engine).unwrap_err().to_string();
    assert!(
        e.contains("the file holds codec tokens, and the fake-latent engine decodes latent frames"),
        "{e}"
    );
    assert_eq!(
        (lines[0].units.kind(), codes_line.units.kind()),
        (UnitKind::Latents, UnitKind::Codes)
    );

    // A damaged line is refused by its line number.
    let short = text.replace("\"frames\":", "\"frames\":1");
    assert!(
        units_file::parse(&short).unwrap_err().starts_with("line 1: "),
        "{short}"
    );
    assert!(units_file::parse("{\"format\": \"ggtts-codes/9\", \"frames\": 0}")
        .unwrap_err()
        .contains("neither"));
}

#[test]
fn the_engine_declares_its_components_and_reports_them_by_name() {
    let mut engine = LatentFake::new(1);
    assert_eq!(engine.component_names(), COMPONENTS);
    assert_eq!(FakeEngine::default().component_names(), &[] as &[&str]);
    let (read, lines, _) = render(&mut engine);
    let measured = read
        .timings
        .expect("timings were measured")
        .components
        .expect("components");
    let (list, batches) = ComponentTimings::report_named(Some(&measured), engine.component_names());
    let steps: u64 = lines
        .iter()
        .filter(|m| m["ev"] == "chunk_end")
        .map(|m| m["frames"].as_u64().unwrap() / u64::from(FRAMES_PER_STEP))
        .sum();
    assert_eq!(list[0]["name"], "lm_step");
    assert_eq!(list[0]["calls"], steps);
    assert_eq!(list[1]["name"], "flow_solve");
    assert_eq!(list[1]["calls"], steps * u64::from(engine.generator.step_evals()));
    assert!(batches.is_null());
    // The talker's fields have nothing to hold: the previous timing version cannot carry this engine's parts.
    assert!(!ggtts_core::components::fits_timing_2(engine.component_names()));
    let v2 = ComponentTimings::report(Some(&measured));
    assert!(v2.as_object().unwrap().values().all(Value::is_null), "{v2}");
    // The trace carries each component's timing line for each draw.
    let stages: Vec<&str> = lines
        .iter()
        .filter(|m| m["ev"] == "timing" && m.contains_key("calls"))
        .map(|m| m["stage"].as_str().unwrap())
        .collect();
    assert!(
        stages.contains(&"lm_step") && stages.contains(&"flow_solve"),
        "{stages:?}"
    );
}
