//! Relay E2E tests (Issue #236).
//!
//! Behaviour follows the public Simulink reference: the relay turns on when the
//! input is at or above `OnSwitchValue`, off when it is at or below
//! `OffSwitchValue`, and starts off. The mode changes only at major time steps.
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

/// `source → Relay → Scope` (blocks 1, 2, 3).
fn chain(source: Block, relay: &[(&str, &str)], stop: f64, step: f64) -> Model {
    let mut m = Model::new("relay");
    m.config.stop_time = stop;
    m.config.output_step = step;
    m.root.blocks = vec![source, blk(2, "Relay", relay), blk(3, "Scope", &[])];
    m.root.lines = vec![ln(1, 1, 2), ln(2, 2, 3)];
    m.next_sid = 4;
    m.next_line_id = 3;
    m
}

fn fixed_step(m: &mut Model, h: f64) {
    m.config.solver = SolverKind::Ode4;
    m.config.fixed_step = Some(h);
}

/// The hysteresis rule applied to the inputs at the logged (major) times.
fn expected_relay(inputs: &[f64], on: f64, off: f64) -> Vec<f64> {
    let mut mode = false;
    inputs
        .iter()
        .map(|&u| {
            if u >= on {
                mode = true;
            } else if u <= off {
                mode = false;
            }
            if mode {
                1.0
            } else {
                0.0
            }
        })
        .collect()
}

const HYSTERESIS: [(&str, &str); 2] = [("OnSwitchValue", "0.5"), ("OffSwitchValue", "-0.5")];

#[test]
fn sine_through_a_relay_shows_hysteresis() {
    let sine = blk(1, "Sin", &[("Amplitude", "2"), ("Frequency", "1")]);
    let mut m = chain(sine, &HYSTERESIS, 7.0, 0.01);
    fixed_step(&mut m, 0.01);
    let r = simulate_model(&m).unwrap();
    let out = &r.channels[0].values;
    let u: Vec<f64> = r.time.iter().map(|t| 2.0 * t.sin()).collect();
    assert_close(out, &expected_relay(&u, 0.5, -0.5), 0.0);
    // Starts off (the input 0 lies between the switch points), then switches on at
    // the first step with 2 sin t >= 0.5 (t >= 0.2527), off at the first step with
    // 2 sin t <= -0.5 (t >= 3.3943) and on again (t >= 6.5359).
    let first = |from: f64, v: f64| {
        r.time
            .iter()
            .zip(out)
            .find(|(t, y)| **t >= from && **y == v)
            .map(|(t, _)| *t)
            .unwrap()
    };
    assert_eq!(out[0], 0.0);
    assert!((first(0.0, 1.0) - 0.26).abs() < 1e-9);
    assert!((first(0.3, 0.0) - 3.40).abs() < 1e-9);
    assert!((first(3.5, 1.0) - 6.54).abs() < 1e-9);
    for (y, u) in out.iter().zip(&u) {
        if *y == 1.0 {
            assert!(*u > -0.5);
        } else {
            assert_eq!(*y, 0.0);
            assert!(*u < 0.5);
        }
    }
}

#[test]
fn the_initial_mode_follows_the_first_input() {
    for (value, expected) in [("0", 0.0), ("1", 1.0), ("-1", 0.0)] {
        let constant = blk(1, "Constant", &[("Value", value)]);
        let r = simulate_model(&chain(constant, &HYSTERESIS, 1.0, 0.5)).unwrap();
        assert_close(&r.channels[0].values, &[expected; 3], 0.0);
    }
}

/// An on pulse before the step latches the relay. The step then enters the
/// dead band; neither the next output tick nor a nearby breakpoint can reset it.
#[test]
fn relay_memory_survives_ticks_near_the_start() {
    for (start, step, boundary) in [
        (0.0, 0.25, 0.25),
        (1e9, 0.25, 1e9 + 0.25),
        (-1e9, 0.25, -1e9 + 0.25),
        (0.0, 1e-11, 1e-11),
        (1.0, 0.25, f64::from_bits(1.0f64.to_bits() + 1)),
    ] {
        let edge = boundary.to_string();
        let source = blk(
            1,
            "Step",
            &[("Time", &edge), ("Before", "1"), ("After", "0")],
        );
        let mut m = chain(source, &HYSTERESIS, start + 3.0 * step, step);
        m.config.start_time = start;
        let r = simulate_model(&m).unwrap();
        // For the decimal tiny-step case, compute these from the literal
        // expected output times, not from a repeated binary increment.
        if step == 1e-11 {
            assert_eq!(r.time, [0.0, 1e-11, 2e-11, 3e-11]);
        } else {
            assert_eq!(
                r.time,
                [start, start + step, start + 2.0 * step, start + 3.0 * step]
            );
        }
        assert_eq!(r.channels[0].values, [1.0; 4], "start={start}, edge={edge}");
    }
}

