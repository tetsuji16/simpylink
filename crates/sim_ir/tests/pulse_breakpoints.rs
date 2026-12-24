//! Pulse breakpoint representability in the real model compiler.
use sim_core::ids::BlockId;
use sim_core::json::load_from_path;
use sim_core::model::Model;

fn load_fixture(name: &str) -> Model {
    load_from_path(&std::path::PathBuf::from(format!(
        "{}/../../tests/fixtures/models/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    )))
    .unwrap()
}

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

fn check_rejected(m: &Model) {
    let error = sim_ir::compile(m).expect_err("collapsed pulse edges must be rejected");
    assert!(error
        .diagnostics
        .iter()
        .any(|d| d.code == "E_UNSUPPORTED_FEATURE"
            && d.location.block == Some(BlockId(1))
            && d.message.contains("distinct simulation times")));
}

#[test]
fn collapsed_pulse_edges_are_rejected_at_compile_time() {
    let mut m = load_fixture("pulse_ramp");
    m.config.start_time = 1e9;
    m.config.stop_time = 1e9 + 2.0;
    set(&mut m, "DiscretePulseGenerator", "PhaseDelay", "1000000000");
    set(&mut m, "DiscretePulseGenerator", "Period", "1");
    set(&mut m, "DiscretePulseGenerator", "PulseWidth", "0.0000001");
    check_rejected(&m);
}

#[test]
fn pulse_cycle_index_beyond_float_precision_is_rejected_without_wrapping() {
    let mut m = load_fixture("pulse_ramp");
    m.config.start_time = 1e20;
    m.config.stop_time = 1e20 + 1e6;
    set(&mut m, "DiscretePulseGenerator", "PhaseDelay", "0");
    set(&mut m, "DiscretePulseGenerator", "Period", "1");
    check_rejected(&m);
}

#[test]
fn representable_large_start_pulse_edges_still_compile() {
    let mut m = load_fixture("pulse_ramp");
    m.config.start_time = 1e9;
    m.config.stop_time = 1e9 + 1.0;
    set(&mut m, "DiscretePulseGenerator", "PhaseDelay", "1000000000");
    set(&mut m, "DiscretePulseGenerator", "Period", "0.5");
    set(&mut m, "DiscretePulseGenerator", "PulseWidth", "50");
    assert_eq!(
        sim_ir::compile(&m).unwrap().ir.breakpoints,
        vec![1e9 + 0.25, 1e9 + 0.5, 1e9 + 0.75, 1e9 + 1.0]
    );
}

#[test]
fn terminal_rise_does_not_require_representable_future_edges() {
    for period in ["1", "1e-9"] {
        let mut m = load_fixture("pulse_ramp");
        m.config.start_time = 999999999.0;
        m.config.stop_time = 1e9;
        set(&mut m, "DiscretePulseGenerator", "PhaseDelay", "1000000000");
        set(&mut m, "DiscretePulseGenerator", "Period", period);
        set(&mut m, "DiscretePulseGenerator", "PulseWidth", "0.0000001");
        assert_eq!(sim_ir::compile(&m).unwrap().ir.breakpoints, vec![1e9]);
    }
}

#[test]
fn future_low_interval_collapse_does_not_reject_short_horizon() {
    let mut m = load_fixture("pulse_ramp");
    m.config.start_time = 1e9;
    m.config.stop_time = 1e9 + 0.25;
    set(&mut m, "DiscretePulseGenerator", "PhaseDelay", "999999999");
    set(&mut m, "DiscretePulseGenerator", "Period", "1");
    set(&mut m, "DiscretePulseGenerator", "PulseWidth", "99.9999999");
    assert!(sim_ir::compile(&m).unwrap().ir.breakpoints.is_empty());
}

#[test]
fn two_edges_before_stop_that_round_to_stop_are_rejected() {
    let mut m = load_fixture("pulse_ramp");
    m.config.start_time = 1e9 + 0.5;
    m.config.stop_time = 1e9 + 1.0;
    set(&mut m, "DiscretePulseGenerator", "PhaseDelay", "1000000000");
    set(&mut m, "DiscretePulseGenerator", "Period", "0.99999999");
    set(&mut m, "DiscretePulseGenerator", "PulseWidth", "0.0000001");
    check_rejected(&m);
}

#[test]
fn decimal_width_is_used_before_fractional_rounding() {
    let mut m = load_fixture("pulse_ramp");
    m.config.start_time = 10.0;
    m.config.stop_time = 11.0;
    set(&mut m, "DiscretePulseGenerator", "PhaseDelay", "10");
    set(&mut m, "DiscretePulseGenerator", "Period", "100");
    set(&mut m, "DiscretePulseGenerator", "PulseWidth", "0.7");
    assert_eq!(sim_ir::compile(&m).unwrap().ir.breakpoints, vec![10.7]);
}

#[test]
fn finite_horizon_does_not_convert_out_of_range_future_edges() {
    let mut m = load_fixture("pulse_ramp");
    m.config.start_time = 1e308;
    m.config.stop_time = 1.1e308;
    set(&mut m, "DiscretePulseGenerator", "PhaseDelay", "1e308");
    set(&mut m, "DiscretePulseGenerator", "Period", "1.7e308");
    set(&mut m, "DiscretePulseGenerator", "PulseWidth", "50");
    assert!(sim_ir::compile(&m).unwrap().ir.breakpoints.is_empty());
}
