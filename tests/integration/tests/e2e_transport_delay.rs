//! Transport Delay E2E tests (Issue #237).
//!
//! The block outputs its input from `DelayTime` seconds earlier, interpolated
//! linearly between recorded major time steps, and `InitialOutput` until the
//! simulation has run for `DelayTime`.
use sim_core::diag::codes::E_PARAM_DOMAIN;
use sim_core::geom::{Point, Rect};
use sim_core::ids::{BlockId, LineId};
use sim_core::library::{fill_default_params, spec};
use sim_core::model::{Block, Line, Model, Orientation, PortRef, SolverKind};
use sim_integration::e2e::{assert_close, simulate_model};

fn blk(sid: u32, t: &str, params: &[(&str, &str)]) -> Block {
    let s = spec(t).expect("known type");
    let (w, h) = s.default_size;
    let mut b = Block {
        sid: BlockId(sid),
        block_type: t.into(),
        name: format!("{t}{sid}"),
        position: Rect::from_min_size(Point::new(60.0 * sid as f64, 50.0), w, h),
        orientation: Orientation::Right,
        params: params
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        system: None,
    };
    fill_default_params(&mut b);
    b
}

fn ln(id: u32, src: u32, dst: u32) -> Line {
    Line {
        id: LineId(id),
        src: PortRef {
            block: BlockId(src),
            port: 1,
        },
        points: vec![],
        dst: Some(PortRef {
            block: BlockId(dst),
            port: 1,
        }),
        branches: vec![],
        name: String::new(),
    }
}

/// `source → Transport Delay → Scope` (blocks 1, 2, 3).
fn chain(source: Block, delay: &[(&str, &str)], stop: f64, step: f64) -> Model {
    let mut m = Model::new("transport_delay");
    m.config.stop_time = stop;
    m.config.output_step = step;
    m.root.blocks = vec![
        source,
        blk(2, "TransportDelay", delay),
        blk(3, "Scope", &[]),
    ];
    m.root.lines = vec![ln(1, 1, 2), ln(2, 2, 3)];
    m.next_sid = 4;
    m.next_line_id = 3;
    m
}

fn fixed_step(m: &mut Model, h: f64) {
    m.config.solver = SolverKind::Ode4;
    m.config.fixed_step = Some(h);
}

#[test]
fn a_step_arrives_after_the_delay() {
    let step = blk(1, "Step", &[("Time", "1"), ("Before", "0"), ("After", "1")]);
    let mut m = chain(step, &[("DelayTime", "0.25")], 2.0, 0.01);
    fixed_step(&mut m, 0.01);
    let r = simulate_model(&m).unwrap();
    let expected: Vec<f64> = r
        .time
        .iter()
        .map(|t| if *t < 1.25 - 1e-9 { 0.0 } else { 1.0 })
        .collect();
    assert_close(&r.channels[0].values, &expected, 1e-12);
}

#[test]
fn the_initial_output_is_held_until_the_delay_has_passed() {
    let constant = blk(1, "Constant", &[("Value", "2")]);
    let delay = [("DelayTime", "0.5"), ("InitialOutput", "-1")];
    let r = simulate_model(&chain(constant, &delay, 1.0, 0.25)).unwrap();
    assert_close(&r.channels[0].values, &[-1.0, -1.0, 2.0, 2.0, 2.0], 0.0);
}

#[test]
fn a_zero_delay_passes_the_input_through() {
    let sine = blk(1, "Sin", &[("Amplitude", "1"), ("Frequency", "2")]);
    let r = simulate_model(&chain(sine, &[("DelayTime", "0")], 2.0, 0.05)).unwrap();
    let expected: Vec<f64> = r.time.iter().map(|t| (2.0 * t).sin()).collect();
    assert_close(&r.channels[0].values, &expected, 1e-12);
}

