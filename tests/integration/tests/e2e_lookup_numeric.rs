//! Finite scalar numerical accuracy of the existing 1-D Lookup Table subset.
use sim_core::geom::Point;
use sim_core::ids::{BlockId, LineId};
use sim_core::library::new_block;
use sim_core::model::{Line, Model, PortRef, System};
use sim_integration::e2e::simulate_model;

fn lookup(input: &str, bp: &str, table: &str, interp: &str, extrap: &str) -> Model {
    let mut model = Model::new("lookup_numeric");
    model.config.stop_time = 0.1;
    model.config.output_step = 0.1;
    let mut constant = new_block(
        &System::default(),
        "Constant",
        BlockId(1),
        Point::new(0.0, 0.0),
    )
    .unwrap();
    constant.params.insert("Value".into(), input.into());
    let mut lookup = new_block(
        &System::default(),
        "Lookup_n-D",
        BlockId(2),
        Point::new(50.0, 0.0),
    )
    .unwrap();
    for (k, v) in [
        ("BreakpointsForDimension1", bp),
        ("Table", table),
        ("InterpMethod", interp),
        ("ExtrapMethod", extrap),
    ] {
        lookup.params.insert(k.into(), v.into());
    }
    let scope = new_block(
        &System::default(),
        "Scope",
        BlockId(3),
        Point::new(100.0, 0.0),
    )
    .unwrap();
    model.root.blocks = vec![constant, lookup, scope];
    model.root.lines = [(1, 1, 2), (2, 2, 3)]
        .into_iter()
        .map(|(id, src, dst)| Line {
            id: LineId(id),
            src: PortRef {
                block: BlockId(src),
                port: 1,
            },
            dst: Some(PortRef {
                block: BlockId(dst),
                port: 1,
            }),
            points: vec![],
            branches: vec![],
            name: String::new(),
        })
        .collect();
    model.next_sid = 4;
    model.next_line_id = 3;
    model
}

fn check_cases(cases: &[(&str, &str, &str, &str, &str, f64)]) {
    let mut discrepancies = Vec::new();
    for &(input, bp, table, interp, extrap, expected) in cases {
        let model = lookup(input, bp, table, interp, extrap);
        match simulate_model(&model) {
            Ok(result) => {
                assert_eq!(result.time, [0.0, 0.1]);
                assert_eq!(result.channels.len(), 1);
                let values = &result.channels[0].values;
                if values.len() != 2 || values.iter().any(|v| v.to_bits() != expected.to_bits()) {
                    discrepancies.push(format!("{interp}/{extrap}: input {input}, bp {bp}, table {table}, expected {expected:?}, actual {values:?}"));
                }
            }
            Err(error) => discrepancies.push(format!(
                "{interp}/{extrap}: input {input}, bp {bp}, table {table}: {error}"
            )),
        }
    }
    assert!(discrepancies.is_empty(), "{discrepancies:#?}");
}

#[test]
fn affine_lookup_uses_finite_mathematical_result_without_intermediate_overflow() {
    // Identity tables independently give y=u exactly, including extrapolation.
    // Opposite large endpoints have a representable midpoint even though
    // their difference cannot be represented as a binary64 intermediate.
    check_cases(&[
        (
            "1e307",
            "[0 1e308]",
            "[0 1e308]",
            "Linear point-slope",
            "Linear",
            1e307,
        ),
        (
            "0",
            "[-1e308 1e308]",
            "[-1e308 1e308]",
            "Linear Lagrange",
            "Linear",
            0.0,
        ),
        (
            "5e-301",
            "[0 1e-300]",
            "[0 1e-300]",
            "Linear point-slope",
            "Linear",
            5e-301,
        ),
        (
            "5e-324",
            "[0 1e-323]",
            "[0 1e-323]",
            "Linear Lagrange",
            "Linear",
            f64::from_bits(1),
        ),
        (
            "-1e307",
            "[0 1e308]",
            "[0 1e308]",
            "Linear point-slope",
            "Linear",
            -1e307,
        ),
        (
            "3e-300",
            "[1e-300 2e-300]",
            "[1e-300 2e-300]",
            "Linear Lagrange",
            "Linear",
            3e-300,
        ),
        (
            "1.7e308",
            "[-1e308 1e308]",
            "[7 7]",
            "Linear Lagrange",
            "Linear",
            7.0,
        ),
        (
            "1e307",
            "[-1e308 1e308]",
            "[1e308 -1e308]",
            "Linear point-slope",
            "Linear",
            -1e307,
        ),
        (
            "0",
            "[0 1 2]",
            "[-1e308 1e308 -1e308]",
            "Linear point-slope",
            "Linear",
            -1e308,
        ),
        (
            "1",
            "[0 1 2]",
            "[-1e308 1e308 -1e308]",
            "Linear point-slope",
            "Linear",
            1e308,
        ),
        (
            "2",
            "[0 1 2]",
            "[-1e308 1e308 -1e308]",
            "Linear Lagrange",
            "Linear",
            -1e308,
        ),
        (
            "1.5",
            "[0 1 2]",
            "[0 10 40]",
            "Linear point-slope",
            "Clip",
            25.0,
        ),
        ("3", "[0 1 2]", "[0 10 40]", "Linear Lagrange", "Clip", 40.0),
        // A genuine out-of-range mathematical result is not a finite case.
        (
            "2",
            "[0 1]",
            "[0 1e308]",
            "Linear point-slope",
            "Linear",
            f64::INFINITY,
        ),
        (
            "-2",
            "[0 1]",
            "[0 1e308]",
            "Linear point-slope",
            "Linear",
            f64::NEG_INFINITY,
        ),
    ]);
}

