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
