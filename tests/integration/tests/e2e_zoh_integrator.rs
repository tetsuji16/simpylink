//! ZOH must hold its sampled input throughout continuous solver stages (#201).
use sim_core::model::SolverKind;
use sim_integration::e2e::{assert_close, simulate_model};
use sim_integration::load_fixture;

/// Compares the integrated sine samples and held outputs against their analytic values.
fn check_integral(solver: SolverKind, output_step: f64, tolerance: f64) {
    let mut model = load_fixture("zoh_integrator");
    model.config.solver = solver;
    model.config.fixed_step = solver.is_fixed_step().then_some(0.5);
    model.config.output_step = output_step;
    let results = simulate_model(&model).unwrap();
    let expected: Vec<f64> = results
        .time
        .iter()
        .map(|&t| {
            (0..4)
                .map(|k| {
                    let start = k as f64 * 0.5;
                    start.sin() * (t - start).clamp(0.0, 0.5)
                })
                .sum()
        })
        .collect();
    assert_close(&results.channels[0].values, &expected, tolerance);
    let held: Vec<f64> = results
        .time
        .iter()
        .map(|&t| ((t / 0.5).floor() * 0.5).sin())
        .collect();
    assert_close(&results.channels[1].values, &held, 1e-12);
    let final_value = 0.5 * (0.0_f64.sin() + 0.5_f64.sin() + 1.0_f64.sin() + 1.5_f64.sin());
    assert!((results.channels[0].values.last().unwrap() - final_value).abs() <= tolerance);
}

/// RK4 must integrate one constant held value over each sample interval.
#[test]
fn rk4_integrates_the_held_samples() {
    check_integral(SolverKind::Ode4, 0.5, 1e-9);
}

/// Adaptive solver stages must use the same stored samples as fixed steps.
#[test]
fn adaptive_solver_integrates_the_held_samples() {
    check_integral(SolverKind::Auto, 0.5, 1e-6);
}

/// Extra output times must neither resample the input nor alter the integral.
#[test]
fn output_times_between_sample_hits_preserve_the_hold() {
    check_integral(SolverKind::Ode4, 0.125, 1e-9);
    check_integral(SolverKind::Auto, 0.125, 1e-6);
}

/// The first solver stage must retain the ZOH sample taken before delay updates.
#[test]
fn simultaneous_delay_updates_do_not_change_the_sampled_input() {
    for solver in [SolverKind::Ode4, SolverKind::Auto] {
        let mut model = load_fixture("zoh_integrator");
        model.config.solver = solver;
        model.config.fixed_step = solver.is_fixed_step().then_some(0.5);
        let source = model.root.blocks.first_mut().unwrap();
        source.block_type = "UnitDelay".into();
        source.params = std::collections::BTreeMap::from([
            ("InitialCondition".into(), "1".into()),
            ("SampleTime".into(), "0.5".into()),
        ]);
        let results = simulate_model(&model).unwrap();
        // ZOH samples the delay's old output (1) before both states update at t=0.
        assert_close(
            &results.channels[0].values,
            &[0.0, 0.5, 0.5, 0.5, 0.5],
            1e-6,
        );
        assert_close(
            &results.channels[1].values,
            &[1.0, 0.0, 0.0, 0.0, 0.0],
            1e-12,
        );
    }
}

/// A major output at a large absolute time is not necessarily a sample hit.
/// A quarter-second and one-eighth offset make every expected tick exact in binary.
#[test]
fn large_start_zoh_uses_only_its_scheduled_rate() {
    let start = 1_000_000_000.0;
    for solver in [SolverKind::Ode4, SolverKind::Auto] {
        for (sample_time, hit_offsets) in [
            ("0.5", vec![0.0, 0.5, 1.0]),
            ("[0.375, 0.125]", vec![0.25, 0.625, 1.0]),
        ] {
            let mut model = load_fixture("zoh_integrator");
            model.config.start_time = start;
            model.config.stop_time = start + 1.0;
            model.config.solver = solver;
            model.config.fixed_step = solver.is_fixed_step().then_some(0.125);
            model.config.output_step = 0.25;
            model.root.blocks[1]
                .params
                .insert("SampleTime".into(), sample_time.into());
            let results = simulate_model(&model).unwrap();
            let expected_times = [0.0, 0.25, 0.5, 0.75, 1.0];
            assert_eq!(results.time, expected_times.map(|dt| start + dt));
            for (i, dt) in expected_times.iter().copied().enumerate() {
                let mut held = 0.0;
                let mut area = 0.0;
                let mut prev = 0.0;
                for hit in hit_offsets.iter().copied().filter(|hit| *hit <= dt) {
                    area += held * (hit - prev);
                    held = (start + hit).sin();
                    prev = hit;
                }
                area += held * (dt - prev);
                assert!(
                    (results.channels[1].values[i] - held).abs() < 1e-12,
                    "{solver:?}, {sample_time}, dt={dt}: held {} != {held}",
                    results.channels[1].values[i]
                );
                assert!(
                    (results.channels[0].values[i] - area).abs() < 1e-6,
                    "{solver:?}, {sample_time}, dt={dt}: area {} != {area}",
                    results.channels[0].values[i]
                );
            }
        }
    }
}

