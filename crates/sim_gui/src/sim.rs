//! Simulation session: compile → generate → run in background → load results.
use sim_codegen_py::{generate, CodegenOptions, GeneratedCode};
use sim_core::diag::{has_errors, Diagnostic};
use sim_core::model::Model;
use sim_runner::*;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Run phase.
pub enum SimPhase {
    /// No run yet.
    Idle,
    /// A run is in progress.
    Running {
        /// Handle to the running process.
        handle: RunHandle,
        /// Directory with the script and result files.
        out_dir: PathBuf,
        /// When the run started.
        started: Instant,
    },
    /// The last run has ended.
    Finished(SimSummary),
}

/// Result summary.
#[derive(Debug, Clone, PartialEq)]
pub struct SimSummary {
    /// How the run ended.
    pub status: RunStatus,
    /// Wall-clock duration of the run.
    pub elapsed: Duration,
    /// Error message, if the run failed.
    pub error: Option<String>,
    /// Number of logged time samples.
    pub samples: usize,
    /// Warning-mode assertion failures, independently of the run status.
    pub assertion_warnings: AssertionWarningReport,
}

/// Why a run could not start.
#[derive(Debug, Clone, PartialEq)]
pub enum StartError {
    /// The model has compile errors.
    Compile(Vec<Diagnostic>),
    /// No usable Python environment.
    Python(String),
    /// The script or output directory could not be written.
    Io(String),
    /// Another run is still in progress.
    AlreadyRunning,
}

/// Poll result.
#[derive(Debug, Clone, PartialEq)]
pub enum SimUpdate {
    /// Nothing new.
    None,
    /// New output lines from the running script.
    Log(Vec<String>),
    /// The run has ended.
    Done {
        /// Results, when the run succeeded and they could be read.
        results: Option<SimResults>,
        /// How the run ended.
        summary: SimSummary,
        /// Remaining output lines.
        log: Vec<String>,
    },
}

/// Simulation session.
pub struct SimSession {
    /// Current phase.
    pub phase: SimPhase,
    /// Detected Python interpreter; `None` until checked or when none was found.
    pub python: Option<PythonEnv>,
    /// Interpreter and timeout settings.
    pub runner_config: RunnerConfig,
    /// Script of the last run, for "Open generated script".
    pub last_script: Option<PathBuf>,
    counter: u32,
    /// Run directories this session created, oldest first (#215).
    run_dirs: Vec<PathBuf>,
}

impl Default for SimSession {
    fn default() -> Self {
        Self::new()
    }
}

/// temp_dir()/simpylink/<name>-<pid>-<counter>.
pub fn run_directory(model_name: &str, pid: u32, counter: u32) -> PathBuf {
    let stem = sim_ir::naming::script_file_name(model_name);
    let stem = stem.trim_end_matches(".py");
    std::env::temp_dir()
        .join("simpylink")
        .join(format!("{stem}-{pid}-{counter}"))
}

