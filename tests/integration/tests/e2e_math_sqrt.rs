//! Math Function and Sqrt E2E tests (Issue #168 §H/§J).
use sim_core::diag::codes::E_INVALID_PARAM;
use sim_core::geom::Point;
use sim_core::ids::{BlockId, LineId};
use sim_core::library::new_block;
use sim_core::model::{Line, Model, PortRef, System};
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

/// Constant(value) → Math(operator) → Scope.
fn constant_through_math(value: &str, operator: &str) -> Model {
    let mut m = Model::new("math_runtime");
    m.config.stop_time = 0.5;
    m.config.output_step = 0.5;
    let mut constant = new_block(
        &System::default(),
        "Constant",
        BlockId(1),
        Point::new(0.0, 0.0),
    )
    .unwrap();
    constant.name = "Constant".into();
    constant.params.insert("Value".into(), value.into());
    let mut math = new_block(&System::default(), "Math", BlockId(2), Point::new(0.0, 0.0)).unwrap();
    math.name = "Math Function".into();
    math.params.insert("Operator".into(), operator.into());
    let mut scope = new_block(
        &System::default(),
        "Scope",
        BlockId(3),
        Point::new(0.0, 0.0),
    )
    .unwrap();
    scope.name = "Scope".into();
    m.root.blocks = vec![constant, math, scope];
    m.root.lines = vec![line(1, 1, 2), line(2, 2, 3)];
    m
}

#[test]
fn math_and_sqrt_values() {
    let r = simulate_model(&load_fixture("math_sqrt")).unwrap();
    assert_close(&r.time, &[0.0, 1.0], 1e-12);
    let expected = [
        1.6487212707001282,
        std::f64::consts::LN_2,
        3.1622776601683795,
        5.0,
        -1.0,
        2.0,
        -2.0,
        9.0,
    ];
    for (channel, want) in r.channels.iter().zip(expected) {
        assert_close(&channel.values, &[want, want], 1e-12);
    }
}

/// rem follows the sign of the dividend and mod the sign of the divisor (§K).
#[test]
fn rem_and_mod_differ_for_a_negative_dividend() {
    let r = simulate_model(&load_fixture("math_sqrt")).unwrap();
    assert_close(&r.channels[4].values, &[-1.0, -1.0], 1e-12);
    assert_close(&r.channels[5].values, &[2.0, 2.0], 1e-12);
}

#[test]
fn log_of_a_negative_value_fails_at_runtime() {
    let err = simulate_model(&constant_through_math("-1", "log")).unwrap_err();
    // Python 3.10 reports "math domain error"; newer versions name the input.
    assert!(
        err.contains("ValueError")
            && (err.contains("math domain error")
                || err.contains("range from")
                || err.contains("expected a positive input")),
        "{err}"
    );
}

/// Simulink returns inf for a reciprocal of zero; Python raises (§J).
#[test]
fn reciprocal_of_zero_fails_at_runtime() {
    let err = simulate_model(&constant_through_math("0", "reciprocal")).unwrap_err();
    assert!(err.contains("ZeroDivisionError"), "{err}");
}

#[test]
fn rem_by_zero_returns_the_dividend() {
    let mut m = constant_through_math("-7", "rem");
    let mut zero = new_block(
        &System::default(),
        "Constant",
        BlockId(4),
        Point::new(0.0, 0.0),
    )
    .unwrap();
    zero.name = "Constant1".into();
    zero.params.insert("Value".into(), "0".into());
    m.root.blocks.push(zero);
    m.root.lines.push(Line {
        id: LineId(3),
        src: PortRef {
            block: BlockId(4),
            port: 1,
        },
        points: vec![],
        dst: Some(PortRef {
            block: BlockId(2),
            port: 2,
        }),
        branches: vec![],
        name: String::new(),
    });
    let r = simulate_model(&m).unwrap();
    assert_close(&r.channels[0].values, &[-7.0, -7.0], 1e-12);
}