/// In a cascade an upstream hit alone must not resample the downstream hold,
/// and at a shared hit downstream sees the newly sampled upstream output.
#[test]
fn distinct_zoh_rates_sample_only_their_own_hits() {
    use sim_core::ids::{BlockId, LineId};
    let mut m = load_fixture("zoh_integrator");
    let start = 1_000_000_000.0;
    m.config.start_time = start;
    m.config.stop_time = start + 1.0;
    m.config.output_step = 0.125;
    m.config.fixed_step = Some(0.125);
    let mut second = m.root.blocks[1].clone();
    second.sid = BlockId(5);
    second.name = "Offset hold".to_owned();
    second
        .params
        .insert("SampleTime".into(), "[0.375, 0.125]".into());
    m.root.blocks.push(second);
    let mut link = m.root.lines[1].clone();
    link.id = LineId(5);
    link.dst.as_mut().unwrap().block = BlockId(5);
    for wire in &mut m.root.lines {
        if wire.src.block == BlockId(2) {
            wire.src.block = BlockId(5);
        }
    }
    m.root.lines.push(link);
    m.next_sid = 6;
    m.next_line_id = 6;
    let r = simulate_model(&m).unwrap();
    let a = start.sin();
    let b = (start + 0.5).sin();
    let c = (start + 1.0).sin();
    assert_eq!(
        r.time,
        (0..=8)
            .map(|i| start + f64::from(i) / 8.0)
            .collect::<Vec<_>>()
    );
    assert_close(
        &r.channels[1].values,
        &[0.0, 0.0, a, a, a, b, b, b, c],
        1e-12,
    );
}

/// Legacy four-argument calls use the scheduler's emitted floats, without
/// enumerating the time horizon. Query-only grids enforce the same collisions.
#[test]
fn direct_outputs_lookup_is_bounded_and_matches_rounded_ticks() {
    let mut model = load_fixture("zoh_integrator");
    model.config.solver = SolverKind::Auto;
    model.config.fixed_step = None;
    model.root.blocks[1]
        .params
        .insert("SampleTime".into(), "0.10000000000000002".into());
    let ir = sim_ir::compile(&model).unwrap().ir;
    let code = sim_codegen_py::generate(&ir, &Default::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("large_horizon.py");
    std::fs::write(&path, code.source).unwrap();
    let env = sim_runner::discover_python(&Default::default()).unwrap();
    let check = r#"
import runpy, sys, math
import numpy as np
from fractions import Fraction
m = runpy.run_path(sys.argv[1])
f = m['compute_outputs']
g = f.__globals__
g['STOP_TIME'] = 1e9
def bounded_range(*args):
    r = range(*args)
    assert len(r) <= 4, 'direct call scanned the schedule'
    return r
g['range'] = bounded_range
t = float(3 * Fraction('0.10000000000000002'))
assert Fraction(str(t)) != 3 * Fraction('0.10000000000000002')
x, d = np.array(g['X0']), np.array([42.])
held = lambda t, start: g['log_values'](f(t, x, d, start))[1]
assert abs(held(t, t) - math.sin(t)) < 1e-12
for q in [math.nextafter(t, math.inf), math.nextafter(t, -math.inf)]:
    assert held(q, q) == 42.
assert held(t, 0.) == 42.
g.update(START_TIME=1e9, STOP_TIME=1e9 + 1., DISCRETE_RATES=[(1e-8, 0.)])
try:
    held(1e9, 1e9)
except g['SimulationError'] as err:
    assert 'distinct major times' in str(err)
else:
    raise AssertionError('unrepresentable ticks were conflated')
"#;
    let out = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-c")
        .arg(check)
        .arg(path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
