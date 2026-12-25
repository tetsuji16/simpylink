use sim_integration::{
    e2e::{assert_close, simulate_model},
    load_fixture,
};

use sim_core::model::{Model, SolverKind};

fn model(fixture: &str) -> Model {
    let mut m = load_fixture(fixture);
    m.config.stop_time = 2.0;
    m.config.output_step = 0.25;
    let b = &mut m.root.blocks[0];
    b.block_type = "FromWorkspace".into();
    b.name = "From Workspace".into();
    b.params.clear();
    b.params
        .insert("VariableName".into(), "[0.25 2; 0.75 4; 1.5 1]".into());
    b.params.insert("SampleTime".into(), "0".into());
    b.params.insert("Interpolate".into(), "on".into());
    b.params
        .insert("OutputAfterFinalValue".into(), "Extrapolation".into());
    b.params
        .insert("OutDataTypeStr".into(), "Inherit: auto".into());
    b.params.insert("ZeroCross".into(), "on".into());
    if fixture == "gain_constant" {
        m.root.blocks[1].params.insert("Gain".into(), "1".into());
    }
    m
}

#[test]
fn finite_numeric_workspace_source_defaults() {
    let m = model("gain_constant");
    let r = simulate_model(&m).unwrap();
    assert_close(
        &r.time,
        &[0.0, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0],
        0.0,
    );
    assert_close(
        &r.channels[0].values,
        &[1.0, 2.0, 3.0, 4.0, 3.0, 2.0, 1.0, 0.0, -1.0],
        1e-12,
    );
}

fn set(m: &mut Model, key: &str, value: &str) {
    m.root.blocks[0].params.insert(key.into(), value.into());
}

#[test]
fn named_variable_and_final_hold() {
    let mut m = model("gain_constant");
    m.variables
        .insert("input_table".into(), "[0.25 2;0.75 4;1.5 1]".into());
    set(&mut m, "VariableName", "input_table");
    set(&mut m, "OutputAfterFinalValue", "Holding final value");
    let r = simulate_model(&m).unwrap();
    assert_close(
        &r.channels[0].values,
        &[1., 2., 3., 4., 3., 2., 1., 1., 1.],
        1e-12,
    );
}

#[test]
fn continuous_integral_uses_all_nonuniform_knots() {
    for solver in [SolverKind::Auto, SolverKind::Ode4] {
        for (after, expected) in [("Extrapolation", 3.75), ("Holding final value", 4.25)] {
            let mut m = model("const_integrator");
            m.config.solver = solver;
            if solver == SolverKind::Ode4 {
                m.config.fixed_step = Some(2.0);
            }
            m.config.output_step = 2.0;
            set(&mut m, "OutputAfterFinalValue", after);
            let ir = sim_ir::compile(&m).unwrap().ir;
            assert_eq!(ir.breakpoints, [0.25, 0.75, 1.5]);
            let r = simulate_model(&m).unwrap();
            assert_eq!(r.time, [0., 2.]);
            assert_close(&r.channels[0].values, &[0., expected], 1e-10);
        }
    }
}

#[test]
fn adjacent_distinct_knots_are_not_merged_by_global_tolerance() {
    let mut m = model("gain_constant");
    set(
        &mut m,
        "VariableName",
        "[0.25 0;0.2500000000001 1;0.7500000000001 2]",
    );
    let ir = sim_ir::compile(&m).unwrap().ir;
    assert_eq!(
        &ir.precise_breakpoints,
        &["0.25", "0.2500000000001", "0.7500000000001"]
    );
    assert_eq!(ir.breakpoints, [0.25, 0.2500000000001, 0.7500000000001]);
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time[1], 0.25);
    assert_eq!(r.channels[0].values[1], 0.);
}

#[test]
fn unsupported_or_malformed_data_diagnosed_before_execution() {
    for (key, value) in [
        ("VariableName", "[0 2]"),
        ("VariableName", "[0 1;0 2]"),
        ("VariableName", "[1 1;0 2]"),
        ("VariableName", "[0 1 2;1 2 3]"),
        ("VariableName", "[0 Inf;1 2]"),
        ("VariableName", "[0 1;NaN 2]"),
        ("VariableName", "[-1e308 1;1e308 2]"),
        ("VariableName", "missing_signal"),
        ("SampleTime", "0.1"),
        ("SampleTime", "[0.5 0.1]"),
        ("SampleTime", "-1"),
        ("Interpolate", "off"),
        ("OutputAfterFinalValue", "Setting to zero"),
        ("OutputAfterFinalValue", "Cyclic repetition"),
        ("OutDataTypeStr", "single"),
        ("ZeroCross", "bogus"),
    ] {
        let mut m = model("gain_constant");
        set(&mut m, key, value);
        let err = sim_ir::compile(&m).unwrap_err();
        assert!(
            err.diagnostics
                .iter()
                .any(|d| d.to_string().contains("block 1")),
            "{key}={value}: {:?}",
            err.diagnostics
        );
    }
}

