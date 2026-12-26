//! SimSession lifecycle tests (Issue #67 §H-1).
use sim_core::json::load_from_path;
use sim_gui::sim::{run_directory, SimSession, SimUpdate, StartError};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/models")
        .join(name)
}

#[test]
fn update_diagram_returns_code_or_diagnostics() {
    let model = load_from_path(&fixture("step_gain_scope.json")).expect("load fixture");
    let (diags, code) = SimSession::update_diagram(&model);
    assert!(diags.is_empty(), "{diags:?}");
    let code = code.expect("generated code");
    assert_eq!(code.file_name, "step_gain_scope.py");
    assert!(code.source.contains("MODEL_NAME = \"step_gain_scope\""));

    let model = load_from_path(&fixture("algebraic_loop.json")).expect("load fixture");
    let (diags, code) = SimSession::update_diagram(&model);
    assert!(code.is_none());
    let loops: Vec<_> = diags
        .iter()
        .filter(|d| d.code == "E_ALGEBRAIC_LOOP")
        .collect();
    assert_eq!(loops.len(), 1, "{diags:?}");
}

#[test]
fn start_twice_reports_already_running() {
    let mut model = load_from_path(&fixture("step_gain_scope.json")).expect("load fixture");
    model.name = "start_twice".into();
    let mut sim = SimSession::new();
    sim.start(&model).expect("first start");
    assert_eq!(sim.start(&model), Err(StartError::AlreadyRunning));
    sim.stop();
    let t0 = Instant::now();
    while sim.is_running() && t0.elapsed() < Duration::from_secs(30) {
        sim.poll();
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!sim.is_running(), "run did not finish");
}

#[test]
fn start_algebraic_loop_is_a_compile_error() {
    let model = load_from_path(&fixture("algebraic_loop.json")).expect("load fixture");
    let mut sim = SimSession::new();
    match sim.start(&model) {
        Err(StartError::Compile(diags)) => {
            assert!(
                diags.iter().any(|d| d.code == "E_ALGEBRAIC_LOOP"),
                "{diags:?}"
            );
        }
        other => panic!("expected Compile error, got {other:?}"),
    }
    assert!(!sim.is_running());
}

#[test]
fn long_run_can_be_stopped() {
    let mut model = load_from_path(&fixture("step_gain_scope.json")).expect("load fixture");
    model.name = "long_run_stop".into();
    // Keep scheduler allocation bounded if the test is descheduled.
    model.config.stop_time = 250.0;
    model.config.output_step = 1e-3;
    let mut sim = SimSession::new();
    sim.start(&model).expect("start long run");
    std::thread::sleep(Duration::from_millis(100));
    assert!(sim.is_running());
    sim.stop();
    let t0 = Instant::now();
    let mut done = None;
    while done.is_none() && t0.elapsed() < Duration::from_secs(30) {
        if let SimUpdate::Done { summary, .. } = sim.poll() {
            done = Some(summary);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let summary = done.expect("run did not finish after stop");
    assert_eq!(summary.status, sim_runner::RunStatus::Stopped);
}

#[test]
fn run_directory_has_the_documented_suffix() {
    let dir = run_directory("m", 10, 3);
    assert!(
        dir.ends_with("simpylink/m-10-3"),
        "unexpected run directory {}",
        dir.display()
    );
}

// ---- #215: run directories and the run log

fn run_to_end(sim: &mut SimSession) {
    let t0 = Instant::now();
    while sim.is_running() && t0.elapsed() < Duration::from_secs(60) {
        sim.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!sim.is_running(), "run did not finish");
}

#[test]
fn old_run_directories_are_removed() {
    let mut model = load_from_path(&fixture("step_gain_scope.json")).expect("load fixture");
    model.name = "dir_cleanup".into();
    let mut sim = SimSession::new();
    let mut seen = vec![];
    for _ in 0..3 {
        sim.start(&model).expect("start");
        run_to_end(&mut sim);
        seen.push(sim.run_directories().last().cloned().expect("dir"));
    }
    // The newest two survive a start (the previous one is kept for its script).
    assert!(!seen[0].exists(), "{:?}", seen[0]);
    assert!(seen[1].exists() && seen[2].exists());
    assert_eq!(sim.run_directories(), &seen[1..]);
    sim.abandon();
    assert!(!seen[1].exists() && !seen[2].exists());
    assert!(sim.run_directories().is_empty());
}

#[test]
fn dropping_the_session_removes_its_run_directories() {
    let mut model = load_from_path(&fixture("step_gain_scope.json")).expect("load fixture");
    model.name = "dir_cleanup_drop".into();
    let mut sim = SimSession::new();
    sim.start(&model).expect("start");
    run_to_end(&mut sim);
    let dir = sim.run_directories()[0].clone();
    assert!(dir.exists());
    drop(sim);
    assert!(!dir.exists());
}

#[test]
fn run_log_is_capped() {
    use sim_gui::state::{AppState, MAX_RUN_LOG_LINES};
    let mut st = AppState::new();
    st.push_run_log((0..MAX_RUN_LOG_LINES + 5).map(|i| i.to_string()));
    assert_eq!(st.run_log.len(), MAX_RUN_LOG_LINES);
    assert_eq!(st.run_log.front().map(String::as_str), Some("5"));
    st.push_run_log(["last".to_string()]);
    assert_eq!(st.run_log.len(), MAX_RUN_LOG_LINES);
    assert_eq!(st.run_log.back().map(String::as_str), Some("last"));
}
