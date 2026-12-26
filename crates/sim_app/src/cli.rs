//! Command line interface (DES-01 §5).
#[path = "report.rs"]
mod report;
use clap::{Parser, Subcommand};
use report::print_diagnostics;
use sim_codegen_py::{generate, CodegenOptions};
use sim_core::model::Model;
use sim_runner::{
    check_environment, discover_python, load_results, run_blocking, RunStatus, RunnerConfig,
};
use std::path::{Component, Path, PathBuf};

/// Top-level CLI.
#[derive(Parser, Debug)]
#[command(
    name = "simpylink",
    version,
    about = "Open-source block diagram simulator"
)]
pub struct Cli {
    #[command(subcommand)]
    /// Subcommand to run; `None` opens the GUI.
    pub command: Option<CliCommand>,
}

/// Subcommands.
#[derive(Subcommand, Debug, PartialEq)]
pub enum CliCommand {
    /// Open the GUI
    Gui {
        /// Model file to open (JSON or SLX)
        file: Option<PathBuf>,
    },
    /// Generate Python code from a model JSON
    Codegen {
        /// Model JSON to generate code from
        model: PathBuf,
        #[arg(short = 'o', long = "output")]
        /// Path of the Python file to write
        output: PathBuf,
    },
    /// Generate, run and check a model
    Run {
        /// Model JSON to simulate
        model: PathBuf,
        #[arg(long = "out-dir")]
        /// Directory for new result files (existing outputs are never overwritten)
        out_dir: PathBuf,
        #[arg(long)]
        /// Python interpreter to use (default: auto-detect)
        python: Option<PathBuf>,
        #[arg(long = "keep-script")]
        /// Publish the generated script too, without overwriting an existing file
        keep_script: bool,
        /// Give up after this many seconds (default: no limit)
        #[arg(long, value_parser = parse_timeout)]
        timeout: Option<f64>,
    },
    /// Serve the Model Context Protocol on stdin/stdout (for AI assistants)
    Mcp,
    /// Check the Python environment
    CheckPython {
        #[arg(long)]
        /// Python interpreter to check (default: auto-detect)
        python: Option<PathBuf>,
    },
}

/// Exit code of a successful command.
pub const EXIT_OK: i32 = 0;
/// Exit code of a failed simulation run.
pub const EXIT_RUN_FAILED: i32 = 1;
/// Exit code of a model that does not compile.
pub const EXIT_MODEL_ERROR: i32 = 3;
/// Exit code of an I/O error.
pub const EXIT_IO_ERROR: i32 = 4;
/// Exit code of a broken Python environment.
pub const EXIT_PYTHON_ENV: i32 = 5;

/// Parses `--timeout`: a positive, finite number of seconds that fits a `Duration`.
fn parse_timeout(raw: &str) -> Result<f64, String> {
    let bad = || format!("timeout must be a positive number of seconds, got '{raw}'");
    let secs = raw.trim().parse::<f64>().map_err(|_| bad())?;
    timeout_duration(secs).map_err(|_| bad())?;
    Ok(secs)
}

fn timeout_duration(secs: f64) -> Result<std::time::Duration, ()> {
    if !secs.is_finite() || secs <= 0.0 {
        return Err(());
    }
    std::time::Duration::try_from_secs_f64(secs).map_err(|_| ())
}

fn build(model_path: &Path) -> Result<(Model, sim_codegen_py::GeneratedCode), i32> {
    let model = sim_core::json::load_from_path(model_path).map_err(|e| {
        eprintln!("error[E_IO]: {e}");
        EXIT_IO_ERROR
    })?;
    let compiled = match sim_ir::compile(&model) {
        Ok(c) => c,
        Err(f) => {
            print_diagnostics(&f.diagnostics, &model);
            return Err(EXIT_MODEL_ERROR);
        }
    };
    print_diagnostics(&compiled.diagnostics, &model);
    let code = generate(&compiled.ir, &CodegenOptions::default()).map_err(|e| {
        eprintln!("error[E_CODEGEN]: {e}");
        EXIT_MODEL_ERROR
    })?;
    Ok((model, code))
}

