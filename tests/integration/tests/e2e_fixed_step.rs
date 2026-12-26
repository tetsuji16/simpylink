//! Fixed-step solver E2E tests (Issue #159 §H/§I).
use sim_core::model::{Model, SolverKind};
use sim_integration::e2e::{assert_close, simulate_model};
use sim_integration::load_fixture;

/// first_order_lag (dx/dt = 1 - x, x(0) = 0) at stop 2 with h = 0.5.
fn lag(solver: SolverKind) -> Model {
    let mut m = load_fixture("first_order_lag");
    m.config.stop_time = 2.0;
    m.config.output_step = 0.5;
    m.config.solver = solver;
    m.config.fixed_step = Some(0.5);
    m
}

#[test]
fn fixed_step_solvers_match_the_design_table() {
    let cases: [(SolverKind, [f64; 4]); 5] = [
        (SolverKind::Ode1, [0.5, 0.75, 0.875, 0.9375]),
        (
            SolverKind::Ode2,
            [0.375, 0.609375, 0.755859375, 0.847412109375],
        ),
        (
            SolverKind::Ode3,
            [
                0.3958333333333333,
                0.6349826388888888,
                0.779468677662037,
                0.8667623260874807,
            ],
        ),
        (
            SolverKind::Ode4,
            [
                0.39322916666666663,
                0.6318291558159722,
                0.7766046700654207,
                0.8644502294928204,
            ],
        ),
        (
            SolverKind::Ode5,
            [
                0.3934635416666667,
                0.6321135247124567,
                0.7768634402103601,
                0.8646595413005078,
            ],
        ),
    ];
    for (solver, v) in cases {
        let r = simulate_model(&lag(solver)).unwrap_or_else(|e| panic!("{solver:?}: {e}"));
        assert_close(&r.time, &[0.0, 0.5, 1.0, 1.5, 2.0], 1e-12);
        assert_close(&r.channels[0].values, &[0.0, v[0], v[1], v[2], v[3]], 1e-12);
    }
}

#[test]
fn rk4_tenth_step_matches_original_design_oracle_without_adaptive_solver() {
    // Issue #99: x'=1-x, x(0)=0, h=1/10, ten steps. The exact
    // stability polynomial yields q=72387/80000 for 1-x, independently
    // of the implementation's Butcher table: x(1)=1-q^10.
    let mut m = lag(SolverKind::Ode4);
    m.config.stop_time = 1.0;
    m.config.output_step = 1.0;
    m.config.fixed_step = Some(0.1);
    let q = 72387.0_f64 / 80000.0;
    let expected = 1.0 - q.powi(10);
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0.0, 1.0]);
    assert_close(&r.channels[0].values, &[0.0, expected], 1e-12);

    // A single output interval still takes exactly ten fixed steps; the
    // adaptive solver must not be invoked. Probe the actual emitted Python.
    let ir = sim_ir::compile(&m).unwrap().ir;
    let code = sim_codegen_py::generate(&ir, &Default::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(&code.file_name);
    std::fs::write(&script, &code.source).unwrap();
    let env = sim_runner::discover_python(&Default::default()).unwrap();
    let output = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-c")
        .arg(
            r#"
import runpy, sys
from fractions import Fraction
m = runpy.run_path(sys.argv[1])
g = m['simulate'].__globals__
def forbidden(*args, **kwargs):
    raise AssertionError('fixed-step simulation called adaptive solve_ivp')
g['solve_ivp'] = forbidden
steps = []
fixed = g['fixed_step']
def observed(fun, t, h, x, method):
    steps.append((t, h, method))
    return fixed(fun, t, h, x, method)
g['fixed_step'] = observed
times, values = m['simulate']()
assert list(times) == [0.0, 1.0], times
assert len(steps) == 10, steps
assert all(abs(t-i/10) < 1e-15 and abs(h-0.1) < 1e-15 and method == 'ode4'
           for i,(t,h,method) in enumerate(steps)), steps
assert abs(values[-1,0] - float(1-Fraction(72387,80000)**10)) < 1e-12, values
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
fn discrete_solver_matches_the_variable_step_values() {
    let auto = simulate_model(&load_fixture("accumulator")).unwrap();
    let mut m = load_fixture("accumulator");
    m.config.solver = SolverKind::FixedDiscrete;
    let disc = simulate_model(&m).unwrap();
    assert_close(&disc.time, &auto.time, 1e-12);
    for (a, b) in disc.channels.iter().zip(&auto.channels) {
        assert_close(&a.values, &b.values, 1e-12);
    }
    assert_close(
        &disc.channels[0].values,
        &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0],
        1e-12,
    );
}

#[test]
fn auto_step_uses_fifty_steps_without_discrete_rates() {
    let mut m = load_fixture("first_order_lag");
    m.config.solver = SolverKind::Ode4;
    let ir = sim_ir::compile(&m).unwrap().ir;
    assert_eq!(ir.config.fixed_step, Some(0.02));
}

#[test]
fn decimal_step_equal_to_span_executes_one_full_interval() {
    let mut m = sim_integration::load_fixture("first_order_lag");
    m.config.start_time = 0.1;
    m.config.stop_time = 0.3;
    m.config.output_step = 0.2;
    m.config.fixed_step = Some(0.2);
    m.config.solver = sim_core::model::SolverKind::Ode4;
    let r = sim_integration::e2e::simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0.1, 0.3]);
    assert!(r
        .channels
        .iter()
        .all(|c| c.values.iter().all(|v| v.is_finite())));
}