#[test]
fn nearest_lookup_selects_by_exact_distance_and_preserves_upper_ties() {
    check_cases(&[
        (
            "1.5e308",
            "[1e308 1.6e308]",
            "[10 20]",
            "Nearest",
            "Clip",
            20.0,
        ),
        // Endpoints are one ULP apart; input exactly the lower endpoint.
        (
            "1",
            "[1 1.0000000000000002]",
            "[10 20]",
            "Nearest",
            "Clip",
            10.0,
        ),
        // Three ULPs apart; the first interior float is closer to lower,
        // but the naive midpoint rounds down to exactly that float.
        (
            "1.0000000000000004",
            "[1.0000000000000002 1.0000000000000009]",
            "[10 20]",
            "Nearest",
            "Clip",
            10.0,
        ),
        ("0", "[0 5e-324]", "[10 20]", "Nearest", "Clip", 10.0),
        ("5e-324", "[0 1e-323]", "[10 20]", "Nearest", "Clip", 20.0),
        ("0.5", "[0 1]", "[10 20]", "Nearest", "Clip", 20.0),
        (
            "0.49999999999999994",
            "[0 1]",
            "[10 20]",
            "Nearest",
            "Clip",
            10.0,
        ),
        ("-1", "[0 1]", "[10 20]", "Nearest", "Linear", 10.0),
        ("2", "[0 1]", "[10 20]", "Nearest", "Linear", 20.0),
    ]);
}

#[test]
fn from_workspace_and_lookup_share_coefficients_without_changing_source_contract() {
    let mut model = lookup(
        "0",
        "[0 1e308]",
        "[0 1e308]",
        "Linear point-slope",
        "Linear",
    );
    let mut workspace = new_block(
        &System::default(),
        "FromWorkspace",
        BlockId(1),
        Point::new(0.0, 0.0),
    )
    .unwrap();
    workspace
        .params
        .insert("VariableName".into(), "[0 0;0.1 1e308]".into());
    workspace.params.insert("SampleTime".into(), "0".into());
    workspace
        .params
        .insert("OutputAfterFinalValue".into(), "Holding final value".into());
    model.root.blocks[0] = workspace;
    model.config.output_step = 0.05;
    let ir = sim_ir::compile(&model).unwrap().ir;
    let code = sim_codegen_py::generate(&ir, &sim_codegen_py::CodegenOptions::default()).unwrap();
    assert_eq!(code.source.matches("def _affine_coefficients(").count(), 1);
    let actual = simulate_model(&model).unwrap();
    assert_eq!(actual.time, [0.0, 0.05, 0.1]);
    assert_eq!(actual.channels[0].values, [0.0, 5e307, 1e308]);
}

#[test]
fn exact_affine_rounding_retains_cancellation_residual_and_subnormal_tie() {
    check_cases(&[
        (
            "0.5000000000000001",
            "[0 1]",
            "[-1e308 1e308]",
            "Linear Lagrange",
            "Linear",
            1e308 * 2.0_f64.powi(-52),
        ),
        (
            "0.5",
            "[0 1]",
            "[5e-324 1e-323]",
            "Linear point-slope",
            "Linear",
            f64::from_bits(2),
        ),
    ]);
}