impl SimSession {
    /// New idle session.
    pub fn new() -> Self {
        SimSession {
            phase: SimPhase::Idle,
            python: None,
            runner_config: RunnerConfig::default(),
            last_script: None,
            counter: 0,
            run_dirs: vec![],
        }
    }
    /// Run directories created by this session that still exist, oldest first.
    pub fn run_directories(&self) -> &[PathBuf] {
        &self.run_dirs
    }
    /// Deletes every run directory except the newest `keep` ones.
    fn remove_run_dirs_except(&mut self, keep: usize) {
        let n = self.run_dirs.len().saturating_sub(keep);
        for dir in self.run_dirs.drain(..n) {
            // Best effort: a directory held open by another program stays behind.
            let _removed = std::fs::remove_dir_all(&dir);
        }
        if self
            .last_script
            .as_ref()
            .is_some_and(|s| !self.run_dirs.iter().any(|d| s.starts_with(d)))
        {
            self.last_script = None;
        }
    }
    /// Compile + generate (Ctrl+D).
    pub fn update_diagram(model: &Model) -> (Vec<Diagnostic>, Option<GeneratedCode>) {
        match sim_ir::compile(model) {
            Err(f) => (f.diagnostics, None),
            Ok(c) => match generate(&c.ir, &CodegenOptions::default()) {
                Ok(code) => (c.diagnostics, Some(code)),
                Err(e) => {
                    let mut d = c.diagnostics;
                    d.push(Diagnostic::error(
                        "E_CODEGEN",
                        e.to_string(),
                        Default::default(),
                    ));
                    (d, None)
                }
            },
        }
    }
    /// True while Python runs.
    pub fn is_running(&self) -> bool {
        matches!(self.phase, SimPhase::Running { .. })
    }
    /// Reserve a new directory atomically. The counter is only a candidate
    /// nonce: two sessions in this process (or a reused PID) can share a name.
    /// Only a successful create_dir grants ownership for writing and cleanup.
    fn reserve_run_directory(&mut self, model_name: &str) -> Result<PathBuf, StartError> {
        let pid = std::process::id();
        let root = std::env::temp_dir().join("simpylink");
        std::fs::create_dir_all(&root).map_err(|e| StartError::Io(e.to_string()))?;
        loop {
            self.counter = self.counter.checked_add(1).ok_or_else(|| {
                StartError::Io("simulation run directory counter exhausted".into())
            })?;
            let dir = run_directory(model_name, pid, self.counter);
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(dir),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(StartError::Io(e.to_string())),
            }
        }
    }

    /// Starts a run.
    pub fn start(&mut self, model: &Model) -> Result<Vec<Diagnostic>, StartError> {
        if self.is_running() {
            return Err(StartError::AlreadyRunning);
        }
        let (diags, code) = Self::update_diagram(model);
        let Some(code) = code.filter(|_| !has_errors(&diags)) else {
            return Err(StartError::Compile(diags));
        };
        if self.python.is_none() {
            let env = discover_python(&self.runner_config)
                .map_err(|e| StartError::Python(e.to_string()))?;
            check_environment(&env).map_err(|e| StartError::Python(e.to_string()))?;
            self.python = Some(env);
        }
        let Some(env) = self.python.clone() else {
            return Err(StartError::Python("no python".into()));
        };
        // Keep only the previous run's directory (its script may be open).
        self.remove_run_dirs_except(1);
        let dir = self.reserve_run_directory(&model.name)?;
        self.run_dirs.push(dir.clone());
        let script = dir.join(&code.file_name);
        std::fs::write(&script, &code.source).map_err(|e| StartError::Io(e.to_string()))?;
        let handle =
            RunHandle::start(&env, &script, &dir).map_err(|e| StartError::Python(e.to_string()))?;
        self.last_script = Some(script);
        self.phase = SimPhase::Running {
            handle,
            out_dir: dir,
            started: Instant::now(),
        };
        Ok(diags)
    }
    /// Collects events; returns Done once.
    pub fn poll(&mut self) -> SimUpdate {
        let SimPhase::Running {
            handle, out_dir, ..
        } = &mut self.phase
        else {
            return SimUpdate::None;
        };
        let mut log = vec![];
        let mut done = None;
        for ev in handle.poll_events() {
            match ev {
                RunEvent::Stdout(l) if !l.starts_with("SIMPYLINK:") => log.push(l),
                RunEvent::Stderr(l) if display_stderr_line(&l) => log.push(l),
                RunEvent::Finished(o) => done = Some(o),
                _ => {}
            }
        }
        if done.is_none() && handle.is_disconnected() {
            // The runner thread ended without reporting an outcome (#215).
            let summary = SimSummary {
                status: RunStatus::Failed {
                    exit_code: None,
                    message: "runner ended unexpectedly".into(),
                },
                elapsed: match &self.phase {
                    SimPhase::Running { started, .. } => started.elapsed(),
                    _ => Default::default(),
                },
                error: Some("runner ended unexpectedly".into()),
                samples: 0,
                assertion_warnings: Default::default(),
            };
            self.phase = SimPhase::Finished(summary.clone());
            return SimUpdate::Done {
                results: None,
                summary,
                log,
            };
        }
        let Some(o) = done else {
            return if log.is_empty() {
                SimUpdate::None
            } else {
                SimUpdate::Log(log)
            };
        };
        let (results, error) = match &o.status {
            RunStatus::Succeeded => match load_results(out_dir) {
                Ok(r) => (Some(r), None),
                Err(e) => (None, Some(e.to_string())),
            },
            RunStatus::Failed { message, .. } => (None, Some(message.clone())),
            RunStatus::Stopped => (None, None),
            RunStatus::TimedOut => (None, Some("timed out".into())),
        };
        let assertion_warnings = assertion_warnings(&o.stderr);
        log.extend(
            assertion_warnings
                .warnings
                .iter()
                .map(|w| format!("WARNING: {}", w.message())),
        );
        if let Some(msg) = assertion_warnings.omitted_message() {
            log.push(format!("WARNING: {msg}"));
        }
        let summary = SimSummary {
            assertion_warnings,
            status: o.status.clone(),
            elapsed: o.elapsed,
            error,
            samples: results.as_ref().map(|r| r.time.len()).unwrap_or(0),
        };
        self.phase = SimPhase::Finished(summary.clone());
        SimUpdate::Done {
            results,
            summary,
            log,
        }
    }
    /// Stops a running simulation.
    pub fn stop(&mut self) {
        if let SimPhase::Running { handle, .. } = &mut self.phase {
            handle.stop();
        }
    }
    /// Stops a running simulation and forgets it: no `SimUpdate::Done` follows.
    ///
    /// Used when the document is replaced (New / Open) or the window closes, so that
    /// results of the old model never reach the new one.
    pub fn abandon(&mut self) {
        self.stop();
        // Dropping the handle ends the child process tree before its directory goes.
        self.phase = SimPhase::Idle;
        self.remove_run_dirs_except(0);
    }
}

impl Drop for SimSession {
    fn drop(&mut self) {
        self.abandon();
    }
}
