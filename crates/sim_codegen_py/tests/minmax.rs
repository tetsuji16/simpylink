//! MinMax conformance for scalar and flat vector signals (MathWorks R2026b).
//! Build a real model, compile IR, generate standalone Python and exercise the
//! actual compute_outputs with an independent numerical oracle.
use sim_codegen_py::{generate, CodegenOptions};
use sim_core::diag::codes::E_DIMENSION;
use sim_core::geom::Point;
use sim_core::ids::{BlockId, LineId};
use sim_core::library::new_block;
use sim_core::model::{Block, Line, Model, PortRef, System};
use std::ffi::OsString;
use std::io::Write;
use std::process::{Command, Stdio};

fn block(sid: u32, kind: &str, params: &[(&str, &str)]) -> Block {
    let mut b = new_block(&System::default(), kind, BlockId(sid), Point::new(0.0, 0.0))
        .unwrap_or_else(|e| panic!("{kind}: {e}"));
    b.name = format!("{kind}{sid}");
    for (key, value) in params {
        b.params.insert((*key).into(), (*value).into());
    }
    b
}

fn port(block: u32, port: u32) -> PortRef {
    PortRef {
        block: BlockId(block),
        port,
    }
}

fn model(values: &[&str], function: &str) -> Model {
    let mut m = Model::new("minmax");
    m.config.stop_time = 1.0;
    m.config.output_step = 0.5;
    let minmax = values.len() as u32 + 1;
    let scope = minmax + 1;
    for (i, value) in values.iter().enumerate() {
        m.root
            .blocks
            .push(block(i as u32 + 1, "Constant", &[("Value", value)]));
    }
    m.root.blocks.push(block(
        minmax,
        "MinMax",
        &[
            ("Function", function),
            ("Inputs", &values.len().to_string()),
        ],
    ));
    m.root.blocks.push(block(scope, "Scope", &[]));
    for i in 1..=values.len() as u32 {
        m.root.lines.push(Line {
            id: LineId(i),
            src: port(i, 1),
            dst: Some(port(minmax, i)),
            points: vec![],
            branches: vec![],
            name: String::new(),
        });
    }
    m.root.lines.push(Line {
        id: LineId(minmax),
        src: port(minmax, 1),
        dst: Some(port(scope, 1)),
        points: vec![],
        branches: vec![],
        name: String::new(),
    });
    m
}

struct Case {
    source: String,
    output: String,
    constants: Vec<String>,
}

fn compile_case(values: &[&str], function: &str, width: usize) -> Case {
    compile_model(&model(values, function), values.len(), function, width)
}

fn compile_model(m: &Model, count: usize, function: &str, width: usize) -> Case {
    let ir = sim_ir::compile(m)
        .unwrap_or_else(|f| panic!("{function}: {:?}", f.diagnostics))
        .ir;
    let b = ir.blocks.iter().find(|b| b.block_type == "MinMax").unwrap();
    assert_eq!(b.width, width);
    let output = ir.signals.iter().find(|s| s.id == b.outputs[0]).unwrap();
    assert_eq!(output.width, width);
    let constants = (1..=count as u32)
        .map(|id| {
            let b = ir.blocks.iter().find(|b| b.sid == BlockId(id)).unwrap();
            format!("{}_VALUE", b.var_base.to_uppercase())
        })
        .collect();
    Case {
        source: generate(&ir, &CodegenOptions::default()).unwrap().source,
        output: output.var_name.clone(),
        constants,
    }
}