// An output with a missing intermediate directory may resolve to an existing
// file once that directory is created (e.g. new_sub/../model.json). Resolve a
// prospective path for identity comparison only, never for the actual write.
// Ambiguous/unresolvable components fall back to the ordinary filesystem check
// after parent creation.
fn prospective_existing_path(output: &Path) -> Option<PathBuf> {
    let absolute = std::path::absolute(output).ok()?;
    for ancestor in absolute.ancestors() {
        let mut resolved = match std::fs::canonicalize(ancestor) {
            Ok(path) => path,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        let suffix = absolute.strip_prefix(ancestor).ok()?;
        // Some platforms already normalize ordinary parent components when
        // making a path absolute.
        if suffix.as_os_str().is_empty() {
            return Some(resolved);
        }
        if !suffix
            .components()
            .any(|component| component == Component::ParentDir)
        {
            return None;
        }
        for component in suffix.components() {
            // A file is not a traversable directory. Missing components can
            // be folded prospectively, but never guess through other errors.
            match std::fs::metadata(&resolved) {
                Ok(meta) if meta.is_dir() => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                _ => return None,
            }
            match component {
                Component::Normal(name) => {
                    resolved.push(name);
                    match std::fs::canonicalize(&resolved) {
                        Ok(path) => resolved = path,
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                        Err(_) => return None,
                    }
                }
                Component::ParentDir => {
                    resolved.pop();
                }
                Component::CurDir => {}
                _ => return None,
            }
        }
        return std::fs::metadata(&resolved).ok().map(|_| resolved);
    }
    None
}

// Code generation permits replacing a distinct output file, but it must
// never replace the model just read as its input. Compare file identity rather
// than path spelling ("sub/../model.json" may be the same ordinary file).
fn check_codegen_destination(model: &Path, output: &Path) -> std::io::Result<()> {
    let same = match std::fs::metadata(output) {
        Ok(_) => same_file::is_same_file(model, output)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            match prospective_existing_path(output) {
                Some(existing) => same_file::is_same_file(model, existing)?,
                None => false,
            }
        }
        Err(error) => return Err(error),
    };
    if same {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("output must not be the input model: {}", output.display()),
        ));
    }
    Ok(())
}

/// `simpylink codegen`.
pub fn run_codegen(model: &Path, output: &Path) -> i32 {
    let (_, code) = match build(model) {
        Ok(x) => x,
        Err(c) => return c,
    };
    if let Err(e) = check_codegen_destination(model, output) {
        eprintln!("error[E_IO]: {e}");
        return EXIT_IO_ERROR;
    }
    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Err(e) = std::fs::create_dir_all(parent) {
            eprintln!("error[E_IO]: {e}");
            return EXIT_IO_ERROR;
        }
    }
    // Creating a missing intermediate directory can make a path like
    // new_sub/../model.json resolve to the existing source. Check again now.
    if let Err(e) = check_codegen_destination(model, output) {
        eprintln!("error[E_IO]: {e}");
        return EXIT_IO_ERROR;
    }
    if let Err(e) = std::fs::write(output, code.source) {
        eprintln!("error[E_IO]: {e}");
        return EXIT_IO_ERROR;
    }
    println!("wrote {}", output.display());
    EXIT_OK
}

/// Formats one channel summary line.
///
/// A channel whose samples are all NaN / Inf has no range to report, so the line says
/// `no finite samples` instead of `min inf max -inf` (#207).
fn channel_summary(c: &sim_runner::Channel) -> String {
    let fin: Vec<f64> = c.values.iter().copied().filter(|v| v.is_finite()).collect();
    match (
        fin.iter().copied().reduce(f64::min),
        fin.iter().copied().reduce(f64::max),
    ) {
        (Some(min), Some(max)) => format!(
            "  {}: min {}, max {}, final {}",
            c.name,
            min,
            max,
            c.values.last().copied().unwrap_or(f64::NAN)
        ),
        _ => format!("  {}: no finite samples", c.name),
    }
}

// Do not follow symlinks: even a dangling link already owns this name.
fn require_new_outputs(directory: &Path, names: &[&str]) -> std::io::Result<()> {
    for name in names {
        let path = directory.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(_) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    format!(
                        "output already exists: {}; choose a new --out-dir",
                        path.display()
                    ),
                ))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

// Reject links and special files before any read (a FIFO would block outside
// the runner timeout), and again before publishing the staged outputs.
fn require_regular_outputs(stage: &Path, names: &[&str]) -> std::io::Result<()> {
    for name in names {
        let path = stage.join(name);
        if !std::fs::symlink_metadata(&path)?.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("staged output is not a regular file: {}", path.display()),
            ));
        }
    }
    Ok(())
}

// A fresh staging directory on the destination filesystem contains complete
// validated bytes. Hard links publish each file atomically without replacing
// an entry; the metadata is linked last. There is no portable atomic multi-file
// commit into an existing directory. If a concurrent outside writer wins a
// name, report any newly published files and never unlink a destination.
fn publish_outputs(stage: &Path, directory: &Path, names: &[&str]) -> std::io::Result<()> {
    require_new_outputs(directory, names)?;
    require_regular_outputs(stage, names)?;
    let mut published = Vec::new();
    for name in names {
        if let Err(error) = std::fs::hard_link(stage.join(name), directory.join(name)) {
            return Err(std::io::Error::new(
                error.kind(),
                format!(
                    "could not publish {} without overwriting: {error}; published by this run: [{}]; choose a new --out-dir",
                    directory.join(name).display(), published.join(", ")
                ),
            ));
        }
        published.push(*name);
    }
    Ok(())
}