#[test]
fn a_delayed_sine_matches_with_a_variable_step_solver() {
    let sine = blk(1, "Sin", &[("Amplitude", "1"), ("Frequency", "1")]);
    let r = simulate_model(&chain(sine, &[("DelayTime", "0.3")], 5.0, 0.01)).unwrap();
    let expected: Vec<f64> = r
        .time
        .iter()
        .map(|t| if *t < 0.3 { 0.0 } else { (t - 0.3).sin() })
        .collect();
    assert_close(&r.channels[0].values, &expected, 1e-4);
}

/// x' = -x(t - 0.5) with x = 1 before t = 0. Solving by steps gives
/// x = 1 - t on [0, 0.5] and x(1) = 0.5 - 0.375 = 0.125.
#[test]
fn delayed_feedback_matches_the_method_of_steps() {
    for solver in [SolverKind::Auto, SolverKind::Ode4] {
        let mut m = Model::new("delayed_feedback");
        m.config.stop_time = 1.0;
        m.config.output_step = 0.01;
        m.config.solver = solver;
        if solver == SolverKind::Ode4 {
            m.config.fixed_step = Some(0.01);
        }
        m.root.blocks = vec![
            blk(1, "Integrator", &[("InitialCondition", "1")]),
            blk(
                2,
                "TransportDelay",
                &[("DelayTime", "0.5"), ("InitialOutput", "1")],
            ),
            blk(3, "Gain", &[("Gain", "-1")]),
            blk(4, "Scope", &[]),
        ];
        m.root.lines = vec![ln(1, 1, 2), ln(2, 2, 3), ln(3, 3, 1), ln(4, 1, 4)];
        m.next_sid = 5;
        m.next_line_id = 5;
        let r = simulate_model(&m).unwrap_or_else(|e| panic!("{solver:?}: {e}"));
        let x = &r.channels[0].values;
        let at = |t: f64| {
            let i = r.time.iter().position(|v| (v - t).abs() < 1e-9).unwrap();
            x[i]
        };
        assert!((at(0.25) - 0.75).abs() < 1e-6, "{solver:?}: {}", at(0.25));
        assert!((at(0.5) - 0.5).abs() < 1e-6, "{solver:?}: {}", at(0.5));
        assert!((at(1.0) - 0.125).abs() < 1e-4, "{solver:?}: {}", at(1.0));
    }
}

#[test]
fn vector_inputs_are_delayed_element_wise() {
    let constant = blk(1, "Constant", &[("Value", "[1 2 3]")]);
    let delay = [("DelayTime", "0.5"), ("InitialOutput", "[-1 -2 -3]")];
    let r = simulate_model(&chain(constant, &delay, 1.0, 0.5)).unwrap();
    let column = |i: usize| r.channels.iter().map(|c| c.values[i]).collect::<Vec<_>>();
    assert_close(&column(0), &[-1.0, -2.0, -3.0], 0.0);
    assert_close(&column(1), &[1.0, 2.0, 3.0], 0.0);
    assert_close(&column(2), &[1.0, 2.0, 3.0], 0.0);
}

#[test]
fn a_scalar_initial_output_is_expanded_to_the_input_width() {
    let constant = blk(1, "Constant", &[("Value", "[1 2]")]);
    let delay = [("DelayTime", "1"), ("InitialOutput", "7")];
    let r = simulate_model(&chain(constant, &delay, 0.5, 0.5)).unwrap();
    let values: Vec<f64> = r.channels.iter().map(|c| c.values[0]).collect();
    assert_close(&values, &[7.0, 7.0], 0.0);
}

#[test]
fn a_negative_delay_is_a_domain_error() {
    let constant = blk(1, "Constant", &[("Value", "0")]);
    let m = chain(constant, &[("DelayTime", "-0.1")], 1.0, 0.5);
    let err = sim_ir::compile(&m).unwrap_err();
    assert!(
        err.diagnostics
            .iter()
            .any(|d| d.code == E_PARAM_DOMAIN
                && d.message.contains("time delay must be a non-negative")),
        "{:?}",
        err.diagnostics
    );
}