fn python_check(case: &Case, assertions: &str) {
    let configured = std::env::var_os("SIMPYLINK_PYTHON");
    let candidates: Vec<(OsString, Vec<&str>)> =
        if let Some(p) = configured.filter(|p| !p.is_empty()) {
            vec![(p, vec![])]
        } else if cfg!(windows) {
            vec![
                ("python".into(), vec![]),
                ("py".into(), vec!["-3"]),
                ("python3".into(), vec![]),
            ]
        } else {
            vec![("python3".into(), vec![]), ("python".into(), vec![])]
        };
    // Feed the actual generated script over stdin, not a hand-rewritten block.
    // Execute under a non-main name to test the real compute_outputs without
    // serializing NaNs into result files (a different runtime contract).
    let harness = "import sys\nns = {'__name__': 'minmax_test'}\nexec(sys.stdin.read(), ns)\nexec(sys.argv[1], ns)";
    for (program, prefix) in candidates {
        let child = Command::new(program)
            .args(prefix)
            .arg("-c")
            .arg(harness)
            .arg(assertions)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => panic!("could not start Python: {e}"),
        };
        child
            .stdin
            .take()
            .unwrap()
            .write_all(case.source.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "Python numerical oracle: {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    panic!("Python interpreter unavailable for generated MinMax regression");
}

fn output_expression(case: &Case) -> String {
    format!(
        "compute_outputs(0.0, np.array([]), np.array([]), 0.0)[{:?}]",
        case.output
    )
}

#[test]
fn minmax_scalar_nan_rule_is_independent_of_port_order() {
    for function in ["min", "max"] {
        let case = compile_case(&["1", "2"], function, 1);
        let (a, b) = (&case.constants[0], &case.constants[1]);
        let value = output_expression(&case);
        let finite = if function == "min" { 1 } else { 2 };
        python_check(&case, &format!(
            "v = {value}\nassert isinstance(v, float) and v == {finite}, v\n{a} = float('nan')\n{b} = 2.0\nv = {value}\nassert isinstance(v, float) and v == 2.0, v\n{a} = 2.0\n{b} = float('nan')\nv = {value}\nassert isinstance(v, float) and v == 2.0, v\n{a} = float('nan')\nv = {value}\nassert isinstance(v, float) and np.isnan(v), v"
        ));
        let single = compile_case(&["3"], function, 1);
        let v = output_expression(&single);
        python_check(&single, &format!(
            "v = {v}\nassert isinstance(v, float) and v == 3.0, v\n{} = float('nan')\nv = {v}\nassert isinstance(v, float) and np.isnan(v), v", single.constants[0]
        ));
    }
}

#[test]
fn minmax_vector_reduction_and_scalar_expansion() {
    for function in ["min", "max"] {
        let one = compile_case(&["[1 -4 3]"], function, 1);
        let v = output_expression(&one);
        let expected = if function == "min" { -4 } else { 3 };
        let nan_expected = if function == "min" { 2 } else { 3 };
        python_check(&one, &format!(
            "v = {v}\nassert isinstance(v, float) and v == {expected}, v\n{0} = np.array([float('nan'), 2.0, 3.0])\nv = {v}\nassert isinstance(v, float) and v == {nan_expected}, v\n{0} = np.array([np.nan, np.nan, np.nan])\nv = {v}\nassert isinstance(v, float) and np.isnan(v), v",
            one.constants[0]
        ));
        let many = compile_case(&["[1 -4 3]", "2", "[-2 5 0]"], function, 3);
        let v = output_expression(&many);
        let expected = if function == "min" {
            "[-2,-4,0]"
        } else {
            "[2,5,3]"
        };
        python_check(&many, &format!(
            "v = {v}\nassert isinstance(v, np.ndarray) and v.shape == (3,), type(v)\nnp.testing.assert_equal(v, np.array({expected}))\n{0} = np.array([np.nan, 2.0, np.nan])\n{1} = np.nan\n{2} = np.array([3.0, np.nan, np.nan])\nv = {v}\nassert isinstance(v, np.ndarray) and v.shape == (3,), type(v)\nnp.testing.assert_equal(v, np.array([3.0, 2.0, np.nan]))",
            many.constants[0], many.constants[1], many.constants[2]
        ));
    }
}

#[test]
fn minmax_rejects_inconsistent_nonscalar_dimensions() {
    let failure = sim_ir::compile(&model(&["[1 2]", "[1 2 3]"], "min")).unwrap_err();
    assert!(
        failure.diagnostics.iter().any(|d| d.code == E_DIMENSION),
        "{:?}",
        failure.diagnostics
    );
}

#[test]
fn minmax_infinity_and_unconnected_input_default() {
    for function in ["min", "max"] {
        let case = compile_case(&["1", "2"], function, 1);
        let (a, b) = (&case.constants[0], &case.constants[1]);
        let v = output_expression(&case);
        let expected = if function == "min" {
            "-np.inf"
        } else {
            "np.inf"
        };
        python_check(&case, &format!(
            "{a} = -np.inf\n{b} = np.inf\nv = {v}\nassert isinstance(v, float) and v == {expected}, v\n{a} = np.nan\nv = {v}\nassert isinstance(v, float) and v == np.inf, v\n{a} = -np.inf\n{b} = np.nan\nv = {v}\nassert isinstance(v, float) and v == -np.inf, v"
        ));
        let mut m = model(&["[-2 3]", "100"], function);
        // Preserve the existing codegen convention: an unconnected input is
        // 0.0. Its scalar value expands when another input is a vector.
        m.root.lines.retain(|line| line.id != LineId(2));
        let disconnected = compile_model(&m, 2, function, 2);
        let v = output_expression(&disconnected);
        let expected = if function == "min" { "[-2,0]" } else { "[0,3]" };
        python_check(&disconnected, &format!(
            "v = {v}\nassert isinstance(v, np.ndarray) and v.shape == (2,), type(v)\nnp.testing.assert_equal(v, np.array({expected}))"
        ));
    }
}
