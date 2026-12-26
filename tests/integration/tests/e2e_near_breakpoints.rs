//! #338: independently representable source breakpoints must split the solver.
use sim_core::geom::{Point, Rect};
use sim_core::ids::{BlockId, LineId};
use sim_core::library::{fill_default_params, spec};
use sim_core::model::{Block, Line, Model, Orientation, PortRef, SolverKind};
use sim_integration::e2e::{assert_close, simulate_model};

fn block(sid: u32, kind: &str, params: &[(&str, &str)]) -> Block {
    let (w, h) = spec(kind).unwrap().default_size;
    let mut block = Block {
        sid: BlockId(sid),
        block_type: kind.into(),
        name: format!("{kind}{sid}"),
        position: Rect::from_min_size(Point::new(60.0 * sid as f64, 50.0), w, h),
        orientation: Orientation::Right,
        params: params
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        system: None,
    };
    fill_default_params(&mut block);
    block
}

fn line(id: u32, src: u32, dst: u32, port: u32) -> Line {
    Line {
        id: LineId(id),
        src: PortRef {
            block: BlockId(src),
            port: 1,
        },
        dst: Some(PortRef {
            block: BlockId(dst),
            port,
        }),
        points: vec![],
        branches: vec![],
        name: String::new(),
    }
}

fn sum_integrator(first: Block, second: Block, start: f64, end: f64, solver: SolverKind) -> Model {
    let mut m = Model::new("near_source_breakpoints");
    m.config.start_time = start;
    m.config.stop_time = end;
    m.config.output_step = end - start;
    m.config.solver = solver;
    m.config.fixed_step = Some(end - start);
    m.root.blocks = vec![
        first,
        second,
        block(3, "Sum", &[("Inputs", "++")]),
        block(4, "Integrator", &[("InitialCondition", "0")]),
        block(5, "Scope", &[]),
    ];
    m.root.lines = vec![
        line(1, 1, 3, 1),
        line(2, 2, 3, 2),
        line(3, 3, 4, 1),
        line(4, 4, 5, 1),
    ];
    m.next_sid = 6;
    m.next_line_id = 5;
    m
}

fn step(sid: u32, time: f64, amplitude: &str) -> Block {
    block(
        sid,
        "Step",
        &[
            ("Time", &time.to_string()),
            ("Before", "0"),
            ("After", amplitude),
        ],
    )
}

#[test]
fn two_nearby_step_events_integrate_both_intervals() {
    for (start, end, a, b, amplitude, expected) in [
        (0.0, 1e-12, 1e-13, 2e-13, "1e12", 1.7),
        (0.0, 1e-12, 1e-13, 1e-13, "1e12", 1.8),
        (1e9, 1e9 + 1.0, 1e9 + 0.25, 1e9 + 0.5, "1", 1.25),
    ] {
        let m = sum_integrator(
            step(1, a, amplitude),
            step(2, b, amplitude),
            start,
            end,
            SolverKind::Ode1,
        );
        let expected_breaks = if a == b { vec![a] } else { vec![a, b] };
        assert_eq!(sim_ir::compile(&m).unwrap().ir.breakpoints, expected_breaks);
        let r = simulate_model(&m).unwrap();
        assert_eq!(r.time, vec![start, end]);
        assert_close(&r.channels[0].values, &[0.0, expected], 1e-12);
    }
}

#[test]
fn nearby_step_and_ramp_events_are_distinct() {
    let ramp = block(
        2,
        "Ramp",
        &[
            ("start", "2e-13"),
            ("slope", "1e24"),
            ("InitialOutput", "0"),
        ],
    );
    let m = sum_integrator(step(1, 1e-13, "1e12"), ramp, 0.0, 1e-12, SolverKind::Ode4);
    assert_eq!(
        sim_ir::compile(&m).unwrap().ir.breakpoints,
        vec![1e-13, 2e-13]
    );
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0.0, 1e-12]);
    // Step area 0.9; the ramp contributes 0.5 * 1e24 * (8e-13)^2 = 0.32.
    assert_close(&r.channels[0].values, &[0.0, 1.22], 1e-12);
}

#[test]
fn a_distinct_step_and_output_tick_that_round_to_the_same_float_are_rejected() {
    let start = 1e9;
    let edge = start + 0.25;
    let mut m = sum_integrator(
        step(1, edge, "1"),
        step(2, edge, "1"),
        start,
        start + 0.5,
        SolverKind::Ode1,
    );
    // This configured decimal grid tick differs from the Step time by 1e-8;
    // both round to 1000000000.25 as binary64. It is not a coincident event.
    m.config.output_step = 0.25000001;
    assert_eq!(sim_ir::compile(&m).unwrap().ir.breakpoints, vec![edge]);
    let err = simulate_model(&m).unwrap_err();
    assert!(
        err.contains("distinct major times are not representable as floats"),
        "{err}"
    );
}
