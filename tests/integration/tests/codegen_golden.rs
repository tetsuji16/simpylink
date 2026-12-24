//! Golden tests: generated Python must match the expected files byte for byte.
use sim_codegen_py::{generate, CodegenError, CodegenOptions};
use sim_integration::{assert_text_eq, fixtures_dir, load_fixture};

fn gen(name: &str) -> String {
    let ir = sim_ir::compile(&load_fixture(name))
        .unwrap_or_else(|f| panic!("{name}: {:?}", f.diagnostics))
        .ir;
    generate(
        &ir,
        &CodegenOptions {
            generator_version: "0.1.0".into(),
        },
    )
    .unwrap()
    .source
}

#[test]
fn goldens() {
    for name in [
        "step_gain_scope",
        "sum_constants",
        "const_integrator",
        "first_order_lag",
        "accumulator",
        "gain_constant",
        "gain_variable",
        "vector_gain_integrator",
    ] {
        let expected =
            std::fs::read_to_string(fixtures_dir().join("expected").join(format!("{name}.py")))
                .unwrap();
        let actual = gen(name);
        assert_text_eq(&actual, &expected, name);
        assert!(!actual.contains('\r'), "{name}: contains a carriage return");
        assert!(!actual.contains('\t'), "{name}: contains a tab");
        assert!(
            actual.lines().all(|l| !l.ends_with(' ')),
            "{name}: contains trailing spaces"
        );
    }
}

#[test]
fn file_name_is_derived_from_model_name() {
    let ir = sim_ir::compile(&load_fixture("step_gain_scope"))
        .unwrap()
        .ir;
    let code = generate(&ir, &CodegenOptions::default()).unwrap();
    assert_eq!(code.file_name, "step_gain_scope.py");
}

#[test]
fn nan_gain_is_rejected() {
    let mut ir = sim_ir::compile(&load_fixture("step_gain_scope"))
        .unwrap()
        .ir;
    let gain = ir
        .blocks
        .iter_mut()
        .find(|b| matches!(b.kind, sim_ir::IrBlockKind::Gain { .. }))
        .expect("step_gain_scope contains a Gain block");
    gain.kind = sim_ir::IrBlockKind::Gain { gain: f64::NAN };
    match generate(&ir, &CodegenOptions::default()) {
        Err(CodegenError::InvalidNumber(msg)) => assert!(msg.contains("NaN"), "{msg}"),
        other => panic!("expected InvalidNumber, got {other:?}"),
    }
}

#[test]
fn model_name_quotes_are_escaped() {
    let mut model = load_fixture("gain_constant");
    model.name = "my\"model\\dir".into();
    let ir = sim_ir::compile(&model).unwrap().ir;
    let src = generate(&ir, &CodegenOptions::default()).unwrap().source;
    assert!(
        src.contains("Model: my'model\\\\dir"),
        "docstring model name is not escaped:\n{src}"
    );
    assert!(
        src.contains("MODEL_NAME = \"my\\\"model\\\\dir\""),
        "MODEL_NAME is not escaped:\n{src}"
    );
}

