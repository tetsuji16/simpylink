//! Assertion local controls at accepted simulation sample points.
use sim_core::diag::codes::E_UNSUPPORTED_FEATURE;
use sim_core::geom::Point;
use sim_core::ids::{BlockId, LineId};
use sim_core::library::new_block;
use sim_core::model::{Line, Model, PortRef, SolverKind, System};
use sim_integration::{e2e::assert_close, load_fixture};
use sim_runner::{
    discover_python, load_results, run_blocking, RunOutcome, RunStatus, RunnerConfig, SimResults,
};

fn wire(id: u32, src: u32, dst: u32) -> Line {
    Line {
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
    }
}

fn assertion_model(source_type: &str, params: &[(&str, &str)]) -> Model {
    let mut m = Model::new("assertion");
    m.config.stop_time = 2.0;
    m.config.output_step = 0.5;
    let mut source = new_block(
        &System::default(),
        source_type,
        BlockId(1),
        Point::new(0.0, 0.0),
    )
    .unwrap();
    for (k, v) in params {
        source.params.insert((*k).into(), (*v).into());
    }
    let mut a = new_block(
        &System::default(),
        "Assertion",
        BlockId(2),
        Point::new(40.0, 0.0),
    )
    .unwrap();
    a.name = "Check \"quoted\"".into();
    let scope = new_block(
        &System::default(),
        "Scope",
        BlockId(3),
        Point::new(80.0, 0.0),
    )
    .unwrap();
    m.root.blocks = vec![source, a, scope];
    m.root.lines = vec![wire(1, 1, 2), wire(2, 1, 3)];
    m.next_sid = 4;
    m.next_line_id = 3;
    m
}

fn set(m: &mut Model, id: u32, key: &str, value: &str) {
    m.root
        .block_mut(BlockId(id))
        .unwrap()
        .params
        .insert(key.into(), value.into());
}

