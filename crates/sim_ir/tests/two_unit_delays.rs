//! Two Unit Delays define two discrete rates (Issue #75 §J).
use sim_core::geom::Point;
use sim_core::ids::{BlockId, LineId};
use sim_core::library::{fill_default_params, new_block};
use sim_core::model::*;
use sim_ir::*;

fn push_block(sys: &mut System, block_type: &str, sid: u32, x: f64) {
    let mut b = new_block(sys, block_type, BlockId(sid), Point::new(x, 50.0)).unwrap();
    fill_default_params(&mut b);
    sys.insert_block_sorted(b);
}

fn line(id: u32, src: u32, dst: u32) -> Line {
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

fn two_delays(first: &str, second: &str) -> Model {
    let mut m = Model::new("two_delays");
    m.config.stop_time = 2.0;
    let mut root = System::default();
    push_block(&mut root, "Constant", 1, 20.0);
    push_block(&mut root, "UnitDelay", 2, 80.0);
    push_block(&mut root, "Scope", 3, 200.0);
    push_block(&mut root, "UnitDelay", 5, 140.0);
    root.block_mut(BlockId(2))
        .unwrap()
        .params
        .insert("SampleTime".into(), first.into());
    root.block_mut(BlockId(5))
        .unwrap()
        .params
        .insert("SampleTime".into(), second.into());
    root.lines = vec![line(1, 1, 2), line(2, 2, 5), line(3, 5, 3)];
    m.root = root;
    m.next_sid = 6;
    m.next_line_id = 4;
    m
}

fn compile_two_delays(first: &str, second: &str) -> SimIr {
    compile(&two_delays(first, second)).unwrap().ir
}

#[test]
fn two_unit_delays_define_two_discrete_rates() {
    let ir = compile_two_delays("1", "2");
    assert_eq!(ir.discrete_rates, vec![(1.0, 0.0), (2.0, 0.0)]);
    let rate = |sid: u32| {
        ir.blocks
            .iter()
            .find(|b| b.sid == BlockId(sid))
            .unwrap()
            .rate_index
    };
    assert_eq!(rate(2), Some(0));
    assert_eq!(rate(5), Some(1));
}

#[test]
fn nearby_rates_keep_their_own_scheduler_identity() {
    for (first, second, expected) in [
        ("1e-12", "1.5e-12", vec![(1e-12, 0.0), (1.5e-12, 0.0)]),
        ("1", "[1, 5e-13]", vec![(1.0, 0.0), (1.0, 5e-13)]),
        (
            "1.0000000000000002",
            "1",
            vec![(1.0, 0.0), (1.0000000000000002, 0.0)],
        ),
    ] {
        let ir = compile_two_delays(first, second);
        assert_eq!(ir.discrete_rates, expected, "{first}, {second}");
        for sid in [2, 5] {
            let block = ir.blocks.iter().find(|b| b.sid == BlockId(sid)).unwrap();
            let SampleTime::Discrete { period, offset } = block.sample_time else {
                panic!("not discrete")
            };
            assert_eq!(
                ir.discrete_rates[block.rate_index.unwrap()],
                (period, offset)
            );
        }
    }
    let ir = compile_two_delays("1e-12", "0.000000000001");
    assert_eq!(ir.discrete_rates, vec![(1e-12, 0.0)]);
    for sid in [2, 5] {
        assert_eq!(
            ir.blocks
                .iter()
                .find(|b| b.sid == BlockId(sid))
                .unwrap()
                .rate_index,
            Some(0)
        );
    }
}

#[test]
fn fixed_step_diagnostic_names_the_distinct_incompatible_rate() {
    let mut model = two_delays("1e-12", "1.5e-12");
    model.config.stop_time = 4e-12;
    model.config.output_step = 1e-12;
    model.config.fixed_step = Some(1e-12);
    model.config.solver = SolverKind::FixedDiscrete;
    let result = compile(&model);
    let error = result.expect_err("second rate is not a multiple of the fixed step");
    let expected = model.root.block(BlockId(5)).unwrap().name.clone();
    assert!(error
        .diagnostics
        .iter()
        .any(|d| d.location.block == Some(BlockId(5))
            && d.message.contains(&format!("of '{}'", expected))));
}

fn fixed_delays(first: &str, second: &str, h: f64) -> Model {
    let mut model = two_delays(first, second);
    model.config.solver = SolverKind::FixedDiscrete;
    model.config.fixed_step = Some(h);
    model
}

fn assert_rejected_rate(model: &Model, sid: u32) {
    let err = compile(model).expect_err("incompatible decimal sample time must be rejected");
    assert!(
        err.diagnostics
            .iter()
            .any(|d| d.code == "E_SAMPLE_TIME" && d.location.block == Some(BlockId(sid))),
        "{:?}",
        err.diagnostics
    );
}

#[test]
fn half_integral_large_period_is_not_a_fixed_step_multiple() {
    let mut m = fixed_delays("1", "1000000000.5", 1.0);
    m.config.stop_time = 1000000002.0;
    assert_rejected_rate(&m, 5);
}

#[test]
fn tiny_positive_period_is_not_zero_fixed_steps() {
    let m = fixed_delays("1e-10", "1", 1.0);
    assert_rejected_rate(&m, 2);
}

#[test]
fn half_integral_large_offset_is_not_a_fixed_step_multiple() {
    let mut m = fixed_delays("1", "[2000000000, 1000000000.5]", 1.0);
    m.config.stop_time = 1000000002.0;
    assert_rejected_rate(&m, 5);
}

#[test]
fn tiny_positive_offset_is_not_zero_fixed_steps() {
    let m = fixed_delays("1", "[2, 1e-10]", 1.0);
    assert_rejected_rate(&m, 5);
}

#[test]
fn exact_decimal_rates_and_offsets_are_accepted() {
    for (first, second, h) in [
        ("0.3", "[0.6, 0.2]", 0.1),
        ("1e-10", "[3e-10, 2e-10]", 1e-10),
        ("1", "[2000000000, 1000000000]", 1.0),
    ] {
        let model = fixed_delays(first, second, h);
        let ir = compile(&model).unwrap().ir;
        assert_eq!(ir.config.fixed_step, Some(h));
    }
}

#[test]
fn canonical_decimal_tie_controls_rate_commensurability() {
    // This binary value is printed with .63 by Rust and .62 by Python.
    // The generated scheduler now uses the compiler's canonical .63.
    let mut m = fixed_delays("0.02", "270323614415810.63", 0.02);
    m.config.stop_time = 3e14;
    assert_rejected_rate(&m, 5);
    m.config.fixed_step = Some(0.01);
    assert!(compile(&m).is_ok());
}

#[test]
fn invalid_negative_period_and_offset_remain_rejected() {
    for invalid in ["-2", "[1,-0.1]"] {
        let model = fixed_delays("1", invalid, 1.0);
        let error = compile(&model).expect_err("negative periods and offsets are invalid");
        assert!(error
            .diagnostics
            .iter()
            .any(|d| d.location.block == Some(BlockId(5))));
    }
}
