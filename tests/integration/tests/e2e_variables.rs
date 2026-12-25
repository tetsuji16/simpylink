//! #155: a Gain whose value is a model variable runs like the literal value.
use sim_integration::e2e::{assert_close, simulate_fixture};

#[test]
fn gain_variable_matches_step_gain_scope() {
    let r = simulate_fixture("gain_variable");
    assert_close(&r.time, &[0.0, 0.5, 1.0, 1.5, 2.0], 1e-12);
    assert_close(&r.channels[0].values, &[0.0, 0.0, 6.0, 6.0, 6.0], 1e-9);
}

#[test]
fn indexed_variables_run_with_column_major_and_pair_values() {
    use sim_core::ids::BlockId;
    use sim_integration::{e2e::simulate_model, load_fixture};
    let mut model = load_fixture("gain_variable");
    model.variables.clear();
    model.variables.insert("K".into(), "matrix(2,3)".into());
    model
        .variables
        .insert("matrix".into(), "[11 12 13;21 22 23]".into());
    let r = simulate_model(&model).unwrap();
    assert_close(&r.time, &[0.0, 0.5, 1.0, 1.5, 2.0], 1e-12);
    assert_close(&r.channels[0].values, &[0.0, 0.0, 46.0, 46.0, 46.0], 1e-12);
    model
        .root
        .block_mut(BlockId(2))
        .unwrap()
        .params
        .insert("Gain".into(), "matrix(3)".into());
    let r = simulate_model(&model).unwrap();
    assert_close(&r.channels[0].values, &[0.0, 0.0, 24.0, 24.0, 24.0], 1e-12);
}