#[test]
fn defaults_match_the_reference() {
    let delay = spec("TransportDelay").unwrap();
    assert_eq!(delay.library, "Continuous");
    let params: Vec<(&str, &str)> = delay.params.iter().map(|p| (p.name, p.default)).collect();
    assert_eq!(params, vec![("DelayTime", "1"), ("InitialOutput", "0")]);
}

#[test]
fn large_absolute_start_keeps_the_initial_output_and_interpolates_distinct_samples() {
    for (start, start_text) in [(1e9, "1000000000"), (-1e9, "-1000000000")] {
        let ramp = blk(
            1,
            "Ramp",
            &[
                ("start", start_text),
                ("slope", "1"),
                ("InitialOutput", "0"),
            ],
        );
        let mut m = chain(
            ramp,
            &[("DelayTime", "0.375"), ("InitialOutput", "-7")],
            start + 1.5,
            0.25,
        );
        m.config.start_time = start;
        let r = simulate_model(&m).unwrap();
        assert_eq!(
            r.time,
            (0..7).map(|i| start + i as f64 * 0.25).collect::<Vec<_>>()
        );
        assert_close(
            &r.channels[0].values,
            &[-7.0, -7.0, 0.125, 0.375, 0.625, 0.875, 1.125],
            1e-12,
        );
    }
}

#[test]
fn tiny_distinct_major_samples_are_not_overwritten_or_snapped() {
    let ramp = blk(
        1,
        "Ramp",
        &[("start", "0"), ("slope", "1e10"), ("InitialOutput", "0")],
    );
    let m = chain(
        ramp,
        &[("DelayTime", "1.5e-10"), ("InitialOutput", "-7")],
        6e-10,
        1e-10,
    );
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0.0, 1e-10, 2e-10, 3e-10, 4e-10, 5e-10, 6e-10]);
    assert_close(
        &r.channels[0].values,
        &[-7.0, -7.0, 0.5, 1.5, 2.5, 3.5, 4.5],
        1e-12,
    );
}

#[test]
fn decimal_start_plus_delay_matches_the_exact_output_tick() {
    let constant = blk(1, "Constant", &[("Value", "2")]);
    let mut m = chain(
        constant,
        &[("DelayTime", "0.2"), ("InitialOutput", "-1")],
        0.4,
        0.1,
    );
    m.config.start_time = 0.1;
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0.1, 0.2, 0.3, 0.4]);
    assert_close(&r.channels[0].values, &[-1.0, -1.0, 2.0, 2.0], 0.0);
}

#[test]
fn delayed_ramp_integral_uses_history_at_minor_solver_stages() {
    // A delayed unit ramp is zero for 0.5 s and then grows linearly.
    // Its integral over a one-second run is 0.5 * 0.5^2 = 0.125.
    for (start, text, solver) in [
        (1e9, "1000000000", SolverKind::Ode4),
        (10.0, "10", SolverKind::Auto),
    ] {
        let ramp = blk(
            1,
            "Ramp",
            &[("start", text), ("slope", "1"), ("InitialOutput", "0")],
        );
        let mut m = chain(ramp, &[("DelayTime", "0.5")], start + 1.0, 0.125);
        m.config.start_time = start;
        m.config.solver = solver;
        m.config.fixed_step = solver.is_fixed_step().then_some(0.125);
        m.root
            .blocks
            .push(blk(4, "Integrator", &[("InitialCondition", "0")]));
        m.root.lines[1] = ln(2, 2, 4);
        m.root.lines.push(ln(3, 4, 3));
        m.next_sid = 5;
        m.next_line_id = 4;
        let r = simulate_model(&m).unwrap();
        let expected: Vec<_> = (0..9)
            .map(|i| 0.5 * (i as f64 * 0.125 - 0.5).max(0.0).powi(2))
            .collect();
        assert_close(&r.channels[0].values, &expected, 1e-7);
    }
}