#[test]
fn block_ports_follow_the_operator() {
    let spec = sim_core::library::spec("Math").unwrap();
    let mut params = std::collections::BTreeMap::new();
    params.insert("Operator".to_string(), "hypot".to_string());
    assert_eq!((spec.ports)(&params).unwrap().inputs, 2);
    params.insert("Operator".to_string(), "exp".to_string());
    assert_eq!((spec.ports)(&params).unwrap().inputs, 1);
    let sqrt = sim_core::library::spec("Sqrt").unwrap();
    assert_eq!(
        (sqrt.ports)(&std::collections::BTreeMap::new())
            .unwrap()
            .inputs,
        1
    );
}

/// The enum is checked by validation before lowering, so an unknown value is E_INVALID_PARAM.
#[test]
fn unknown_operators_are_rejected() {
    let mut m = load_fixture("math_sqrt");
    set(&mut m, 2, "Operator", "cube");
    let err = sim_ir::compile(&m).unwrap_err();
    assert!(
        err.diagnostics
            .iter()
            .any(|d| d.code == E_INVALID_PARAM && d.message.contains("Operator")),
        "{:?}",
        err.diagnostics
    );
}

fn constant_through_sqrt(value: &str, operator: &str) -> Model {
    let mut m = constant_through_math(value, operator);
    m.root.blocks[1].block_type = "Sqrt".into();
    m
}

fn assert_sqrt_values(m: &Model, expected: &[f64]) {
    let ir = sim_ir::compile(m)
        .unwrap_or_else(|f| panic!("{:?}", f.diagnostics))
        .ir;
    let block = ir.blocks.iter().find(|b| b.sid == BlockId(2)).unwrap();
    assert_eq!(block.width, expected.len());
    let results = simulate_model(m).unwrap();
    assert_eq!(results.time, vec![0.0, 0.5]);
    assert_eq!(results.channels.len(), expected.len());
    for (channel, &want) in results.channels.iter().zip(expected) {
        assert_eq!(channel.values.len(), 2);
        for &actual in &channel.values {
            if want.is_nan() {
                assert!(actual.is_nan(), "{}: {actual}", channel.name);
            } else {
                assert_eq!(actual.to_bits(), want.to_bits(), "{}", channel.name);
            }
        }
    }
}

#[test]
fn sqrt_real_vector_preserves_shape_and_element_order() {
    for (operator, input, expected) in [
        ("sqrt", "[0 1 4 9]", vec![0.0, 1.0, 2.0, 3.0]),
        (
            "signedSqrt",
            "[-9 -4 0 4 9]",
            vec![-3.0, -2.0, 0.0, 2.0, 3.0],
        ),
        ("rSqrt", "[1 4 16]", vec![1.0, 0.5, 0.25]),
    ] {
        assert_sqrt_values(&constant_through_sqrt(input, operator), &expected);
    }
}

#[test]
fn sqrt_real_negative_scalar_yields_nan_not_python_exception() {
    assert_sqrt_values(&constant_through_sqrt("-4", "sqrt"), &[f64::NAN]);
}

#[test]
fn reciprocal_sqrt_scalar_zero_yields_infinity_not_python_exception() {
    assert_sqrt_values(&constant_through_sqrt("0", "rSqrt"), &[f64::INFINITY]);
}

