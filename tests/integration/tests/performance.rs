//! Performance benchmark for a synthetic 1000-block model (issue #102).
//!
//! The model has 1,000 blocks and 1,000 signal lines: a Constant feeds a chain
//! of 998 Gain blocks, and the last Gain feeds both inputs of a Scope.
//! Measurements use the median of a few runs after a warm-up. The limits are
//! deliberately loose so that a busy CI runner does not fail on noise; they
//! catch order-of-magnitude regressions.
//!
//! Run locally with:
//! `cargo test -p sim_integration --test performance -- --nocapture`

use sim_codegen_py::{generate, CodegenOptions};
use sim_core::geom::Point;
use sim_core::ids::{BlockId, LineId};
use sim_core::library::new_block;
use sim_core::model::{Line, Model, PortRef};
use sim_core::path::SystemPath;
use sim_gui::canvas::controller::CanvasController;
use sim_gui::canvas::route_cache::RouteCache;
use sim_gui::canvas::view::ScreenPos;
use sim_gui::canvas::widget::CanvasWidget;
use sim_runner::{discover_python, load_results, run_blocking, RunStatus, RunnerConfig};
use std::hint::black_box;
use std::time::{Duration, Instant};

/// Gain blocks in the chain. With one Constant and one Scope this gives
/// 1,000 blocks and 1,000 lines.
const GAINS: usize = 998;
/// Columns of the snake layout used to place the blocks on the canvas.
const COLUMNS: usize = 40;

/// Goal for one GUI frame (60 fps).
const FRAME_TARGET: Duration = Duration::from_millis(16);
/// Goal for compiling the model.
const COMPILE_TARGET: Duration = Duration::from_millis(100);
/// Goal for generating the Python source.
const GENERATE_TARGET: Duration = Duration::from_millis(100);
/// Goal for running the generated Python (includes interpreter start-up).
const RUN_TARGET: Duration = Duration::from_secs(5);

/// Regression guard for one GUI frame. Far above the goal to absorb CI noise.
const FRAME_LIMIT: Duration = Duration::from_millis(500);
/// Regression guard for compiling the model.
const COMPILE_LIMIT: Duration = Duration::from_secs(5);
/// Regression guard for generating the Python source.
const GENERATE_LIMIT: Duration = Duration::from_secs(5);
/// Regression guard for running the generated Python.
const RUN_LIMIT: Duration = Duration::from_secs(120);

fn port(block: u32, port: u32) -> PortRef {
    PortRef {
        block: BlockId(block),
        port,
    }
}

fn line(id: u32, src: u32, dst: (u32, u32)) -> Line {
    Line {
        id: LineId(id),
        src: port(src, 1),
        points: vec![],
        dst: Some(port(dst.0, dst.1)),
        branches: vec![],
        name: String::new(),
    }
}

/// Top-left corner of block `index` in a snake layout.
fn grid_position(index: usize) -> Point {
    let column = index % COLUMNS;
    let row = index / COLUMNS;
    let column = if row.is_multiple_of(2) {
        column
    } else {
        COLUMNS - 1 - column
    };
    Point::new(40.0 + column as f64 * 80.0, 40.0 + row as f64 * 70.0)
}

/// Builds the synthetic model: Constant -> 998 x Gain -> 2-input Scope.
fn synthetic_model() -> Model {
    let mut model = Model::new("performance_1000_blocks");
    model.config.stop_time = 1.0;
    model.config.output_step = 1.0;

    let constant = new_block(&model.root, "Constant", BlockId(1), grid_position(0))
        .expect("Constant is a known block");
    model.root.blocks.push(constant);

    for i in 0..GAINS {
        let sid = (i + 2) as u32;
        let block = new_block(&model.root, "Gain", BlockId(sid), grid_position(i + 1))
            .expect("Gain is a known block");
        model.root.blocks.push(block);
    }

    let scope_sid = (GAINS + 2) as u32;
    let mut scope = new_block(
        &model.root,
        "Scope",
        BlockId(scope_sid),
        grid_position(GAINS + 1),
    )
    .expect("Scope is a known block");
    scope.params.insert("NumInputPorts".into(), "2".into());
    model.root.blocks.push(scope);

    let mut lines = Vec::with_capacity(GAINS + 2);
    lines.push(line(1, 1, (2, 1)));
    for i in 0..GAINS - 1 {
        let src = (i + 2) as u32;
        lines.push(line(src, src, (src + 1, 1)));
    }
    // The last Gain fans out to both Scope inputs, which gives exactly as many
    // lines as blocks.
    let last_gain = (GAINS + 1) as u32;
    lines.push(line((GAINS + 1) as u32, last_gain, (scope_sid, 1)));
    lines.push(line((GAINS + 2) as u32, last_gain, (scope_sid, 2)));
    model.root.lines = lines;

    model.next_sid = model.max_sid() + 1;
    model.next_line_id = model.max_line_id() + 1;
    model
}

fn median(mut samples: Vec<Duration>) -> Duration {
    assert!(!samples.is_empty(), "no samples were taken");
    samples.sort_unstable();
    samples[samples.len() / 2]
}

fn millis(d: Duration) -> f64 {
    d.as_secs_f64() * 1_000.0
}

