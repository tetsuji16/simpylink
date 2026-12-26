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
fn simultaneous_sessions_of_same_model_own_independent_results_and_cleanup() {
    let mut first_model = load_from_path(&fixture("step_gain_scope.json")).expect("load fixture");
    // Use a unique test model name, but deliberately give both sessions the same name.
    let unique = tempfile::tempdir().unwrap();
    first_model.name = unique
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    first_model.config.stop_time = 1.5;
    let mut second_model = first_model.clone();
    second_model.config.stop_time = 250.0;
    // Match the reported wrong terminal time, without large shared result allocations.
    second_model.config.output_step = 1.0;
    let mut first = SimSession::new();
    let mut second = SimSession::new();
    first.start(&first_model).expect("first start");
    second.start(&second_model).expect("second start");
    let first_dir = first.run_directories()[0].clone();
    let second_dir = second.run_directories()[0].clone();
    assert_ne!(
        first_dir, second_dir,
        "independent live sessions must own distinct directories"
    );
    assert!(first_dir.is_dir() && second_dir.is_dir());
    let first_script = first.last_script.clone().unwrap();
    let second_script = second.last_script.clone().unwrap();
    assert_ne!(first_script, second_script);

    fn terminal(sim: &mut SimSession) -> f64 {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if let SimUpdate::Done {
                results, summary, ..
            } = sim.poll()
            {
                assert_eq!(
                    summary.status,
                    sim_runner::RunStatus::Succeeded,
                    "{summary:?}"
                );
                return *results.expect("actual generated run").time.last().unwrap();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("run did not finish");
    }

    assert_eq!(terminal(&mut first), 1.5);
    assert_eq!(terminal(&mut second), 250.0);
    first.abandon();
    assert!(!first_dir.exists());
    assert!(second_dir.is_dir() && second_script.is_file());

    // Exercise abandonment while both sessions are in the Running phase. Reuse
    // the already detected interpreters; bound the canceled run like the stop
    // regression and keep the independent run's output size small.
    let mut canceled_model = first_model.clone();
    canceled_model.config.stop_time = 250.0;
    canceled_model.config.output_step = 1e-3;
    first.start(&canceled_model).expect("start run to abandon");
    second.start(&second_model).expect("start independent run");
    assert!(first.is_running() && second.is_running());
    let canceled_dir = first.run_directories().last().unwrap().clone();
    let independent_dir = second.run_directories().last().unwrap().clone();
    let independent_script = second.last_script.clone().unwrap();
    let independent_source = std::fs::read(&independent_script).unwrap();
    assert_ne!(canceled_dir, independent_dir);
    first.abandon();
    assert!(!first.is_running());
    assert_eq!(first.poll(), SimUpdate::None);
    assert!(!canceled_dir.exists());
    assert!(second.is_running());
    assert_eq!(
        std::fs::read(&independent_script).unwrap(),
        independent_source
    );
    assert_eq!(terminal(&mut second), 250.0);
    drop(second);
    assert!(!second_dir.exists());
    assert!(!independent_dir.exists());
}

#[test]
fn preexisting_run_directory_is_not_owned_or_overwritten() {
    let mut model = load_from_path(&fixture("step_gain_scope.json")).expect("load fixture");
    let unique = tempfile::tempdir().unwrap();
    model.name = unique
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let foreign = run_directory(&model.name, std::process::id(), 1);
    std::fs::create_dir_all(foreign.parent().unwrap()).unwrap();
    std::fs::create_dir(&foreign).unwrap();
    struct RemoveTestDirectory(PathBuf);
    impl Drop for RemoveTestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = RemoveTestDirectory(foreign.clone());
    let sentinel = foreign.join("foreign.txt");
    std::fs::write(&sentinel, "not owned by this session").unwrap();
    let mut sim = SimSession::new();
    sim.start(&model)
        .expect("start must reserve another directory");
    let owned = sim.run_directories()[0].clone();
    assert_ne!(owned, foreign, "preexisting path is never owned");
    sim.abandon();
    assert!(!owned.exists());
    assert_eq!(
        std::fs::read_to_string(sentinel).unwrap(),
        "not owned by this session"
    );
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
