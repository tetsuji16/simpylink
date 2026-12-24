//! #171: Pulse Generator (time based) and Ramp.
use sim_core::model::Model;
use sim_integration::e2e::{assert_close, simulate_model};
use sim_integration::load_fixture;

fn set(m: &mut Model, block_type: &str, k: &str, v: &str) {
    for b in m
        .root
        .blocks
        .iter_mut()
        .filter(|b| b.block_type == block_type)
    {
        b.params.insert(k.into(), v.into());
    }
}

fn codes(m: &Model) -> Vec<String> {
    sim_ir::compile(m)
        .err()
        .map(|f| f.diagnostics.into_iter().map(|d| d.code).collect())
        .unwrap_or_default()
}

#[test]
fn pulse_and_ramp_match_the_expected_values() {
    let r = simulate_model(&load_fixture("pulse_ramp")).unwrap();
    assert_close(
        &r.channels[0].values,
        &[
            0.0, 2.0, 2.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 2.0,
        ],
        0.0,
    );
    // Area of the pulses [0.1, 0.35] and [1.1, 1.2].
    assert!(
        (r.channels[1].values[12] - 0.7).abs() <= 1e-9,
        "{:?}",
        r.channels[1].values
    );
    let ramp = &r.channels[2].values;
    assert_close(&[ramp[0], ramp[5], ramp[10]], &[1.0, 1.0, 2.0], 1e-12);
    assert!(
        (r.channels[3].values[10] - 1.25).abs() <= 1e-8,
        "{:?}",
        r.channels[3].values
    );
}

#[test]
fn pulse_edges_are_breakpoints() {
    let ir = sim_ir::compile(&load_fixture("pulse_ramp")).unwrap().ir;
    assert_eq!(ir.breakpoints, vec![0.1, 0.35, 0.5, 1.1]);
}

#[test]
fn invalid_pulse_settings_are_rejected() {
    for width in ["0", "100"] {
        let mut m = load_fixture("pulse_ramp");
        set(&mut m, "DiscretePulseGenerator", "PulseWidth", width);
        assert!(codes(&m).contains(&"E_PARAM_DOMAIN".to_string()), "{width}");
    }
    let mut m = load_fixture("pulse_ramp");
    set(
        &mut m,
        "DiscretePulseGenerator",
        "PulseType",
        "Sample based",
    );
    assert!(codes(&m).contains(&"E_UNSUPPORTED_FEATURE".to_string()));
}

#[test]
fn too_many_pulse_edges_are_rejected() {
    let mut m = load_fixture("pulse_ramp");
    set(&mut m, "DiscretePulseGenerator", "Period", "1e-6");
    assert!(codes(&m).contains(&"E_UNSUPPORTED_FEATURE".to_string()));
}

fn pulse_only(
    start: f64,
    stop: f64,
    output_step: f64,
    delay: &str,
    period: &str,
    width: &str,
) -> Model {
    let mut m = load_fixture("pulse_ramp");
    m.root.blocks.retain(|b| b.sid.0 == 1 || b.sid.0 == 5);
    m.root.lines.retain(|l| l.id.0 == 1);
    m.root.lines[0].branches.clear();
    set(&mut m, "Scope", "NumInputPorts", "1");
    set(&mut m, "DiscretePulseGenerator", "PhaseDelay", delay);
    set(&mut m, "DiscretePulseGenerator", "Period", period);
    set(&mut m, "DiscretePulseGenerator", "PulseWidth", width);
    m.config.start_time = start;
    m.config.stop_time = stop;
    m.config.output_step = output_step;
    m
}

#[test]
fn pulse_values_at_large_start_are_not_flattened_by_time_tolerance() {
    let m = pulse_only(1e9, 1e9 + 0.75, 0.25, "1000000000", "0.5", "50");
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![1e9, 1e9 + 0.25, 1e9 + 0.5, 1e9 + 0.75]);
    assert_close(&r.channels[0].values, &[2.0, 0.0, 2.0, 0.0], 0.0);
}

#[test]
fn decimal_width_fall_matches_output_tick() {
    let m = pulse_only(10.0, 11.0, 0.1, "10", "100", "0.7");
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time[7], 10.7);
    assert_close(
        &r.channels[0].values,
        &[2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 0.0, 0.0, 0.0, 0.0],
        0.0,
    );
}

#[test]
fn huge_finite_horizon_does_not_evaluate_out_of_range_future_edges() {
    let m = pulse_only(1e308, 1.1e308, 1e307, "1e308", "1.7e308", "50");
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![1e308, 1.1e308]);
    assert_close(&r.channels[0].values, &[2.0, 2.0], 0.0);
}

#[test]
fn exact_decimal_pulse_edges_align_with_decimal_output_grid() {
    let m = pulse_only(0.0, 0.6, 0.1, "0", "0.3", "50");
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6]);
    assert_close(
        &r.channels[0].values,
        &[2.0, 2.0, 0.0, 2.0, 2.0, 0.0, 2.0],
        0.0,
    );
}

