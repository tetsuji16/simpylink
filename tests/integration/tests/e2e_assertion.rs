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
