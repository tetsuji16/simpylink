//! Integrator E2E tests (Issue #71 §H/§J).
use sim_core::model::Model;
use sim_integration::e2e::{assert_close, simulate_model};
use sim_integration::load_fixture;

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
fn integrator_initial_condition_and_unconnected_input() {
    let mut m = load_fixture("const_integrator");
    set(&mut m, 2, "InitialCondition", "[1 2]");
    // A vector initial condition makes a vector integrator since #162 (#164 logs
    // each element).
    let r = simulate_model(&m).unwrap();
    assert_close(&r.channels[0].values, &[1.0, 1.5, 2.0, 2.5, 3.0], 1e-9);
    assert_close(&r.channels[1].values, &[2.0, 2.5, 3.0, 3.5, 4.0], 1e-9);
    set(&mut m, 2, "InitialCondition", "[1 x]");
    assert!(simulate_model(&m).unwrap_err().contains("E_INVALID_PARAM"));

    let mut m = load_fixture("const_integrator");
    set(&mut m, 2, "InitialCondition", "2.5");
    m.root.lines.retain(|l| l.id != sim_core::ids::LineId(1));
    let compiled = sim_ir::compile(&m).expect("warnings only");
    assert!(
        compiled
            .diagnostics
            .iter()
            .any(|d| d.code == "W_UNCONNECTED_INPUT" && d.message.contains("Integrator")),
        "{:?}",
        compiled.diagnostics
    );
    assert_close(
        &simulate_model(&m).unwrap().channels[0].values,
        &[2.5, 2.5, 2.5, 2.5, 2.5],
        1e-9,
    );
}

#[test]
fn major_output_ticks_survive_at_subnanosecond_spacing_and_late_starts() {
    // dx/dt = 1, x(start) = 0: every output must equal elapsed time.
    let mut m = load_fixture("const_integrator");
    m.config.start_time = 0.0;
    m.config.stop_time = 1e-9;
    m.config.output_step = 2.5e-10;
    let r = simulate_model(&m).unwrap();
    let expected = [0.0, 2.5e-10, 5e-10, 7.5e-10, 1e-9];
    assert_eq!(r.time, expected);
    assert_close(&r.channels[0].values, &expected, 1e-22);

    m.config.start_time = 1e9;
    m.config.stop_time = 1e9 + 0.75;
    m.config.output_step = 0.25;
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, [1e9, 1e9 + 0.25, 1e9 + 0.5, 1e9 + 0.75]);
    assert_close(&r.channels[0].values, &[0.0, 0.25, 0.5, 0.75], 1e-12);
}

#[test]
fn distinct_accumulator_ticks_update_once_each_and_unrepresentable_ticks_fail() {
    let mut m = load_fixture("accumulator");
    set(&mut m, 3, "SampleTime", "0.25");
    m.config.start_time = 1e9;
    m.config.stop_time = 1e9 + 0.75;
    m.config.output_step = 0.125;
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time.len(), 7);
    for (i, time) in r.time.iter().enumerate() {
        assert_eq!(*time, 1e9 + i as f64 * 0.125);
    }
    assert_eq!(r.channels[0].values, [0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0]);

    set(&mut m, 3, "SampleTime", "1");
    m.config.start_time = 1e16;
    m.config.stop_time = 1e16 + 4.0;
    m.config.output_step = 2.0;
    let error = simulate_model(&m).unwrap_err();
    assert!(error.contains("distinct major times"), "{error}");
}