#[test]
fn default_parameters_switch_at_eps() {
    let step = blk(1, "Step", &[("Time", "1"), ("Before", "0"), ("After", "1")]);
    let r = simulate_model(&chain(step, &[], 2.0, 0.5)).unwrap();
    assert_close(&r.channels[0].values, &[0.0, 0.0, 1.0, 1.0, 1.0], 0.0);
}

#[test]
fn custom_outputs_are_used() {
    let step = blk(
        1,
        "Step",
        &[("Time", "1"), ("Before", "-1"), ("After", "1")],
    );
    let mut relay: Vec<(&str, &str)> = HYSTERESIS.to_vec();
    relay.extend([("OnOutputValue", "5"), ("OffOutputValue", "-2")]);
    let r = simulate_model(&chain(step, &relay, 2.0, 0.5)).unwrap();
    assert_close(&r.channels[0].values, &[-2.0, -2.0, 5.0, 5.0, 5.0], 0.0);
}

/// A relay oscillator: x' = relay(-x). The mode must not chatter inside solver
/// stages, so x stays within the hysteresis band plus one output step of travel.
#[test]
fn relay_feedback_oscillates_inside_the_band() {
    for solver in [SolverKind::Auto, SolverKind::Ode4] {
        let mut m = Model::new("relay_osc");
        m.config.stop_time = 2.0;
        m.config.output_step = 0.01;
        m.config.solver = solver;
        if solver == SolverKind::Ode4 {
            m.config.fixed_step = Some(0.01);
        }
        m.root.blocks = vec![
            blk(1, "Integrator", &[]),
            blk(2, "Gain", &[("Gain", "-1")]),
            blk(
                3,
                "Relay",
                &[
                    ("OnSwitchValue", "0.1"),
                    ("OffSwitchValue", "-0.1"),
                    ("OnOutputValue", "1"),
                    ("OffOutputValue", "-1"),
                ],
            ),
            blk(4, "Scope", &[]),
        ];
        // The integrator output feeds both the gain and the scope.
        m.root.lines = vec![ln(1, 1, 2), ln(2, 2, 3), ln(3, 3, 1), ln(4, 1, 4)];
        m.next_sid = 5;
        m.next_line_id = 5;
        let r = simulate_model(&m).unwrap_or_else(|e| panic!("{solver:?}: {e}"));
        let x = &r.channels[0].values;
        assert!(
            x.iter().all(|v| v.abs() <= 0.1 + 0.01 + 1e-9),
            "{solver:?}: {x:?}"
        );
        let turns = x
            .windows(3)
            .filter(|w| (w[1] - w[0]) * (w[2] - w[1]) < 0.0)
            .count();
        assert!(turns >= 8, "{solver:?}: only {turns} turns");
    }
}

#[test]
fn vector_inputs_switch_element_wise() {
    let constant = blk(1, "Constant", &[("Value", "[0 1 -1 0.7]")]);
    let r = simulate_model(&chain(constant, &HYSTERESIS, 1.0, 1.0)).unwrap();
    let values: Vec<f64> = r.channels.iter().map(|c| c.values[0]).collect();
    assert_close(&values, &[0.0, 1.0, 0.0, 1.0], 0.0);
}

#[test]
fn an_on_point_below_the_off_point_is_a_domain_error() {
    let constant = blk(1, "Constant", &[("Value", "0")]);
    let m = chain(
        constant,
        &[("OnSwitchValue", "-1"), ("OffSwitchValue", "1")],
        1.0,
        0.5,
    );
    let err = sim_ir::compile(&m).unwrap_err();
    assert!(
        err.diagnostics
            .iter()
            .any(|d| d.code == E_PARAM_DOMAIN
                && d.message.contains("switch on point must not be less")),
        "{:?}",
        err.diagnostics
    );
}

#[test]
fn defaults_match_the_reference() {
    let relay = spec("Relay").unwrap();
    assert_eq!(relay.library, "Discontinuities");
    let params: Vec<(&str, &str)> = relay.params.iter().map(|p| (p.name, p.default)).collect();
    assert_eq!(
        params,
        vec![
            ("OnSwitchValue", "eps"),
            ("OffSwitchValue", "eps"),
            ("OnOutputValue", "1"),
            ("OffOutputValue", "0"),
        ]
    );
}
