//! `simpylink run` and `simpylink check-python` binary tests (Issue #66, DES-04 §5).
use std::path::PathBuf;
use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_simpylink"))
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/models")
        .join(format!("{name}.json"))
}

#[test]
fn run_writes_results_and_removes_the_script() {
    let dir = tempfile::tempdir().unwrap();
    let result = bin()
        .arg("run")
        .arg(fixture("step_gain_scope"))
        .arg("--out-dir")
        .arg(dir.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{stdout}{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(stdout.contains("simulation finished: 5 samples, t = 0 .. 2"));
    assert!(stdout.contains("  Scope/1: min 0, max 6, final 6"));
    assert!(dir.path().join("results.csv").exists());
    assert!(!dir.path().join("step_gain_scope.py").exists());
}

#[test]
fn keep_script_keeps_the_generated_file() {
    let dir = tempfile::tempdir().unwrap();
    let result = bin()
        .arg("run")
        .arg(fixture("step_gain_scope"))
        .arg("--out-dir")
        .arg(dir.path())
        .arg("--keep-script")
        .output()
        .unwrap();
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(dir.path().join("step_gain_scope.py").exists());
}

#[test]
fn algebraic_loop_exits_with_a_validation_failure() {
    let dir = tempfile::tempdir().unwrap();
    let result = bin()
        .arg("run")
        .arg(fixture("algebraic_loop"))
        .arg("--out-dir")
        .arg(dir.path())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(3));
}

#[test]
fn check_python_succeeds() {
    let result = bin().arg("check-python").output().unwrap();
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&result.stdout).lines().count(), 3);
}

#[test]
fn run_reports_missing_python() {
    let dir = tempfile::tempdir().unwrap();
    let result = bin()
        .arg("run")
        .arg(fixture("step_gain_scope"))
        .arg("--out-dir")
        .arg(dir.path())
        .args(["--python", "/missing/python"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(5));
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("error[E_PYTHON]:"), "{stderr}");
}

#[test]
fn check_python_reports_missing_interpreter() {
    let result = bin()
        .args(["check-python", "--python", "/missing/python"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(5));
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("error[E_PYTHON]:"), "{stderr}");
}

#[test]
fn timeout_flag_is_accepted() {
    // §207-E: a generous timeout must not change the outcome of a normal run.
    let dir = tempfile::tempdir().unwrap();
    let result = bin()
        .arg("run")
        .arg(fixture("step_gain_scope"))
        .arg("--out-dir")
        .arg(dir.path())
        .args(["--timeout", "60"])
        .output()
        .unwrap();
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn invalid_timeout_is_a_usage_error() {
    // §207-J: `--timeout 0` and `--timeout abc` are rejected by clap (exit code 2).
    for bad in ["0", "-1", "abc", "inf", "nan", "1e300"] {
        let result = bin()
            .args(["run", "m.json", "--out-dir", "r", "--timeout", bad])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2), "--timeout {bad}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !stderr.trim().is_empty(),
            "--timeout {bad} must explain itself"
        );
    }
}

fn file_names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn run_preserves_user_script_and_refuses_to_replace_valid_results() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("output with spaces");
    std::fs::create_dir(&output).unwrap();
    let script = output.join("step_gain_scope.py");
    std::fs::write(
        &script,
        "# user authored script
",
    )
    .unwrap();
    let sentinel = output.join("unrelated.txt");
    std::fs::write(&sentinel, "unrelated user data").unwrap();
    let run = |model: &std::path::Path, extra: &[&str]| {
        bin()
            .arg("run")
            .arg(model)
            .arg("--out-dir")
            .arg(&output)
            .args(extra)
            .output()
            .unwrap()
    };
    let model = fixture("step_gain_scope");
    let mut variant: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&model).unwrap()).unwrap();
    variant["root"]["blocks"][1]["params"]["Gain"] = serde_json::json!("9");
    let variant_path = dir.path().join("variant.json");
    std::fs::write(&variant_path, serde_json::to_vec(&variant).unwrap()).unwrap();

    let result = run(&variant_path, &[]);
    assert_eq!(
        result.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("final 18"));
    let results = sim_runner::load_results(&output).unwrap();
    assert_eq!(results.channels[0].values, vec![0., 0., 18., 18., 18.]);
    assert_eq!(
        std::fs::read(&script).unwrap(),
        b"# user authored script
"
    );
    assert_eq!(std::fs::read(&sentinel).unwrap(), b"unrelated user data");
    let csv = std::fs::read(output.join("results.csv")).unwrap();
    let meta = std::fs::read(output.join("results.meta.json")).unwrap();
    for extra in [&[][..], &["--keep-script"][..]] {
        let collision = run(&model, extra);
        assert_eq!(collision.status.code(), Some(4));
        assert!(String::from_utf8_lossy(&collision.stderr).contains("choose a new --out-dir"));
        assert_eq!(std::fs::read(output.join("results.csv")).unwrap(), csv);
        assert_eq!(
            std::fs::read(output.join("results.meta.json")).unwrap(),
            meta
        );
        assert_eq!(
            std::fs::read(&script).unwrap(),
            b"# user authored script
"
        );
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"unrelated user data");
    }
    assert_eq!(
        file_names(&output),
        [
            "results.csv",
            "results.meta.json",
            "step_gain_scope.py",
            "unrelated.txt"
        ]
    );
}

#[test]
fn keep_script_collision_in_otherwise_clean_directory_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("step_gain_scope.py");
    std::fs::write(&script, "user script").unwrap();
    let collision = bin()
        .arg("run")
        .arg(fixture("step_gain_scope"))
        .arg("--out-dir")
        .arg(dir.path())
        .arg("--keep-script")
        .output()
        .unwrap();
    assert_eq!(collision.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&collision.stderr).contains("step_gain_scope.py"));
    assert_eq!(std::fs::read(&script).unwrap(), b"user script");
    assert_eq!(file_names(dir.path()), ["step_gain_scope.py"]);
}