/// `simpylink run`.
pub fn run_run(
    model: &Path,
    out_dir: &Path,
    python: Option<&Path>,
    keep_script: bool,
    timeout: Option<std::time::Duration>,
) -> i32 {
    let (m, code) = match build(model) {
        Ok(x) => x,
        Err(c) => return c,
    };
    let cfg = RunnerConfig {
        python: python.map(Path::to_path_buf),
        timeout,
    };
    let env = match discover_python(&cfg).and_then(|e| check_environment(&e).map(|_| e)) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("error[E_PYTHON]: {e}");
            return EXIT_PYTHON_ENV;
        }
    };
    if let Err(e) = std::fs::create_dir_all(out_dir) {
        eprintln!("error[E_IO]: {e}");
        return EXIT_IO_ERROR;
    }
    let mut output_names = vec![sim_runner::results::RESULTS_CSV];
    if keep_script {
        output_names.push(code.file_name.as_str());
    }
    // Metadata is the final marker that this run's outputs are complete.
    output_names.push(sim_runner::results::RESULTS_META);
    if let Err(e) = require_new_outputs(out_dir, &output_names) {
        eprintln!("error[E_IO]: {e}");
        return EXIT_IO_ERROR;
    }
    let stage = match tempfile::Builder::new()
        .prefix(".simpylink-run-")
        .tempdir_in(out_dir)
    {
        Ok(stage) => stage,
        Err(e) => {
            eprintln!("error[E_IO]: cannot create private run staging directory: {e}");
            return EXIT_IO_ERROR;
        }
    };
    let script = stage.path().join(&code.file_name);
    if let Err(e) = std::fs::write(&script, &code.source) {
        eprintln!("error[E_IO]: {e}");
        return EXIT_IO_ERROR;
    }
    let outcome = match run_blocking(&env, &script, stage.path(), timeout) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error[E_RUN]: {e}");
            return EXIT_RUN_FAILED;
        }
    };
    for l in outcome
        .stdout
        .iter()
        .filter(|l| !l.starts_with("SIMPYLINK:"))
    {
        println!("{l}");
    }
    for l in &outcome.stderr {
        if !sim_runner::is_assertion_warning_marker(l) {
            eprintln!("{l}");
        }
    }
    let warnings = sim_runner::assertion_warnings(&outcome.stderr);
    for w in &warnings.warnings {
        eprintln!("warning[W_ASSERTION_FAILED]: {}", w.message());
    }
    if let Some(msg) = warnings.omitted_message() {
        eprintln!("warning[W_ASSERTION_WARNINGS_OMITTED]: {msg}");
    }
    if let RunStatus::Failed { message, .. } = &outcome.status {
        eprintln!("error[E_RUN]: {message}");
        return EXIT_RUN_FAILED;
    }
    if let RunStatus::TimedOut = outcome.status {
        match timeout {
            Some(t) => eprintln!("simulation timed out after {} s", t.as_secs_f64()),
            None => eprintln!("simulation timed out"),
        }
        return EXIT_RUN_FAILED;
    }
    if outcome.status != RunStatus::Succeeded {
        eprintln!("error[E_RUN]: {:?}", outcome.status);
        return EXIT_RUN_FAILED;
    }
    if let Err(e) = require_regular_outputs(stage.path(), &output_names) {
        eprintln!("error[E_RESULTS]: {e}");
        return EXIT_RUN_FAILED;
    }
    let r = match load_results(stage.path()) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error[E_RESULTS]: {e}");
            return EXIT_RUN_FAILED;
        }
    };
    if let Err(e) = publish_outputs(stage.path(), out_dir, &output_names) {
        eprintln!("error[E_IO]: {e}");
        return EXIT_IO_ERROR;
    }
    println!(
        "simulation finished: {} samples, t = {} .. {}",
        r.time.len(),
        m.config.start_time,
        m.config.stop_time
    );
    for c in &r.channels {
        println!("{}", channel_summary(c));
    }
    println!("results: {}", out_dir.join("results.csv").display());
    EXIT_OK
}

/// `simpylink check-python`.
pub fn run_check_python(python: Option<&Path>) -> i32 {
    let cfg = RunnerConfig {
        python: python.map(Path::to_path_buf),
        timeout: None,
    };
    match discover_python(&cfg).and_then(|e| check_environment(&e).map(|r| (e, r))) {
        Ok((e, r)) => {
            println!(
                "python {} ({} {})",
                r.python_version,
                e.program.display(),
                e.prefix_args.join(" ")
            );
            println!("numpy {}", r.numpy_version.unwrap_or_default());
            println!("scipy {}", r.scipy_version.unwrap_or_default());
            EXIT_OK
        }
        Err(e) => {
            eprintln!("error[E_PYTHON]: {e}");
            EXIT_PYTHON_ENV
        }
    }
}