#[test]
fn quoted_model_name_compiles() {
    let mut model = load_fixture("gain_constant");
    model.name = "my\"model\\dir".into();
    let ir = sim_ir::compile(&model).unwrap().ir;
    let code = generate(&ir, &CodegenOptions::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(&code.file_name);
    std::fs::write(&path, &code.source).unwrap();
    let env = sim_runner::discover_python(&sim_runner::RunnerConfig::default())
        .expect("Python 3.10+ is required for the generated-code tests");
    let output = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-m")
        .arg("py_compile")
        .arg(&path)
        .output()
        .expect("failed to start Python");
    assert!(
        output.status.success(),
        "py_compile failed for {}:\n{}",
        code.file_name,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn deterministic_and_clean() {
    let a = gen("pi_loop");
    assert_eq!(a, gen("pi_loop"));
    assert!(!a.contains('\r') && !a.contains('\t'));
    assert!(a.lines().all(|l| !l.ends_with(' ')));
}

#[test]
fn unconnected_input_reads_zero() {
    let mut m = load_fixture("sum_constants");
    m.root.lines.retain(|l| l.id.0 != 2);
    let ir = sim_ir::compile(&m).unwrap().ir;
    let src = generate(&ir, &CodegenOptions::default()).unwrap().source;
    assert!(src.contains("    sum_3 = constant_1 - 0.0\n"));
}

/// #204: an IR that refers to an undeclared signal is reported, not a panic.
#[test]
fn undeclared_signal_is_an_internal_error() {
    let mut ir = sim_ir::compile(&load_fixture("step_gain_scope"))
        .unwrap_or_else(|f| panic!("{:?}", f.diagnostics))
        .ir;
    ir.signals.clear();
    let err = generate(
        &ir,
        &CodegenOptions {
            generator_version: "0.1.0".into(),
        },
    )
    .unwrap_err();
    assert!(matches!(err, CodegenError::Internal(_)), "{err:?}");
    assert!(err.to_string().starts_with("internal error: "));
}

/// #156: the Model variables section lists scalars and matrices in name order.
#[test]
fn model_variables_section() {
    use sim_core::expr::{Matrix, Value};
    let mut ir = sim_ir::compile(&load_fixture("step_gain_scope"))
        .unwrap_or_else(|f| panic!("{:?}", f.diagnostics))
        .ir;
    ir.variables = vec![
        sim_ir::IrVariable {
            name: "M".into(),
            expr: "[1 2; 3 4]".into(),
            value: Value::Matrix(Matrix {
                rows: 2,
                cols: 2,
                data: vec![1.0, 2.0, 3.0, 4.0],
            }),
        },
        sim_ir::IrVariable {
            name: "az.Umax".into(),
            expr: "3/2".into(),
            value: Value::Scalar(1.5),
        },
    ];
    let src = generate(
        &ir,
        &CodegenOptions {
            generator_version: "0.1.0".into(),
        },
    )
    .unwrap()
    .source;
    let m = src
        .find("    \"M\": [[1.0, 2.0], [3.0, 4.0]],  # M = [1 2; 3 4]\n")
        .expect("M line");
    let a = src
        .find("    \"az.Umax\": 1.5,  # az.Umax = 3/2\n")
        .expect("az.Umax line");
    assert!(m < a);
}

#[test]
fn scheduler_decimal_metadata_keeps_public_legacy_default() {
    let ir = sim_ir::compile(&load_fixture("step_gain_scope"))
        .unwrap()
        .ir;
    let code = generate(&ir, &CodegenOptions::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(&code.file_name);
    std::fs::write(&script, &code.source).unwrap();
    let env = sim_runner::discover_python(&sim_runner::RunnerConfig::default()).unwrap();
    let output = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-c")
        .arg(
            r#"
import runpy, sys
m = runpy.run_path(sys.argv[1])
f = m['major_time_points']
g = f.__globals__
expected = f()
assert all(len(point) == 3 for point in expected)
assert all(f(point[0]) == [point] for point in expected)
assert g.pop('SCHEDULE_TIME_DECIMALS')
assert f() == expected
"#,
        )
        .arg(script)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn scheduler_metadata_uses_compiler_rate_and_offset_decimal_spelling() {
    let mut m = load_fixture("accumulator");
    m.config.start_time = 270323614415810.63;
    m.config.stop_time = m.config.start_time + 1e8;
    m.config.output_step = 5e7;
    m.root
        .blocks
        .iter_mut()
        .find(|b| b.sid.0 == 3)
        .unwrap()
        .params
        .insert(
            "SampleTime".into(),
            "[1000000000000000,270323614415810.63]".into(),
        );
    let ir = sim_ir::compile(&m).unwrap().ir;
    let source = generate(&ir, &CodegenOptions::default()).unwrap().source;
    assert!(source.contains("270323614415810.63: \"270323614415810.63\""));
    assert!(source.contains("1000000000000000"));
}

#[test]
fn automatic_span_grid_direct_queries_preserve_authoritative_exact_keys() {
    let mut m = load_fixture("first_order_lag");
    m.config.start_time = 2.9821037503698467;
    m.config.stop_time = 4.416319217118058;
    m.config.output_step = 0.02868430933496423;
    m.config.solver = sim_core::model::SolverKind::Ode4;
    let ir = sim_ir::compile(&m).unwrap().ir;
    assert!(ir.config.auto_span_step);
    let code = generate(&ir, &CodegenOptions::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(&code.file_name);
    std::fs::write(&script, &code.source).unwrap();
    let env = sim_runner::discover_python(&sim_runner::RunnerConfig::default()).unwrap();
    let output = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-c")
        .arg(
            r#"
import runpy, sys
from fractions import Fraction
m = runpy.run_path(sys.argv[1])
f = m['major_time_points']
points = f(exact=True)
start, stop = Fraction('2.9821037503698467'), Fraction('4.416319217118058')
output = Fraction('0.02868430933496423')
assert len(points) <= 101
assert [p[3] for p in points if p[1]] == [start + k*output for k in range(50)] + [stop]
assert all(f(p[0], exact=True) == [p] for p in points)
assert points[-1][3] == stop
"#,
        )
        .arg(script)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn automatic_subdivisions_choose_nearest_exact_tick_for_each_emitted_float() {
    for start in [1e16, -1e16] {
        for span in [2.0, 4.0, 6.0, 8.0] {
            let mut m = load_fixture("const_integrator");
            m.config.start_time = start;
            m.config.stop_time = start + span;
            m.config.output_step = span;
            m.config.solver = sim_core::model::SolverKind::Ode4;
            let ir = sim_ir::compile(&m).unwrap().ir;
            let code = generate(&ir, &CodegenOptions::default()).unwrap();
            let dir = tempfile::tempdir().unwrap();
            let script = dir.path().join(&code.file_name);
            std::fs::write(&script, &code.source).unwrap();
            let env = sim_runner::discover_python(&sim_runner::RunnerConfig::default()).unwrap();
            let output = std::process::Command::new(&env.program)
                .args(&env.prefix_args)
                .args([
                    "-c",
                    r#"
import runpy, sys
from fractions import Fraction
m = runpy.run_path(sys.argv[1])
f = m['major_time_points']
start = Fraction(m['START_TIME'])
stop = Fraction(m['STOP_TIME'])
mesh = [start + (stop - start) * k / 50 for k in range(51)]
expected = []
for value in sorted(set(map(float, mesh))):
    # Output endpoints outrank automatic subdivisions; otherwise nearest
    # exact rational subdivision wins, with earlier exact tick on a tie.
    q = Fraction(value)
    tick = min((t for t in mesh if float(t) == value), key=lambda t: (abs(t-q), t))
    expected.append((value, q in (start, stop), (), tick))
points = f(exact=True)
assert points == expected, (points, expected)
assert all(f(p[0], exact=True) == [p] for p in points)
assert all(f(p[0]) == [p[:3]] for p in points)
"#,
                ])
                .arg(script)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
