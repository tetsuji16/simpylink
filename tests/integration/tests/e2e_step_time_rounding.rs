//! #202: a Step whose time lies on the fixed-step grid switches exactly at that
//! time, even when the grid time carries floating-point error (0.1 * 3).
use sim_core::model::SolverKind;
use sim_integration::e2e::simulate_model;
use sim_integration::load_fixture;

fn switch_time(step_time: f64, stop: f64, fixed: bool) -> Option<f64> {
    let mut m = load_fixture("step_gain_scope");
    m.config.stop_time = stop;
    m.config.output_step = 0.1;
    if fixed {
        m.config.solver = SolverKind::Ode4;
        m.config.fixed_step = Some(0.1);
    }
    for b in &mut m.root.blocks {
        if b.block_type == "Step" {
            b.params.insert("Time".into(), format!("{step_time}"));
        }
    }
    let r = simulate_model(&m).unwrap_or_else(|e| panic!("step {step_time}: {e}"));
    let y = &r.channels[0].values;
    // Step After = 2, Gain = 3 → final value 6.
    r.time
        .iter()
        .zip(y)
        .find(|(_, v)| (**v - 6.0).abs() < 1e-12)
        .map(|(t, _)| *t)
}

#[test]
fn step_switches_on_the_grid_point() {
    for fixed in [true, false] {
        for step_time in [0.3, 0.7, 0.9] {
            let t = switch_time(step_time, 1.0, fixed)
                .unwrap_or_else(|| panic!("{step_time}: no switch"));
            assert!(
                (t - step_time).abs() <= 1e-12,
                "Step time {step_time} (fixed step: {fixed}): switched at {t}"
            );
        }
    }
}

#[test]
fn step_after_stop_time_never_switches() {
    assert_eq!(switch_time(1.5, 1.0, true), None);
    assert_eq!(switch_time(1.5, 1.0, false), None);
}