#[test]
fn sqrt_real_ieee_boundaries_and_nan_propagation() {
    for (operator, expected) in [
        (
            "sqrt",
            vec![f64::NAN, f64::NAN, -0.0, 0.0, 2.0, f64::INFINITY],
        ),
        (
            "signedSqrt",
            vec![f64::NEG_INFINITY, -2.0, -0.0, 0.0, 2.0, f64::INFINITY],
        ),
        (
            "rSqrt",
            vec![
                f64::NAN,
                f64::NAN,
                f64::NEG_INFINITY,
                f64::INFINITY,
                0.5,
                0.0,
            ],
        ),
    ] {
        // Exact IEEE arithmetic, including the existing signed-zero behavior
        // for signedSqrt; native Simulink signed-zero behavior is not measured.
        assert_sqrt_values(
            &constant_through_sqrt("[-inf -4 -0 0 4 inf]", operator),
            &expected,
        );
        for (input, want) in [
            ("-inf", expected[0]),
            ("-0", expected[2]),
            ("inf", expected[5]),
        ] {
            assert_sqrt_values(&constant_through_sqrt(input, operator), &[want]);
        }
        // NaN is produced by a real upstream Sqrt, not an unsupported NaN
        // parameter expression. Then execute the selected Sqrt mode on it.
        let mut m = constant_through_sqrt("-1", "sqrt");
        let mut b = new_block(&m.root, "Sqrt", BlockId(4), Point::new(0.0, 0.0)).unwrap();
        b.params.insert("Operator".into(), operator.into());
        m.root.blocks.push(b);
        m.root.lines[1] = line(2, 2, 4);
        m.root.lines.push(line(3, 4, 3));
        assert_sqrt_values(&m, &[f64::NAN]);
    }
}

#[test]
fn sqrt_explicit_unsupported_numeric_settings_are_diagnosed() {
    use sim_core::diag::codes::E_UNSUPPORTED_FEATURE;
    for (operator, key, value) in [
        ("sqrt", "OutputSignalType", "complex"),
        ("signedSqrt", "OutputSignalType", "complex"),
        ("rSqrt", "OutputSignalType", "complex"),
        ("sqrt", "SqrtAlgorithmType", "Lookup"),
        ("sqrt", "SqrtAlgorithmType", "Unknown"),
        ("rSqrt", "RsqrtAlgorithmType", "Unknown"),
        ("rSqrt", "RSqrtAlgorithmType", "Newton-Raphson"),
        ("sqrt", "IntermediateResultsDataTypeStr", "single"),
        (
            "sqrt",
            "IntermediateResultsDataTypeStr",
            "Inherit: Inherit from input",
        ),
        (
            "rSqrt",
            "IntermediateResultsDataTypeStr",
            "Inherit: Inherit from output",
        ),
        ("sqrt", "OutDataTypeStr", "fixdt(1,16,2^0,0)"),
        ("sqrt", "OutDataTypeStr", "single"),
        ("sqrt", "OutMin", "-10"),
        ("sqrt", "OutMax", "10"),
    ] {
        let mut m = constant_through_sqrt("4", operator);
        set(&mut m, 2, key, value);
        let failure = sim_ir::compile(&m).unwrap_err();
        assert!(
            failure
                .diagnostics
                .iter()
                .any(|d| d.code == E_UNSUPPORTED_FEATURE
                    && d.message.contains(key)
                    && d.location.block == Some(BlockId(2))),
            "{:?}",
            failure.diagnostics
        );
    }
    // Algorithm settings inactive for the selected operation have no effect.
    let mut m = constant_through_sqrt("4", "sqrt");
    set(&mut m, 2, "OutputSignalType", "real");
    set(&mut m, 2, "OutDataTypeStr", "double");
    set(&mut m, 2, "SqrtAlgorithmType", "Exact");
    set(&mut m, 2, "RSqrtAlgorithmType", "Newton-Raphson");
    assert_sqrt_values(&m, &[2.0]);
}