#[test]
fn generated_history_keeps_neighbors_and_only_replaces_equal_times() {
    let m = chain(
        blk(1, "Constant", &[("Value", "2")]),
        &[("DelayTime", "0.25")],
        2.0,
        0.25,
    );
    let ir = sim_ir::compile(&m).unwrap().ir;
    let code = sim_codegen_py::generate(&ir, &sim_codegen_py::CodegenOptions::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(&code.file_name);
    std::fs::write(&script, &code.source).unwrap();
    let env = sim_runner::discover_python(&sim_runner::RunnerConfig::default()).unwrap();
    let output = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-c")
        .arg(
            r#"
import math, runpy, sys
m = runpy.run_path(sys.argv[1])
record = m['_transport_delay_record']
query = m['_transport_delay']
history = ([], [])
record(history, 0.0, 0.25, 10.0)
record(history, 0.25, 0.25, 20.0)
record(history, 0.25, 0.25, 30.0)
assert len(history[0]) == 2 and history[1] == [10.0, 30.0]
assert query(history, math.nextafter(0.25, -math.inf), 0.25, -7.0) == -7.0
assert query(history, 0.25, 0.25, -7.0) == 10.0
assert query(history, 0.375, 0.25, -7.0) == 20.0
assert query(history, 0.5, 0.25, -7.0) == 30.0
try:
    record(history, 0.125, 0.25, 99.0)
except m['SimulationError']:
    assert history[1] == [10.0, 30.0]
else:
    raise AssertionError('backward history write must be rejected')
# Exercise the production pruning threshold without losing the interpolation bracket.
history = ([], [])
for i in range(2050):
    record(history, i / 4, 0.375, float(i))
assert len(history[0]) < 1100
assert query(history, 2049 / 4, 0.375, -7.0) == 2047.5
"#,
        )
        .arg(script)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn huge_finite_times_and_delay_subtraction_do_not_overflow_history_keys() {
    let constant = blk(1, "Constant", &[("Value", "2")]);
    let mut m = chain(
        constant.clone(),
        &[("DelayTime", "1e307"), ("InitialOutput", "-7")],
        1.1e308,
        1e307,
    );
    m.config.start_time = 1e308;
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![1e308, 1.1e308]);
    assert_close(&r.channels[0].values, &[-7.0, 2.0], 0.0);
    let mut m = chain(
        constant,
        &[("DelayTime", "1.7e308"), ("InitialOutput", "-7")],
        -9e307,
        1e307,
    );
    m.config.start_time = -1e308;
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![-1e308, -9e307]);
    assert_close(&r.channels[0].values, &[-7.0, -7.0], 0.0);
}

#[test]
fn a_positive_delay_smaller_than_clock_ulp_uses_only_committed_history() {
    let ramp = blk(1, "Ramp", &[("start", "1000000000"), ("slope", "1")]);
    let mut m = chain(
        ramp,
        &[("DelayTime", "1e-12"), ("InitialOutput", "-7")],
        1e9 + 0.75,
        0.25,
    );
    m.config.start_time = 1e9;
    let r = simulate_model(&m).unwrap();
    // The delayed query is later than the latest committed history but earlier
    // than the current point; existing last-sample hold must remain in force.
    assert_close(&r.channels[0].values, &[-7.0, 0.0, 0.25, 0.5], 0.0);
}

#[test]
fn rounded_major_tick_keeps_its_exact_delay_threshold_identity() {
    for start in [1e9, -1e9] {
        let constant = blk(1, "Constant", &[("Value", "2")]);
        let mut m = chain(
            constant,
            &[("DelayTime", "0.25000001"), ("InitialOutput", "-7")],
            start + 1.0,
            0.25000001,
        );
        m.config.start_time = start;
        let r = simulate_model(&m).unwrap();
        assert_eq!(
            r.time,
            vec![start, start + 0.25, start + 0.5, start + 0.75, start + 1.0]
        );
        assert_close(&r.channels[0].values, &[-7.0, 2.0, 2.0, 2.0, 2.0], 0.0);
    }
}