#[test]
fn generated_affine_integer_ratio_and_nearest_threshold_match_independent_exact_oracle() {
    use sim_runner::{discover_python, RunnerConfig};
    let m = lookup("0", "[0 1]", "[0 1]", "Linear point-slope", "Linear");
    let ir = sim_ir::compile(&m).unwrap().ir;
    let code = sim_codegen_py::generate(&ir, &sim_codegen_py::CodegenOptions::default()).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(&code.file_name);
    std::fs::write(&path, code.source).unwrap();
    let env = discover_python(&RunnerConfig::default()).unwrap();
    let probe=std::process::Command::new(&env.program)
        .args(&env.prefix_args).arg("-c").arg(r#"
import math, random, runpy, struct, sys
from fractions import Fraction
g = runpy.run_path(sys.argv[1])
rng = random.Random(340)
def finite():
    while True:
        value = struct.unpack('>d', rng.getrandbits(64).to_bytes(8, 'big'))[0]
        if math.isfinite(value):
            return value
def rounded(exact):
    try:
        return float(exact)
    except OverflowError:
        return -math.inf if exact < 0 else math.inf
def bits(value):
    return struct.pack('>d', value)

count = 0
while count < 6000:
    x0, x1 = sorted([finite(), finite()])
    if x0 == x1:
        continue
    y0, y1, u = finite(), finite(), finite()
    # Independent point-slope rational, not the cached coefficients or
    # the integer numerator/denominator constructed by the generated code.
    exact = Fraction(y0) + (Fraction(u)-Fraction(x0)) * (Fraction(y1)-Fraction(y0)) / (Fraction(x1)-Fraction(x0))
    expected = rounded(exact)
    actual = g['_affine_value'](u, x0, x1, y0, y1)
    assert bits(actual) == bits(expected), (x0,x1,y0,y1,u,actual,expected)
    midpoint = float((Fraction(x0)+Fraction(x1))/2)
    for query in [x0, x1, midpoint, math.nextafter(midpoint,-math.inf), math.nextafter(midpoint,math.inf)]:
        if x0 <= query <= x1:
            # Compare exact distances, with upper preference for equal distance.
            expected = 20.0 if Fraction(query)-Fraction(x0) >= Fraction(x1)-Fraction(query) else 10.0
            actual = g['_lookup1d'](query,[x0,x1],[10.0,20.0],'nearest','clip')
            assert actual == expected, (x0,x1,query,actual,expected)
    count += 1
assert g['_affine_coefficients'].cache_info().currsize == 4096
assert g['_lookup1d_upper_threshold'].cache_info().currsize == 4096
print('6000 independent affine ratios and nearest boundaries; both caches bounded')
"#).arg(&path).output().unwrap();
    assert!(
        probe.status.success(),
        "{}",
        String::from_utf8_lossy(&probe.stderr)
    );
}

#[test]
fn affine_lookup_preserves_raw_signed_zero_at_knots_and_rounds_exact_zero_elsewhere() {
    check_cases(&[
        (
            "0",
            "[0 1]",
            "[-0.0 0.0]",
            "Linear point-slope",
            "Linear",
            -0.0,
        ),
        (
            "1",
            "[0 1]",
            "[0.0 -0.0]",
            "Linear Lagrange",
            "Linear",
            -0.0,
        ),
        (
            "1",
            "[0 1 2]",
            "[0.0 -0.0 0.0]",
            "Linear point-slope",
            "Linear",
            -0.0,
        ),
        (
            "0.5",
            "[0 1]",
            "[-0.0 -0.0]",
            "Linear Lagrange",
            "Linear",
            0.0,
        ),
        (
            "0.5",
            "[0 1]",
            "[-0.0 0.0]",
            "Linear point-slope",
            "Linear",
            0.0,
        ),
        (
            "-1",
            "[0 1]",
            "[-0.0 0.0]",
            "Linear point-slope",
            "Linear",
            0.0,
        ),
        (
            "0.75",
            "[0 1]",
            "[-5e-324 0]",
            "Linear point-slope",
            "Linear",
            -0.0,
        ),
    ]);
}