fn report(name: &str, target: Duration, measured: Duration) {
    println!(
        "{name}: {:.2} ms (goal {:.2} ms)",
        millis(measured),
        millis(target)
    );
}

/// Runs one headless egui frame of the canvas, optionally with cached routes.
fn gui_frame(
    ctx: &egui::Context,
    model: &Model,
    path: &SystemPath,
    controller: &mut CanvasController,
    hover: &mut Option<ScreenPos>,
    mut cache: Option<&mut RouteCache>,
) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 720.0),
        )),
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        let _ = CanvasWidget {
            model,
            path,
            controller,
            hover_pos: hover,
            routes: cache.as_deref_mut().map(|cache| (cache, 0)),
            display_values: None,
        }
        .show(ui);
    });
    // No renderer consumes the texture uploads in this headless benchmark.
    output.textures_delta.clear();
}

#[test]
fn synthetic_1000_block_model() {
    let model = synthetic_model();
    assert_eq!(model.root.blocks.len(), GAINS + 2);
    assert_eq!(model.root.lines.len(), GAINS + 2);

    // Compile.
    let compiled = sim_ir::compile(&model)
        .unwrap_or_else(|failure| panic!("compile failed: {:?}", failure.diagnostics));
    for _ in 0..2 {
        black_box(sim_ir::compile(&model).expect("warm-up compile"));
    }
    let mut samples = Vec::with_capacity(5);
    for _ in 0..5 {
        let start = Instant::now();
        let result = sim_ir::compile(&model).expect("compile");
        samples.push(start.elapsed());
        black_box(result);
    }
    let compile = median(samples);
    report("compile", COMPILE_TARGET, compile);
    assert!(
        compile < COMPILE_LIMIT,
        "compile took {:.2} ms, over the {:.2} ms limit",
        millis(compile),
        millis(COMPILE_LIMIT)
    );

    // Generate Python.
    for _ in 0..2 {
        black_box(generate(&compiled.ir, &CodegenOptions::default()).expect("warm-up generate"));
    }
    let mut samples = Vec::with_capacity(5);
    for _ in 0..5 {
        let start = Instant::now();
        let code = generate(&compiled.ir, &CodegenOptions::default()).expect("generate");
        samples.push(start.elapsed());
        black_box(code);
    }
    let generate_time = median(samples);
    report("generate", GENERATE_TARGET, generate_time);
    assert!(
        generate_time < GENERATE_LIMIT,
        "generate took {:.2} ms, over the {:.2} ms limit",
        millis(generate_time),
        millis(GENERATE_LIMIT)
    );

    // One GUI frame with routes cached between frames (the normal path).
    let ctx = egui::Context::default();
    sim_gui::theme::apply(&ctx);
    let path = SystemPath::root();
    let mut controller = CanvasController::new();
    let mut hover = None;
    let mut cache = RouteCache::new();
    black_box(cache.routes(0, &path, &model.root));
    for _ in 0..2 {
        gui_frame(
            &ctx,
            &model,
            &path,
            &mut controller,
            &mut hover,
            Some(&mut cache),
        );
    }
    let mut samples = Vec::with_capacity(5);
    for _ in 0..5 {
        let start = Instant::now();
        gui_frame(
            &ctx,
            &model,
            &path,
            &mut controller,
            &mut hover,
            Some(&mut cache),
        );
        samples.push(start.elapsed());
    }
    let frame = median(samples);
    report("gui frame (cached routes)", FRAME_TARGET, frame);
    assert!(
        frame < FRAME_LIMIT,
        "one GUI frame took {:.2} ms, over the {:.2} ms limit",
        millis(frame),
        millis(FRAME_LIMIT)
    );

    // The same frame without a route cache, to show the routing cost.
    let mut samples = Vec::with_capacity(3);
    for _ in 0..3 {
        let start = Instant::now();
        gui_frame(&ctx, &model, &path, &mut controller, &mut hover, None);
        samples.push(start.elapsed());
    }
    report(
        "gui frame (routes recomputed)",
        FRAME_TARGET,
        median(samples),
    );

    // Run the generated Python end to end.
    let code = generate(&compiled.ir, &CodegenOptions::default()).expect("generate");
    let dir = tempfile::tempdir().expect("tempdir");
    let script = dir.path().join(&code.file_name);
    std::fs::write(&script, &code.source).expect("write generated script");
    let python = discover_python(&RunnerConfig::default()).expect("find python");
    let start = Instant::now();
    let outcome =
        run_blocking(&python, &script, dir.path(), Some(RUN_LIMIT)).expect("run generated python");
    let results = load_results(dir.path()).expect("read results");
    let run = start.elapsed();
    assert!(
        matches!(outcome.status, RunStatus::Succeeded),
        "python failed: {:?}",
        outcome.stderr
    );
    report("python run", RUN_TARGET, run);
    assert!(
        run < RUN_LIMIT,
        "python run took {:.2} ms, over the {:.2} ms limit",
        millis(run),
        millis(RUN_LIMIT)
    );
    assert_eq!(results.channels.len(), 2, "expected two Scope channels");
    assert!(
        results.channels[0]
            .values
            .iter()
            .chain(results.channels[1].values.iter())
            .all(|value| (value - 1.0).abs() < 1e-12),
        "the constant did not pass through the gain chain: {:?}",
        results.channels[0].values
    );
}