#[test]
fn pulse_neighbors_are_right_continuous_in_generated_compute_outputs() {
    let m = pulse_only(10.0, 11.0, 0.1, "10", "100", "0.7");
    let ir = sim_ir::compile(&m).unwrap().ir;
    let code = sim_codegen_py::generate(&ir, &sim_codegen_py::CodegenOptions::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(&code.file_name);
    std::fs::write(&script, &code.source).unwrap();
    let env = sim_runner::discover_python(&sim_runner::RunnerConfig::default()).unwrap();
    let result = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-c")
        .arg(
            r#"
import math, runpy, sys
m = runpy.run_path(sys.argv[1])
f = m['compute_outputs']
for edge, expected in [(10.0, [0.0, 2.0, 2.0]), (10.7, [2.0, 0.0, 0.0])]:
    times = [math.nextafter(edge, -math.inf), edge, math.nextafter(edge, math.inf)]
    actual = [f(t, [], [], t)['pulse_generator_1'] for t in times]
    assert actual == expected, (times, actual, expected)
"#,
        )
        .arg(script)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn large_start_pulse_integrator_accumulates_exact_high_intervals() {
    let mut m = load_fixture("pulse_ramp");
    m.config.start_time = 1e9;
    m.config.stop_time = 1e9 + 1.0;
    m.config.output_step = 0.125;
    m.config.solver = sim_core::model::SolverKind::Ode4;
    m.config.fixed_step = Some(0.125);
    set(&mut m, "DiscretePulseGenerator", "PhaseDelay", "1000000000");
    set(&mut m, "DiscretePulseGenerator", "Period", "0.5");
    set(&mut m, "DiscretePulseGenerator", "PulseWidth", "50");
    let r = simulate_model(&m).unwrap();
    assert_close(
        &r.channels[1].values,
        &[0.0, 0.25, 0.5, 0.5, 0.5, 0.75, 1.0, 1.0, 1.0],
        1e-9,
    );
}

#[test]
fn edges_after_stop_that_round_back_to_stop_do_not_switch_state() {
    for (delay, origin) in [("1000000000", 1e9), ("-1000000000", -1e9)] {
        // The next rise is at origin + 1.00000001, outside this horizon.
        let m = pulse_only(origin + 0.75, origin + 1.0, 0.25, delay, "1.00000001", "50");
        let r = simulate_model(&m).unwrap();
        assert_eq!(r.time, vec![origin + 0.75, origin + 1.0]);
        assert_close(&r.channels[0].values, &[0.0, 0.0], 0.0);
        // The fall at origin + 0.500000005 is likewise outside.
        let m = pulse_only(origin + 0.25, origin + 0.5, 0.25, delay, "1.00000001", "50");
        let r = simulate_model(&m).unwrap();
        assert_eq!(r.time, vec![origin + 0.25, origin + 0.5]);
        assert_close(&r.channels[0].values, &[2.0, 2.0], 0.0);
    }
}

#[test]
fn initial_state_is_computed_before_rounding_prior_edges() {
    for (delay, origin) in [("1000000000", 1e9), ("-1000000000", -1e9)] {
        // The fall occurred just before the configured start.
        let m = pulse_only(origin + 0.5, origin + 0.75, 0.25, delay, "0.99999999", "50");
        let r = simulate_model(&m).unwrap();
        assert_close(&r.channels[0].values, &[0.0, 0.0], 0.0);
        // The next rise occurred just before the configured start.
        let m = pulse_only(origin + 1.0, origin + 1.25, 0.25, delay, "0.99999999", "50");
        let r = simulate_model(&m).unwrap();
        assert_close(&r.channels[0].values, &[2.0, 2.0], 0.0);
    }
}

#[test]
fn pulse_at_cross_language_decimal_tie_uses_one_grid_identity() {
    // Rust prints the binary value ending in .625 as .63, Python as .62.
    // The compiler's exact decimal phase and output clock must be identical.
    for (start, delay) in [
        (270323614415810.63, "270323614415810.63"),
        (-270323614415810.63, "-270323614415810.63"),
    ] {
        for solver in [
            sim_core::model::SolverKind::Auto,
            sim_core::model::SolverKind::Ode4,
        ] {
            let mut m = pulse_only(
                start,
                start + 100000000.0,
                50000000.0,
                delay,
                "100000000",
                "50",
            );
            m.config.solver = solver;
            m.config.fixed_step = solver.is_fixed_step().then_some(50000000.0);
            let r = simulate_model(&m).unwrap();
            assert_eq!(r.time, vec![start, start + 50000000.0, start + 100000000.0]);
            assert_close(&r.channels[0].values, &[2.0, 0.0, 2.0], 0.0);
        }
    }
}