#[test]
fn generated_delay_uses_exact_direct_tick_and_clears_segment_context_on_failure() {
    let mut m = chain(
        blk(1, "Constant", &[("Value", "2")]),
        &[("DelayTime", "0.25000001"), ("InitialOutput", "-7")],
        1e9 + 1.0,
        0.25000001,
    );
    m.config.start_time = 1e9;
    let ir = sim_ir::compile(&m).unwrap().ir;
    let code = sim_codegen_py::generate(&ir, &sim_codegen_py::CodegenOptions::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(&code.file_name);
    std::fs::write(&script, &code.source).unwrap();
    let env = sim_runner::discover_python(&sim_runner::RunnerConfig::default()).unwrap();
    let output = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-c")
        .arg(
            r#"
import math, runpy, sys
m = runpy.run_path(sys.argv[1])
g = m['simulate'].__globals__
t = 1e9 + 0.25
assert len(m['major_time_points'](t)[0]) == 3
assert str(m['major_time_points'](t, exact=True)[0][3]) == '100000000025000001/100000000'
history = ([], [])
m['_transport_delay_record'](history, 1e9, .25000001, 2.0)
assert m['_transport_delay'](history, math.nextafter(t, -math.inf), .25000001, -7.0) == -7.0
assert m['_transport_delay'](history, t, .25000001, -7.0) == 2.0
assert m['_transport_delay'](history, math.nextafter(t, math.inf), .25000001, -7.0) == 2.0
# Read-only minor evaluations must not write history.
m['compute_outputs'](1e9, [], [], 1e9)
histories = [value for name, value in g.items() if name.endswith('_HISTORY')]
assert len(histories) == 1 and len(histories[0][0]) == 1
m['_compute_outputs'](t, [], [], 1e9, False)
assert len(histories[0][0]) == 1
# Inject a failure to ensure no stale context remains for future direct calls.
def fail(*args):
    assert 0 < len(g['_DELAY_TIME_KEYS']) <= 2
    raise RuntimeError('test failure')
g['compute_outputs'] = fail
try:
    m['simulate']()
except RuntimeError as exc:
    assert str(exc) == 'test failure'
else:
    raise AssertionError('expected injected failure')
assert not g['_DELAY_TIME_KEYS']
"#,
        )
        .arg(script)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn delay_uses_exact_coincident_pulse_edge_and_output_tick() {
    let pulse = blk(
        1,
        "DiscretePulseGenerator",
        &[
            ("Amplitude", "2"),
            ("Period", "1.00000004"),
            ("PulseWidth", "25"),
            ("PhaseDelay", "1000000000"),
        ],
    );
    let mut m = chain(
        pulse,
        &[("DelayTime", "0.25000001"), ("InitialOutput", "-7")],
        1e9 + 1.0,
        0.25000001,
    );
    m.config.start_time = 1e9;
    let r = simulate_model(&m).unwrap();
    assert_eq!(
        r.time,
        vec![1e9, 1e9 + 0.25, 1e9 + 0.5, 1e9 + 0.75, 1e9 + 1.0]
    );
    // At the third exact output tick, the target time equals the first fall.
    assert_close(&r.channels[0].values, &[-7.0, 2.0, 0.0, 0.0, 0.0], 0.0);
}

#[test]
fn delay_duration_uses_compiler_decimal_at_cross_language_rounding_tie() {
    let delay = [("DelayTime", "270323614415810.63"), ("InitialOutput", "-7")];
    let m = chain(
        blk(1, "Constant", &[("Value", "2")]),
        &delay,
        4e14,
        135161807207905.31,
    );
    let r = simulate_model(&m).unwrap();
    // The second exact tick ends in .62 and rounds to the same f64 as the
    // declared delay (.63). It is still before the delay threshold.
    assert_eq!(
        r.time,
        vec![0.0, 135161807207905.31, 270323614415810.63, 4e14]
    );
    assert_close(&r.channels[0].values, &[-7.0, -7.0, -7.0, 2.0], 0.0);
}