#[test]
fn failed_or_timed_out_python_cleans_only_owned_stage() {
    let dir = tempfile::tempdir().unwrap();
    let fake_source = dir.path().join("fake.rs");
    let fake = dir
        .path()
        .join(if cfg!(windows) { "fake.exe" } else { "fake" });
    std::fs::write(
        &fake_source,
        r#"
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "-c") {
        if args[2].contains("version_info") { println!("3.12.0"); }
        else { println!("2.0.0
1.0.0"); }
        return;
    }
    // Even a result written before failure belongs only to the stage.
    std::fs::write("results.csv", "partial result").unwrap();
    if std::env::var_os("SIMPYLINK_TEST_SLEEP").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(30));
    }
    std::process::exit(7);
}
"#,
    )
    .unwrap();
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    assert!(Command::new(rustc)
        .arg("--edition=2021")
        .arg(&fake_source)
        .arg("-o")
        .arg(&fake)
        .status()
        .unwrap()
        .success());
    let output = dir.path().join("output");
    std::fs::create_dir(&output).unwrap();
    let script = output.join("step_gain_scope.py");
    std::fs::write(&script, "user script").unwrap();
    for sleep in [false, true] {
        let mut cmd = bin();
        cmd.arg("run")
            .arg(fixture("step_gain_scope"))
            .arg("--out-dir")
            .arg(&output)
            .arg("--python")
            .arg(&fake);
        if sleep {
            cmd.env("SIMPYLINK_TEST_SLEEP", "1")
                .args(["--timeout", "0.2"]);
        } else {
            cmd.env_remove("SIMPYLINK_TEST_SLEEP");
        }
        let result = cmd.output().unwrap();
        assert_eq!(result.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            stderr.contains(if sleep { "timed out" } else { "code 7" }),
            "{stderr}"
        );
        assert_eq!(std::fs::read(&script).unwrap(), b"user script");
        assert_eq!(file_names(&output), ["step_gain_scope.py"]);
    }
}

#[cfg(unix)]
#[test]
fn dangling_result_symlink_is_not_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("not-created");
    let link = dir.path().join("results.meta.json");
    std::os::unix::fs::symlink(&missing, &link).unwrap();
    let result = bin()
        .arg("run")
        .arg(fixture("step_gain_scope"))
        .arg("--out-dir")
        .arg(dir.path())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(4));
    assert_eq!(std::fs::read_link(&link).unwrap(), missing);
    assert!(!dir.path().join("results.csv").exists());
    assert_eq!(file_names(dir.path()), ["results.meta.json"]);
}

#[test]
fn output_directory_that_is_a_file_is_left_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("ordinary-file");
    std::fs::write(&output, "not an output directory").unwrap();
    let result = bin()
        .arg("run")
        .arg(fixture("step_gain_scope"))
        .arg("--out-dir")
        .arg(&output)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(4));
    assert_eq!(std::fs::read(&output).unwrap(), b"not an output directory");
    assert_eq!(file_names(dir.path()), ["ordinary-file"]);
}

#[cfg(unix)]
#[test]
fn successful_interpreter_cannot_make_cli_read_fifo_or_symlink_results() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("fake-python");
    let source = dir.path().join("user-data");
    std::fs::write(&source, "private user data").unwrap();
    std::fs::write(&fake, r#"#!/bin/sh
set -eu
if [ "$1" = "-c" ]; then
    case "$2" in *version_info*) printf '3.12.0\n';; *) printf '2.0.0\n1.0.0\n';; esac
    exit 0
fi
printf 'time,Scope/1\n0,6\n' > results.csv
printf '%s' '{"format":"simpylink-results","format_version":1,"model":"m","status":"ok","error":null,"num_samples":1,"channels":[{"name":"Scope/1","block_sid":3,"port":1}]}' > results.meta.json
rm "$BAD_RESULT"
case "$BAD_KIND" in
    fifo) mkfifo "$BAD_RESULT";;
    symlink) ln -s "$USER_DATA" "$BAD_RESULT";;
    directory) mkdir "$BAD_RESULT";;
esac
"#).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
    let output = dir.path().join("output");
    std::fs::create_dir(&output).unwrap();
    let sentinel = output.join("sentinel");
    std::fs::write(&sentinel, "keep me").unwrap();
    for name in ["results.csv", "results.meta.json"] {
        for kind in ["fifo", "symlink", "directory"] {
            let mut child = bin()
                .arg("run")
                .arg(fixture("step_gain_scope"))
                .arg("--out-dir")
                .arg(&output)
                .arg("--python")
                .arg(&fake)
                .args(["--timeout", "2"])
                .env("BAD_RESULT", name)
                .env("BAD_KIND", kind)
                .env("USER_DATA", &source)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                if child.try_wait().unwrap().is_some() {
                    break;
                }
                if Instant::now() >= deadline {
                    child.kill().unwrap();
                    child.wait().unwrap();
                    panic!("CLI hung reading {kind} {name} after the successful subprocess");
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let result = child.wait_with_output().unwrap();
            assert_eq!(result.status.code(), Some(1), "{kind} {name}");
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert!(
                stderr.contains("staged output is not a regular file"),
                "{stderr}"
            );
            assert!(stderr.contains(name), "{stderr}");
            assert_eq!(std::fs::read(&source).unwrap(), b"private user data");
            assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep me");
            assert_eq!(file_names(&output), ["sentinel"]);
        }
    }
}
