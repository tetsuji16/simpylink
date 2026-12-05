//! #155: a Gain whose value is a model variable runs like the literal value.
use sim_integration::e2e::{assert_close, simulate_fixture};

#[test]
fn gain_variable_matches_step_gain_scope() {
    let r = simulate_fixture("gain_variable");
    assert_close(&r.time, &[0.0, 0.5, 1.0, 1.5, 2.0], 1e-12);
    assert_close(&r.channels[0].values, &[0.0, 0.0, 6.0, 6.0, 6.0], 1e-9);
}
