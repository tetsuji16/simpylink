//! Runner types.
use std::path::PathBuf;
use std::time::Duration;

/// Runner configuration.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunnerConfig {
    /// Python interpreter; `None` searches the usual names.
    pub python: Option<PathBuf>,
    /// Wall-clock limit; `None` means no limit.
    pub timeout: Option<Duration>,
}

/// A Python interpreter.
#[derive(Debug, Clone, PartialEq)]
pub struct PythonEnv {
    /// Executable to start (e.g. `python3` or `py`).
    pub program: PathBuf,
    /// Arguments placed before the script (e.g. `-3` for `py`).
    pub prefix_args: Vec<String>,
    /// Version reported by `--version`.
    pub version: String,
}

/// Result of the environment check.
#[derive(Debug, Clone, PartialEq)]
pub struct EnvReport {
    /// Python version, e.g. `3.12.1`.
    pub python_version: String,
    /// NumPy version; `None` when NumPy is not installed.
    pub numpy_version: Option<String>,
    /// SciPy version; `None` when SciPy is not installed.
    pub scipy_version: Option<String>,
}

/// Event from a running simulation.
#[derive(Debug, Clone, PartialEq)]
pub enum RunEvent {
    /// The process has started.
    Started,
    /// One line of standard output.
    Stdout(String),
    /// One line of standard error.
    Stderr(String),
    /// The process has ended.
    Finished(RunOutcome),
}

/// Final status of a run.
#[derive(Debug, Clone, PartialEq)]
pub enum RunStatus {
    /// The script exited with status 0.
    Succeeded,
    /// The script exited with an error.
    Failed {
        /// Process exit code; `None` when killed by a signal.
        exit_code: Option<i32>,
        /// Human-readable reason.
        message: String,
    },
    /// The run was stopped by the user.
    Stopped,
    /// The run exceeded its timeout and was killed.
    TimedOut,
}

/// Outcome of a run.
#[derive(Debug, Clone, PartialEq)]
pub struct RunOutcome {
    /// How the run ended.
    pub status: RunStatus,
    /// Captured standard output lines.
    pub stdout: Vec<String>,
    /// Captured standard error lines.
    pub stderr: Vec<String>,
    /// Wall-clock time from start to end.
    pub elapsed: Duration,
}

/// One logged channel.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    /// Channel name.
    pub name: String,
    /// SID of the logging block.
    pub block_sid: u32,
    /// Input port of the logging block (1-based).
    pub port: u32,
    /// 1-based element of a vector signal, `None` for a scalar (#164).
    pub element: Option<u32>,
    /// One value per time sample.
    pub values: Vec<f64>,
}

/// Loaded simulation results.
#[derive(Debug, Clone, PartialEq)]
pub struct SimResults {
    /// Model name.
    pub model: String,
    /// Sample times in seconds.
    pub time: Vec<f64>,
    /// Logged channels, each as long as `time`.
    pub channels: Vec<Channel>,
}

impl SimResults {
    /// Channel by name.
    pub fn channel(&self, name: &str) -> Option<&Channel> {
        self.channels.iter().find(|c| c.name == name)
    }
}

/// Runner errors.
#[derive(Debug, thiserror::Error)]
pub enum RunnerError {
    #[error("Python 3.10+ was not found (tried: {tried:?}). Set SIMPYLINK_PYTHON or choose Python in Settings.")]
    /// No usable Python interpreter.
    PythonNotFound {
        /// Commands that were tried.
        tried: Vec<String>,
    },
    #[error("Python package '{name}' is missing. Install with: {hint}")]
    /// A required Python package is missing.
    MissingPackage {
        /// Package name, e.g. `numpy`.
        name: String,
        /// Command that installs it.
        hint: String,
    },
    #[error("failed to start Python: {0}")]
    /// The process could not be started.
    Spawn(String),
    #[error("I/O error: {0}")]
    /// File system error.
    Io(#[from] std::io::Error),
}

/// Result-file errors.
#[derive(Debug, thiserror::Error)]
pub enum ResultsError {
    #[error("results file missing: {0}")]
    /// A result file is missing.
    Missing(String),
    /// The file exists but cannot be read (permissions, a directory, ...).
    #[error("cannot read {path}: {message}")]
    Io {
        /// Path of the file.
        path: String,
        /// Operating system message.
        message: String,
    },
    #[error("invalid results.meta.json: {0}")]
    /// The metadata JSON is malformed.
    Meta(String),
    #[error("invalid results.csv at line {line}: {message}")]
    /// The CSV file is malformed.
    Csv {
        /// Line number, from 1.
        line: usize,
        /// What is wrong.
        message: String,
    },
    #[error("simulation reported error: {0}")]
    /// The script reported an error in the metadata.
    Reported(String),
}