/// Runs a non-GUI command.
pub fn run_cli(cmd: &CliCommand) -> i32 {
    match cmd {
        CliCommand::Gui { .. } => EXIT_OK,
        CliCommand::Codegen { model, output } => run_codegen(model, output),
        CliCommand::Run {
            model,
            out_dir,
            python,
            keep_script,
            timeout,
        } => {
            let timeout = match timeout.map(timeout_duration) {
                Some(Ok(duration)) => Some(duration),
                Some(Err(())) => {
                    eprintln!("error: timeout must be a positive number of seconds");
                    return EXIT_RUN_FAILED;
                }
                None => None,
            };
            run_run(model, out_dir, python.as_deref(), *keep_script, timeout)
        }
        CliCommand::CheckPython { python } => run_check_python(python.as_deref()),
        CliCommand::Mcp => crate::mcp::run_mcp(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_output_publications_do_not_mix_result_pairs() {
        let root = tempfile::tempdir().unwrap();
        let destination = root.path().join("output");
        std::fs::create_dir(&destination).unwrap();
        let a = root.path().join("a");
        let b = root.path().join("b");
        let names = ["results.csv", "step_gain_scope.py", "results.meta.json"];
        for (stage, bytes) in [(&a, b"run A"), (&b, b"run B")] {
            std::fs::create_dir(stage).unwrap();
            for name in names {
                std::fs::write(stage.join(name), bytes).unwrap();
            }
        }
        let barrier = std::sync::Barrier::new(2);
        let (ra, rb) = std::thread::scope(|scope| {
            let a = scope.spawn(|| {
                barrier.wait();
                publish_outputs(&a, &destination, &names)
            });
            let b = scope.spawn(|| {
                barrier.wait();
                publish_outputs(&b, &destination, &names)
            });
            (a.join().unwrap(), b.join().unwrap())
        });
        assert_ne!(ra.is_ok(), rb.is_ok());
        let expected = if ra.is_ok() { b"run A" } else { b"run B" };
        for name in names {
            assert_eq!(std::fs::read(destination.join(name)).unwrap(), expected);
        }
    }

    fn channel(values: Vec<f64>) -> sim_runner::Channel {
        sim_runner::Channel {
            name: "Scope/1".into(),
            block_sid: 3,
            port: 1,
            element: None,
            values,
        }
    }

    #[test]
    fn channel_summary_reports_the_finite_range() {
        assert_eq!(
            channel_summary(&channel(vec![0.0, 6.0, 3.0])),
            "  Scope/1: min 0, max 6, final 3"
        );
    }

    #[test]
    fn channel_summary_skips_non_finite_samples() {
        assert_eq!(
            channel_summary(&channel(vec![f64::NAN, 2.0, f64::INFINITY])),
            "  Scope/1: min 2, max 2, final inf"
        );
    }

    #[test]
    fn channel_summary_says_so_when_no_sample_is_finite() {
        assert_eq!(
            channel_summary(&channel(vec![f64::NAN, f64::INFINITY])),
            "  Scope/1: no finite samples"
        );
        assert_eq!(
            channel_summary(&channel(vec![])),
            "  Scope/1: no finite samples"
        );
    }

    #[test]
    fn timeout_parser_accepts_only_positive_finite_numbers() {
        assert_eq!(parse_timeout("1"), Ok(1.0));
        assert_eq!(parse_timeout("0.5"), Ok(0.5));
        assert!(parse_timeout("0").is_err());
        assert!(parse_timeout("-1").is_err());
        assert!(parse_timeout("abc").is_err());
        assert!(parse_timeout("inf").is_err());
        assert!(parse_timeout("nan").is_err());
        // Finite and positive, but too large for a `Duration`.
        assert!(parse_timeout("1e300").is_err());
    }

    #[test]
    fn programmatic_timeout_conversion_rejects_invalid_values_without_panicking() {
        assert_eq!(
            timeout_duration(1.5),
            Ok(std::time::Duration::from_millis(1500))
        );
        for invalid in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e300] {
            assert!(timeout_duration(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn run_cli_rejects_invalid_programmatic_timeouts_without_panicking() {
        for invalid in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e300] {
            let command = CliCommand::Run {
                model: PathBuf::from("unused.json"),
                out_dir: PathBuf::from("unused-results"),
                python: None,
                keep_script: false,
                timeout: Some(invalid),
            };
            assert_eq!(run_cli(&command), EXIT_RUN_FAILED, "{invalid}");
        }
    }
}