#[test]
fn automatic_span_grid_does_not_create_a_rounded_terminal_sliver() {
    let mut m = load_fixture("first_order_lag");
    m.config.start_time = 2.9821037503698467;
    m.config.stop_time = 4.416319217118058;
    m.config.output_step = 0.5;
    m.config.solver = SolverKind::Ode4;
    m.config.fixed_step = None;
    let r = simulate_model(&m).unwrap();
    assert_eq!(
        r.time,
        vec![
            2.9821037503698467,
            3.4821037503698467,
            3.9821037503698467,
            4.416319217118058
        ]
    );
}

#[test]
fn automatic_mesh_rounds_to_authoritative_output_grid_without_false_collision() {
    let mut m = load_fixture("first_order_lag");
    m.config.start_time = 2.9821037503698467;
    m.config.stop_time = 4.416319217118058;
    // The binary representation of this nearby explicit output period differs
    // from the exact auto span/50, although many resulting times round alike.
    m.config.output_step = 0.02868430933496423;
    m.config.solver = SolverKind::Ode4;
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time.len(), 51);
    assert_eq!(r.time[0], m.config.start_time);
    assert_eq!(*r.time.last().unwrap(), m.config.stop_time);
    assert!(r.time.windows(2).all(|pair| pair[0] < pair[1]));
    let duration = m.config.stop_time - m.config.start_time;
    assert_close(
        &[*r.channels[0].values.last().unwrap()],
        &[1.0 - (-duration).exp()],
        1e-6,
    );
    // Explicit fixed steps are distinct configuration constraints, not an
    // automatic mesh. This period's final tick rounds onto the stop.
    m.config.output_step = 0.5;
    m.config.fixed_step = Some(0.028684309334964225);
    let err = simulate_model(&m).unwrap_err();
    assert!(err.contains("distinct major times"), "{err}");
}

#[test]
fn automatic_span_mesh_handles_wide_and_tiny_finite_intervals() {
    for (start, stop, output_step, expected) in [
        (-1e308, 1e308, 1e308, vec![-1e308, 0.0, 1e308]),
        (
            0.0,
            1e-300,
            2e-301,
            vec![0.0, 2e-301, 4e-301, 6e-301, 8e-301, 1e-300],
        ),
    ] {
        let mut m = load_fixture("gain_constant");
        m.config.start_time = start;
        m.config.stop_time = stop;
        m.config.output_step = output_step;
        m.config.solver = SolverKind::Ode4;
        let r = simulate_model(&m).unwrap();
        assert_eq!(r.time, expected);
        assert!(r
            .channels
            .iter()
            .all(|c| c.values.iter().all(|v| v.is_finite())));
    }
}

#[test]
fn automatic_mesh_coalesces_unrepresentable_subdivisions_without_losing_duration() {
    for start in [1e16, -1e16] {
        for span in [2.0, 4.0, 6.0, 8.0] {
            let mut m = load_fixture("const_integrator");
            m.config.start_time = start;
            m.config.stop_time = start + span;
            m.config.output_step = span;
            m.config.solver = SolverKind::Ode4;
            let r = simulate_model(&m).unwrap();
            assert_eq!(r.time, vec![start, start + span]);
            assert_close(&r.channels[0].values, &[0.0, span], 1e-12);
        }
    }
    let mut m = load_fixture("const_integrator");
    m.config.start_time = 1e16;
    m.config.stop_time = 1e16 + 4.0;
    m.config.output_step = 4.0;
    m.config.solver = SolverKind::Ode4;
    m.config.fixed_step = Some(0.08);
    let err = simulate_model(&m).unwrap_err();
    assert!(err.contains("distinct major times"), "{err}");
    m.config.fixed_step = None;
    m.config.output_step = 0.08;
    let err = simulate_model(&m).unwrap_err();
    assert!(err.contains("distinct major times"), "{err}");
}