fn execute(m: &Model) -> (RunOutcome, Option<SimResults>) {
    let ir = sim_ir::compile(m)
        .unwrap_or_else(|f| panic!("{:?}", f.diagnostics))
        .ir;
    let code = sim_codegen_py::generate(&ir, &sim_codegen_py::CodegenOptions::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(&code.file_name);
    std::fs::write(&path, code.source).unwrap();
    let env = discover_python(&RunnerConfig::default()).unwrap();
    let outcome = run_blocking(&env, &path, dir.path(), None).unwrap();
    let results = if outcome.status == RunStatus::Succeeded {
        Some(load_results(dir.path()).unwrap())
    } else {
        None
    };
    (outcome, results)
}

#[test]
fn assertion_zero_stops_and_nonzero_including_negative_values_pass() {
    for input in ["0", "[-1 0 2]"] {
        let m = assertion_model("Constant", &[("Value", input)]);
        let (out, r) = execute(&m);
        assert!(r.is_none());
        match out.status {
            RunStatus::Failed { message, .. } => assert!(
                message.contains("Assertion Check \"quoted\" (SID 2) failed at t=0.0"),
                "{message}"
            ),
            other => panic!("{other:?}"),
        }
    }
    for input in ["-2", "[-1 2 3]"] {
        let m = assertion_model("Constant", &[("Value", input)]);
        let (out, r) = execute(&m);
        assert_eq!(out.status, RunStatus::Succeeded);
        assert!(out.stderr.iter().all(|l| !l.contains("Assertion")));
        assert_eq!(r.unwrap().time, vec![0.0, 0.5, 1.0, 1.5, 2.0]);
    }
}

#[test]
fn warning_continues_from_actual_breakpoint_and_is_bounded_per_block() {
    let mut m = assertion_model("Step", &[("Time", "0.75"), ("Before", "1"), ("After", "0")]);
    set(&mut m, 2, "stopWhenAssertionFail", "off");
    let (out, r) = execute(&m);
    assert_eq!(out.status, RunStatus::Succeeded);
    let messages = sim_runner::assertion_warnings(&out.stderr);
    assert_eq!(messages.count(), 1, "{:?}", out.stderr);
    assert_eq!(messages.warnings[0].sid, 2);
    assert_eq!(messages.warnings[0].time, 0.75);
    assert_eq!(messages.warnings[0].name, "Check \"quoted\"");
    let r = r.unwrap();
    assert_close(&r.time, &[0.0, 0.5, 1.0, 1.5, 2.0], 0.0);
    assert_close(&r.channels[0].values, &[1.0, 1.0, 0.0, 0.0, 0.0], 0.0);
    // Restarting the same model must report its first failure again.
    let (out, _) = execute(&m);
    assert_eq!(sim_runner::assertion_warnings(&out.stderr).count(), 1);
}

#[test]
fn assertion_discrete_offset_only_checks_its_hits() {
    let mut m = assertion_model("Step", &[("Time", "0.2"), ("Before", "0"), ("After", "1")]);
    set(&mut m, 2, "SampleTime", "[0.5 0.25]");
    let (out, _) = execute(&m);
    assert_eq!(out.status, RunStatus::Succeeded, "{out:?}");
    set(&mut m, 1, "Time", "0.3");
    let (out, _) = execute(&m);
    match out.status {
        RunStatus::Failed { message, .. } => {
            assert!(message.contains("SID 2) failed at t=0.25"), "{message}")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn disabled_assertion_does_not_add_a_rate_or_execute_callback() {
    let mut m = assertion_model("Constant", &[("Value", "0")]);
    set(&mut m, 2, "enabled", "off");
    set(&mut m, 2, "AssertionFailFcn", "error('never executed')");
    set(&mut m, 2, "SampleTime", "[0.2 0.1]");
    let ir = sim_ir::compile(&m).unwrap().ir;
    assert!(ir.discrete_rates.is_empty());
    let code = sim_codegen_py::generate(&ir, &sim_codegen_py::CodegenOptions::default()).unwrap();
    assert!(!code.source.contains("never executed"));
    let (out, r) = execute(&m);
    assert_eq!(out.status, RunStatus::Succeeded);
    assert!(out.stderr.iter().all(|l| !l.contains("Assertion")));
    assert_close(&r.unwrap().time, &[0.0, 0.5, 1.0, 1.5, 2.0], 0.0);
    set(&mut m, 2, "enabled", "on");
    let e = sim_ir::compile(&m).unwrap_err();
    assert!(
        e.diagnostics.iter().any(|d| d.code == E_UNSUPPORTED_FEATURE
            && d.message.contains("AssertionFailFcn")
            && d.location.block == Some(BlockId(2))),
        "{:?}",
        e.diagnostics
    );
}

#[test]
fn integrator_derivative_stages_do_not_trigger_assertion_side_effects() {
    let mut m = load_fixture("const_integrator");
    m.config.solver = SolverKind::Ode4;
    m.config.fixed_step = Some(2.0);
    m.config.output_step = 2.0;
    m.config.stop_time = 2.0;
    set(&mut m, 1, "Value", "-1");
    set(&mut m, 2, "InitialCondition", "1");
    let a = new_block(&m.root, "Assertion", BlockId(4), Point::new(250.0, 0.0)).unwrap();
    m.root.blocks.push(a);
    m.root.lines.push(wire(3, 2, 4));
    m.next_sid = 5;
    m.next_line_id = 4;
    // The RK4 stages at t=1 have state 0, but the accepted mesh points are
    // t=0 and t=2 with states +1 and -1. Only accepted points are checked.
    let (out, r) = execute(&m);
    assert_eq!(out.status, RunStatus::Succeeded, "{out:?}");
    let r = r.unwrap();
    assert_close(&r.time, &[0.0, 2.0], 0.0);
    assert_close(&r.channels[0].values, &[1.0, -1.0], 1e-12);
}

#[test]
fn continuous_assertion_observes_explicit_discrete_held_value_not_live_input() {
    let mut m = assertion_model("Step", &[("Time", "0.25"), ("Before", "1"), ("After", "0")]);
    m.config.stop_time = 1.0;
    m.config.output_step = 0.25;
    let mut gain = new_block(&m.root, "Gain", BlockId(4), Point::new(20.0, 30.0)).unwrap();
    gain.params.insert("Gain".into(), "1".into());
    gain.params.insert("SampleTime".into(), "0.5".into());
    m.root.blocks.push(gain);
    m.root.lines = vec![wire(1, 1, 4), wire(2, 4, 2), wire(3, 4, 3)];
    m.next_sid = 5;
    m.next_line_id = 4;
    set(&mut m, 2, "SampleTime", "0");
    set(&mut m, 2, "stopWhenAssertionFail", "off");
    let ir = sim_ir::compile(&m).unwrap().ir;
    let gain = ir.blocks.iter().find(|b| b.sid == BlockId(4)).unwrap();
    let assertion = ir.blocks.iter().find(|b| b.sid == BlockId(2)).unwrap();
    assert!(gain.held_output.is_some());
    assert!(assertion.held_output.is_none());
    let (out, r) = execute(&m);
    assert_eq!(out.status, RunStatus::Succeeded, "{out:?}");
    let warnings = sim_runner::assertion_warnings(&out.stderr);
    assert_eq!(warnings.count(), 1);
    assert_eq!(warnings.warnings[0].time, 0.5);
    let r = r.unwrap();
    assert_close(&r.time, &[0.0, 0.25, 0.5, 0.75, 1.0], 0.0);
    assert_close(&r.channels[0].values, &[1.0, 1.0, 0.0, 0.0, 0.0], 0.0);
    set(&mut m, 2, "stopWhenAssertionFail", "on");
    let (out, _) = execute(&m);
    match out.status {
        RunStatus::Failed { message, .. } => {
            assert!(message.contains("SID 2) failed at t=0.5"), "{message}")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn assertion_detects_indexed_workspace_nonoutput_knot_once() {
    let mut m = assertion_model(
        "FromWorkspace",
        &[
            ("VariableName", "input_table"),
            ("OutputAfterFinalValue", "Holding final value"),
        ],
    );
    m.variables.insert("values".into(), "[1 0 1]".into());
    m.variables.insert(
        "input_table".into(),
        "[0 values(1);0.4 values(2);1 values(3)]".into(),
    );
    set(&mut m, 2, "stopWhenAssertionFail", "off");
    let (out, r) = execute(&m);
    assert_eq!(out.status, RunStatus::Succeeded, "{out:?}");
    let warnings = sim_runner::assertion_warnings(&out.stderr);
    assert_eq!(warnings.count(), 1);
    assert_eq!(warnings.warnings[0].time, 0.4);
    let r = r.unwrap();
    assert_eq!(r.time, [0.0, 0.5, 1.0, 1.5, 2.0]);
    assert_close(
        &r.channels[0].values,
        &[1.0, 1.0 / 6.0, 1.0, 1.0, 1.0],
        1e-12,
    );
    set(&mut m, 2, "stopWhenAssertionFail", "on");
    let (out, _) = execute(&m);
    match out.status {
        RunStatus::Failed { message, .. } => {
            assert!(message.contains("SID 2) failed at t=0.4"), "{message}")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn actual_zero_crossing_restart_does_not_repeat_assertion_checks_at_solver_probes() {
    let mut m = load_fixture("switch_clock_integrator");
    m.config.stop_time = 2.0;
    m.config.output_step = 0.5;
    let mut assertion =
        new_block(&m.root, "Assertion", BlockId(7), Point::new(200.0, 30.0)).unwrap();
    assertion
        .params
        .insert("stopWhenAssertionFail".into(), "off".into());
    m.root.blocks.push(assertion);
    m.root.lines.push(wire(6, 4, 7));
    m.next_sid = 8;
    m.next_line_id = 7;
    let ir = sim_ir::compile(&m).unwrap().ir;
    let code = sim_codegen_py::generate(&ir, &sim_codegen_py::CodegenOptions::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(&code.file_name);
    std::fs::write(&script, code.source).unwrap();
    let env = discover_python(&RunnerConfig::default()).unwrap();
    let probe = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-c")
        .arg(
            r#"
import runpy, sys
m = runpy.run_path(sys.argv[1])
g = m['simulate'].__globals__
original_check = g['_check_assertions']
original_solve = g['solve_ivp']
checks, roots = [], []
def check(t, y, hits, first, warned):
    checks.append((t, first))
    original_check(t, y, hits, first, warned)
def solve(*args, **kwargs):
    sol = original_solve(*args, **kwargs)
    if sol.status == 1:
        for event, times in zip(kwargs['events'], sol.t_events):
            if getattr(event, 'direction', 0.0) != 1:
                roots.extend(times)
    return sol
g['_check_assertions'] = check
g['solve_ivp'] = solve
times, values = m['simulate']()
assert checks == [(0.0, True), (0.5, False), (1.0, False), (1.5, False), (2.0, False)], checks
assert any(abs(t-1.234) < 1e-9 for t in roots), roots
assert list(times) == [0., 0.5, 1., 1.5, 2.]
assert abs(values[-1, 0] - 0.766) < 1e-9, values
"#,
        )
        .arg(&script)
        .output()
        .unwrap();
    assert!(
        probe.status.success(),
        "{}",
        String::from_utf8_lossy(&probe.stderr)
    );
    let stderr: Vec<String> = String::from_utf8_lossy(&probe.stderr)
        .lines()
        .map(str::to_owned)
        .collect();
    let warnings = sim_runner::assertion_warnings(&stderr);
    assert_eq!(warnings.count(), 1);
    assert_eq!(warnings.warnings[0].sid, 7);
    assert_eq!(warnings.warnings[0].time, 0.0);
}