#[test]
fn finite_extreme_interpolation_and_overflowing_extrapolation() {
    let mut m = model("gain_constant");
    m.config.stop_time = 1.;
    m.config.output_step = 0.5;
    set(&mut m, "VariableName", "[0 -1e308;1 1e308]");
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.channels[0].values, [-1e308, 0., 1e308]);

    m.config.stop_time = 2.;
    let err = simulate_model(&m).unwrap_err();
    assert!(
        err.contains("From Workspace") && err.contains("finite double range"),
        "{err}"
    );

    // Constant extreme values remain finite even very far beyond the table.
    set(&mut m, "VariableName", "[0 1e308;0.5 1e308]");
    let r = simulate_model(&m).unwrap();
    assert!(r.channels[0].values.iter().all(|&v| v == 1e308));
}

#[test]
fn opposite_sign_extremes_do_not_lose_finite_cancellation_residuals() {
    // The independent exact affine rational value is 1e308/1e307, rounded
    // to double (10.0). Computing a rounded interpolation fraction of 0.5
    // loses the entirety of this residual.
    let mut m = model("gain_constant");
    m.config.start_time = 0.;
    m.config.stop_time = 2.;
    m.config.output_step = 1.;
    set(&mut m, "VariableName", "[-1e307 -1e308;1e307 1e308]");
    let r = simulate_model(&m).unwrap();
    assert_close(&r.channels[0].values, &[0., 10., 20.], 1e-12);

    // This adjacent floating-point sample is >0.5 by one representable ULP.
    m.config.start_time = 0.5;
    m.config.stop_time = f64::from_bits(0.5_f64.to_bits() + 1);
    m.config.output_step = m.config.stop_time - m.config.start_time;
    set(&mut m, "VariableName", "[0 -1e308;1 1e308]");
    let r = simulate_model(&m).unwrap();
    // Exact binary64 endpoint values and t=1/2+2^-53 imply 2^-52*1e308.
    let expected = 1e308 * 2.0_f64.powi(-52);
    assert_eq!(r.channels[0].values, [0., expected]);
}

#[test]
fn same_sign_near_endpoint_and_subnormal_samples_round_once() {
    let mut m = model("gain_constant");
    m.config.start_time = f64::from_bits(3.0_f64.to_bits() - 1);
    m.config.stop_time = 3.;
    m.config.output_step = m.config.stop_time - m.config.start_time;
    set(&mut m, "VariableName", "[0 1e308;3 0]");
    let r = simulate_model(&m).unwrap();
    // t=3-2^-51, exact affine residual = 1e308 * 2^-51 / 3.
    let expected = (1e308 * 2.0_f64.powi(-51)) / 3.;
    assert_close(&r.channels[0].values, &[expected, 0.], expected * 2e-16);

    m.config.start_time = f64::from_bits(1e307_f64.to_bits() - 1);
    m.config.stop_time = 1e307;
    m.config.output_step = m.config.stop_time - m.config.start_time;
    set(&mut m, "VariableName", "[-1e307 1e308;1e307 1]");
    let r = simulate_model(&m).unwrap();
    // Independently derive weight from distance to right endpoint, not 1-alpha.
    let expected = (m.config.stop_time - m.config.start_time) / 2e307 * 1e308;
    assert_close(&r.channels[0].values, &[expected, 1.], expected * 2e-16);
    assert_eq!(r.channels[0].values[1], 1.);

    m.config.start_time = 0.;
    m.config.stop_time = 1.;
    m.config.output_step = 0.5;
    set(&mut m, "VariableName", "[0 5e-324;1 1e-323]");
    let r = simulate_model(&m).unwrap();
    // Midpoint 1.5 subnormal units rounds ties-to-even to two units.
    assert_eq!(
        r.channels[0]
            .values
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>(),
        [1, 2, 2]
    );
}