#[test]
fn sqrt_slx_preserves_both_reciprocal_algorithm_spellings_before_compile() {
    use sim_core::diag::codes::E_UNSUPPORTED_FEATURE;
    for settings in [
        vec![("RsqrtAlgorithmType", "Newton-Raphson")],
        vec![("RSqrtAlgorithmType", "Newton-Raphson")],
        vec![
            ("RSqrtAlgorithmType", "Exact"),
            ("RsqrtAlgorithmType", "Newton-Raphson"),
        ],
        vec![
            ("RSqrtAlgorithmType", "Newton-Raphson"),
            ("RsqrtAlgorithmType", "Exact"),
        ],
    ] {
        let mut m = constant_through_sqrt("4", "rSqrt");
        for (key, value) in &settings {
            set(&mut m, 2, key, value);
        }
        let bytes = sim_slx::write_slx_bytes(&m, None).unwrap();
        let imported = sim_slx::read_slx_bytes(&bytes, "sqrt").unwrap();
        for preserved in [Some(&imported.preserved), None] {
            let bytes = sim_slx::write_slx_bytes(&imported.model, preserved).unwrap();
            let reopened = sim_slx::read_slx_bytes(&bytes, "sqrt").unwrap();
            let b = reopened.model.root.block(BlockId(2)).unwrap();
            for (key, value) in &settings {
                assert_eq!(
                    b.params.get(*key).map(String::as_str),
                    Some(*value),
                    "{key}"
                );
            }
            let failure = sim_ir::compile(&reopened.model).unwrap_err();
            assert!(
                failure
                    .diagnostics
                    .iter()
                    .any(|d| d.code == E_UNSUPPORTED_FEATURE
                        && d.message.contains("Newton-Raphson")
                        && d.location.block == Some(BlockId(2))),
                "{:?}",
                failure.diagnostics
            );
        }
    }
}

fn ramp_through_sqrt(sample_time: Option<&str>) -> Model {
    let mut m = constant_through_sqrt("0", "sqrt");
    m.root.blocks[0] =
        new_block(&System::default(), "Ramp", BlockId(1), Point::new(0.0, 0.0)).unwrap();
    m.config.stop_time = 0.5;
    m.config.output_step = 0.25;
    if let Some(value) = sample_time {
        set(&mut m, 2, "SampleTime", value);
    }
    m
}

#[test]
fn sqrt_explicit_discrete_sampling_holds_output_and_preserves_slx_timing() {
    for (value, start, stop, expected_time, expected) in [
        (
            "0.5",
            0.0,
            0.5,
            vec![0.0, 0.25, 0.5],
            vec![0.0, 0.0, 0.5_f64.sqrt()],
        ),
        (
            "[0.5, 0.125]",
            0.125,
            0.625,
            vec![0.125, 0.375, 0.625],
            vec![0.125_f64.sqrt(), 0.125_f64.sqrt(), 0.625_f64.sqrt()],
        ),
        ("[0.5, 0.25]", 0.25, 0.5, vec![0.25, 0.5], vec![0.5, 0.5]),
    ] {
        let mut m = ramp_through_sqrt(Some(value));
        m.config.start_time = start;
        m.config.stop_time = stop;
        let assert_waveform = |model: &Model| {
            let result = simulate_model(model).unwrap();
            assert_eq!(result.time, expected_time);
            assert_eq!(result.channels.len(), 1);
            assert_close(&result.channels[0].values, &expected, 1e-12);
        };
        assert_waveform(&m);
        let ir = sim_ir::compile(&m).unwrap().ir;
        let sqrt = ir.blocks.iter().find(|b| b.sid == BlockId(2)).unwrap();
        assert!(sqrt.held_output.is_some());
        assert_eq!(ir.num_disc_states, 0);
        assert_eq!(ir.num_held_outputs, 1);
        let bytes = sim_slx::write_slx_bytes(&m, None).unwrap();
        let imported = sim_slx::read_slx_bytes(&bytes, "sqrt_sample_time").unwrap();
        for preserved in [Some(&imported.preserved), None] {
            let bytes = sim_slx::write_slx_bytes(&imported.model, preserved).unwrap();
            let mut reopened = sim_slx::read_slx_bytes(&bytes, "sqrt_sample_time")
                .unwrap()
                .model;
            assert_eq!(
                reopened
                    .root
                    .block(BlockId(2))
                    .unwrap()
                    .params
                    .get("SampleTime")
                    .map(String::as_str),
                Some(value)
            );
            reopened.config.start_time = m.config.start_time;
            reopened.config.stop_time = m.config.stop_time;
            reopened.config.output_step = m.config.output_step;
            assert_waveform(&reopened);
        }
    }
}

