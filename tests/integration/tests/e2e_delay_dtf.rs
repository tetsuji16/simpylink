//! #174: Delay (integer delay) and Discrete Transfer Fcn.
use sim_core::model::Model;
use sim_integration::e2e::{assert_close, simulate_model};
use sim_integration::load_fixture;

fn codes(m: &Model) -> Vec<String> {
    sim_ir::compile(m)
        .err()
        .map(|f| f.diagnostics.into_iter().map(|d| d.code).collect())
        .unwrap_or_default()
}

fn set(m: &mut Model, sid: u32, k: &str, v: &str) {
    m.root
        .blocks
        .iter_mut()
        .find(|b| b.sid.0 == sid)
        .unwrap()
        .params
        .insert(k.into(), v.into());
}

#[test]
fn delay_and_transfer_functions_match_the_difference_equations() {
    let r = simulate_model(&load_fixture("delay_dtf")).unwrap();
    assert_close(
        &r.channels[0].values,
        &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        1e-12,
    );
    // Both DTFs sample every second. Verify the whole output grid, including
    // the intermediate points, rather than observing only sample hits.
    assert_close(
        &r.channels[1].values,
        &[0.0, 0.0, 1.0, 1.0, 1.5, 1.5, 1.75],
        1e-12,
    );
    assert_close(
        &r.channels[2].values,
        &[1.0, 1.0, 2.0, 2.0, 2.5, 2.5, 2.75],
        1e-12,
    );
}

#[test]
fn delay_length_zero_passes_through() {
    let mut m = load_fixture("delay_dtf");
    set(&mut m, 2, "DelayLength", "0");
    let r = simulate_model(&m).unwrap();
    assert_close(
        &r.channels[0].values,
        &[0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        1e-12,
    );
}

#[test]
fn invalid_settings_are_rejected() {
    for len in ["-1", "1.5"] {
        let mut m = load_fixture("delay_dtf");
        set(&mut m, 2, "DelayLength", len);
        assert!(codes(&m).contains(&"E_PARAM_DOMAIN".to_string()), "{len}");
    }
    let mut m = load_fixture("delay_dtf");
    set(&mut m, 4, "Denominator", "[0 1]");
    assert!(codes(&m).contains(&"E_PARAM_DOMAIN".to_string()));
    let mut m = load_fixture("delay_dtf");
    set(&mut m, 4, "SampleTime", "0");
    assert!(codes(&m).contains(&"E_SAMPLE_TIME".to_string()));
    let mut m = load_fixture("delay_dtf");
    set(&mut m, 4, "InitialStates", "[1 2]");
    assert!(codes(&m).contains(&"E_DIMENSION".to_string()));
}
