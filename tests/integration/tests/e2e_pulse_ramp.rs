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