#[test]
fn sqrt_without_initial_hit_is_rejected() {
    use sim_core::diag::codes::E_UNSUPPORTED_FEATURE;
    for value in ["[0.5, 0.125]", "[0.5, 0.25]"] {
        let m = ramp_through_sqrt(Some(value));
        let failure = sim_ir::compile(&m).unwrap_err();
        assert!(failure.diagnostics.iter().any(|d| {
            d.code == E_UNSUPPORTED_FEATURE
                && d.message.contains("initial sample hit")
                && d.location.block == Some(BlockId(2))
        }));
    }
}

#[test]
fn sqrt_explicit_constant_sampling_is_rejected_clearly() {
    use sim_core::diag::codes::E_UNSUPPORTED_FEATURE;
    let m = ramp_through_sqrt(Some("inf"));
    let failure = sim_ir::compile(&m).unwrap_err();
    assert!(
        failure
            .diagnostics
            .iter()
            .any(|d| d.code == E_UNSUPPORTED_FEATURE
                && d.message.contains("SampleTime")
                && d.location.block == Some(BlockId(2))),
        "{:?}",
        failure.diagnostics
    );
}

#[test]
fn sqrt_inherited_and_continuous_sampling_preserve_changing_waveform() {
    for value in [None, Some("-1"), Some("0")] {
        let m = ramp_through_sqrt(value);
        let assert_waveform = |model: &Model| {
            let result = simulate_model(model).unwrap();
            assert_eq!(result.time, vec![0., 0.25, 0.5]);
            assert_eq!(result.channels.len(), 1);
            assert_close(
                &result.channels[0].values,
                &[0., 0.5, 0.5_f64.sqrt()],
                1e-12,
            );
        };
        assert_waveform(&m);
        let bytes = sim_slx::write_slx_bytes(&m, None).unwrap();
        let mut imported = sim_slx::read_slx_bytes(&bytes, "sqrt_sample_time")
            .unwrap()
            .model;
        assert_eq!(
            imported
                .root
                .block(BlockId(2))
                .unwrap()
                .params
                .get("SampleTime")
                .map(String::as_str),
            value
        );
        // Time grid is a separate SLX config contract; set the same observed grid.
        imported.config.stop_time = m.config.stop_time;
        imported.config.output_step = m.config.output_step;
        assert_waveform(&imported);
    }
}

#[test]
fn sqrt_rejects_matrix_inputs_and_accepts_both_exact_aliases() {
    use sim_core::diag::codes::E_UNSUPPORTED_FEATURE;
    let m = constant_through_sqrt("[1 4; 9 16]", "sqrt");
    let assert_matrix_rejected = |model: &Model| {
        let failure = sim_ir::compile(model).unwrap_err();
        assert!(
            failure
                .diagnostics
                .iter()
                .any(|d| d.code == E_UNSUPPORTED_FEATURE && d.message.contains("matrix signals")),
            "{:?}",
            failure.diagnostics
        );
    };
    assert_matrix_rejected(&m);
    let bytes = sim_slx::write_slx_bytes(&m, None).unwrap();
    let imported = sim_slx::read_slx_bytes(&bytes, "sqrt_matrix").unwrap();
    assert_matrix_rejected(&imported.model);
    let mut m = constant_through_sqrt("[1 4 16]", "rSqrt");
    set(&mut m, 2, "RSqrtAlgorithmType", "Exact");
    set(&mut m, 2, "RsqrtAlgorithmType", "Exact");
    let bytes = sim_slx::write_slx_bytes(&m, None).unwrap();
    let mut imported = sim_slx::read_slx_bytes(&bytes, "sqrt_exact").unwrap().model;
    imported.config.stop_time = m.config.stop_time;
    imported.config.output_step = m.config.output_step;
    for key in ["RSqrtAlgorithmType", "RsqrtAlgorithmType"] {
        assert_eq!(
            imported
                .root
                .block(BlockId(2))
                .unwrap()
                .params
                .get(key)
                .map(String::as_str),
            Some("Exact")
        );
    }
    assert_sqrt_values(&imported, &[1.0, 0.5, 0.25]);
}
