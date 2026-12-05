//! #162: vector signals run as NumPy arrays in the generated Python.
use sim_codegen_py::{generate, CodegenOptions};
use sim_core::model::Model;
use sim_integration::e2e::{assert_close, simulate_model};
use sim_integration::load_fixture;
use sim_runner::{discover_python, RunnerConfig};
use std::process::Command;

/// Runs `check` after loading the generated module of `model` as `m`; returns stdout.
fn run_python(model: &Model, check: &str) -> String {
    let ir = sim_ir::compile(model).unwrap().ir;
    let code = generate(&ir, &CodegenOptions::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("generated_model.py");
    std::fs::write(&script, &code.source).unwrap();
    let env = discover_python(&RunnerConfig::default()).unwrap();
    let program = format!(
        "import importlib.util, sys\n\
         spec = importlib.util.spec_from_file_location('m', sys.argv[1])\n\
         m = importlib.util.module_from_spec(spec)\n\
         spec.loader.exec_module(m)\n\
         import numpy as np\n{check}\n"
    );
    let out = Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-c")
        .arg(program)
        .arg(&script)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn vector_gain_integrator_logs_the_first_element() {
    let r = simulate_model(&load_fixture("vector_gain_integrator")).unwrap();
    assert_close(&r.channels[0].values, &[0.0, 1.0, 2.0], 1e-6);
}

#[test]
fn vector_gain_integrator_state_matches_the_analytic_solution() {
    let out = run_python(
        &load_fixture("vector_gain_integrator"),
        "from scipy.integrate import solve_ivp\n\
         d = np.array(m.D0, dtype=float)\n\
         sol = solve_ivp(lambda t, x: m.compute_derivatives(t, x, d, 0.0), (0.0, 1.0),\n\
                         np.array(m.X0, dtype=float), rtol=1e-9, atol=1e-12)\n\
         x = sol.y[:, -1]\n\
         assert np.allclose(x, [2.0, 4.0, 6.0], atol=1e-6), x\n\
         print(len(m.X0))",
    );
    assert_eq!(out, "3");
}

fn defaults(block_type: &str) -> std::collections::BTreeMap<String, String> {
    sim_core::library::spec(block_type)
        .unwrap()
        .params
        .iter()
        .map(|p| (p.name.to_string(), p.default.to_string()))
        .collect()
}

fn abs_saturate() -> Model {
    // Constant [1 -2] -> Abs -> Saturate(1.5, -1.5) -> Scope
    let mut m = load_fixture("vector_gain_integrator");
    m.name = "vector_abs_saturate".into();
    for b in &mut m.root.blocks {
        match b.block_type.as_str() {
            "Constant" => {
                b.params.insert("Value".into(), "[1 -2]".into());
            }
            "Gain" => {
                b.block_type = "Abs".into();
                b.name = "Abs".into();
                b.params = defaults("Abs");
            }
            "Integrator" => {
                b.block_type = "Saturate".into();
                b.name = "Saturation".into();
                b.params = defaults("Saturate");
                b.params.insert("UpperLimit".into(), "1.5".into());
                b.params.insert("LowerLimit".into(), "-1.5".into());
            }
            _ => {}
        }
    }
    m
}

#[test]
fn vector_abs_saturate_runs_element_wise() {
    let m = abs_saturate();
    let r = simulate_model(&m).unwrap();
    assert_close(&r.channels[0].values, &[1.0, 1.0, 1.0], 1e-12);
    let ir = sim_ir::compile(&m).unwrap().ir;
    let sat = ir
        .signals
        .iter()
        .find(|s| s.var_name.starts_with("saturation"))
        .map(|s| s.var_name.clone())
        .unwrap();
    let out = run_python(
        &m,
        &format!(
            "y = m.compute_outputs(0.0, np.array(m.X0, dtype=float), np.array(m.D0, dtype=float), 0.0)\n\
             print([float(v) for v in y['{sat}']])"
        ),
    );
    assert_eq!(out, "[1.0, 1.5]");
}
