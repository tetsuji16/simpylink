//! `simpylink mcp`: Model Context Protocol server (#231).
use serde_json::{json, Value};
use sim_app::mcp::{handle_message, sample_indices, serve, SUPPORTED_VERSIONS};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/models")
        .join(format!("{name}.json"))
        .display()
        .to_string()
}

fn request(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

fn call(tool: &str, args: Value) -> Value {
    let r = handle_message(&request(
        "tools/call",
        json!({ "name": tool, "arguments": args }),
    ))
    .unwrap();
    r["result"].clone()
}

fn ok(tool: &str, args: Value) -> Value {
    let r = call(tool, args);
    assert_eq!(r["isError"], json!(false), "{r}");
    r["structuredContent"].clone()
}

#[test]
fn legacy_initialize_echoes_a_supported_version() {
    let r = handle_message(&request(
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }),
    ))
    .unwrap();
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(r["result"]["serverInfo"]["name"], "simpylink");
    assert!(r["result"]["capabilities"]["tools"].is_object());
    let r = handle_message(&request(
        "initialize",
        json!({ "protocolVersion": "1999-01-01" }),
    ))
    .unwrap();
    assert_eq!(r["result"]["protocolVersion"], "2025-11-25");
}

#[test]
fn discover_and_per_request_versions() {
    let meta = json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {} } });
    let r = handle_message(&request("server/discover", meta.clone())).unwrap();
    assert_eq!(r["result"]["supportedVersions"], json!(SUPPORTED_VERSIONS));
    assert_eq!(r["result"]["resultType"], "complete");
    assert_eq!(
        r["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "simpylink"
    );
    let r = handle_message(&request("tools/list", meta)).unwrap();
    let names: Vec<_> = r["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        names,
        [
            "list_blocks",
            "validate_model",
            "generate_python",
            "simulate",
            "import_slx",
            "export_slx"
        ]
    );
    let bad = json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": "2030-01-01" } });
    let r = handle_message(&request("tools/list", bad)).unwrap();
    assert_eq!(r["error"]["code"], -32022);
    assert_eq!(r["error"]["data"]["requested"], "2030-01-01");
}

#[test]
fn protocol_errors_and_notifications() {
    assert!(
        handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .is_none()
    );
    let r = handle_message(&request("nope", json!({}))).unwrap();
    assert_eq!(r["error"]["code"], -32601);
    let r = handle_message(&request("tools/call", json!({ "name": "nope" }))).unwrap();
    assert_eq!(r["error"]["code"], -32602);
    let r = handle_message(&request("ping", json!({}))).unwrap();
    assert!(r["result"].is_object());
}

#[test]
fn serve_answers_one_line_per_request() {
    let input = format!(
        "{}\n\nnot json\n{}\n",
        request("ping", json!({})),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
    );
    let mut out = Vec::new();
    serve(input.as_bytes(), &mut out).unwrap();
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[1]["error"]["code"], -32700);
}

#[test]
fn list_blocks_includes_gain_with_defaults() {
    let v = ok("list_blocks", json!({}));
    let gain = v["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["block_type"] == "Gain")
        .unwrap()
        .clone();
    assert_eq!(gain["inputs"], 1);
    assert_eq!(gain["outputs"], 1);
    assert!(gain["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["name"] == "Gain"));
}

#[test]
fn validate_reports_ok_and_errors() {
    let v = ok(
        "validate_model",
        json!({ "model_path": fixture("step_gain_scope") }),
    );
    assert_eq!(v["ok"], true);
    assert_eq!(v["logged_channels"], json!(["Scope/1"]));
    let v = ok(
        "validate_model",
        json!({ "model_path": fixture("algebraic_loop") }),
    );
    assert_eq!(v["ok"], false);
    assert!(v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["code"] == "E_ALGEBRAIC_LOOP"));
    let r = call(
        "validate_model",
        json!({ "model_path": "/no/such/model.json" }),
    );
    assert_eq!(r["isError"], true);
    let r = call("validate_model", json!({}));
    assert_eq!(r["isError"], true);
}

#[test]
fn generate_python_returns_or_writes_the_script() {
    let v = ok(
        "generate_python",
        json!({ "model_path": fixture("step_gain_scope") }),
    );
    assert!(v["source"]
        .as_str()
        .unwrap()
        .contains("def compute_outputs"));
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("m.py");
    let v = ok(
        "generate_python",
        json!({ "model_path": fixture("step_gain_scope"), "output_path": out }),
    );
    assert_eq!(v["written"], out.display().to_string());
    assert!(out.exists());
    // Never overwrites.
    let r = call(
        "generate_python",
        json!({ "model_path": fixture("step_gain_scope"), "output_path": out }),
    );
    assert_eq!(r["isError"], true);
    let r = call(
        "generate_python",
        json!({ "model_path": fixture("algebraic_loop") }),
    );
    assert_eq!(r["isError"], true);
    assert!(r["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("E_ALGEBRAIC_LOOP"));
}

#[test]
fn export_then_import_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let slx = dir.path().join("m.slx");
    ok(
        "export_slx",
        json!({ "model_path": fixture("step_gain_scope"), "output_path": slx }),
    );
    let json_out = dir.path().join("m.json");
    let v = ok(
        "import_slx",
        json!({ "slx_path": slx, "output_path": json_out }),
    );
    assert!(json_out.exists());
    assert!(v["report"].is_array());
    // An SLX file can be validated directly.
    let v = ok("validate_model", json!({ "model_path": slx }));
    assert_eq!(v["ok"], true);
}

#[test]
fn simulate_returns_down_sampled_channels() {
    let v = ok(
        "simulate",
        json!({ "model_path": fixture("step_gain_scope"), "max_points": 3 }),
    );
    assert_eq!(v["samples"], 5);
    assert_eq!(v["time"], json!([0.0, 1.0, 2.0]));
    let ch = &v["channels"][0];
    assert_eq!(ch["name"], "Scope/1");
    assert_eq!(ch["max"], 6.0);
    assert_eq!(ch["final"], 6.0);
    let r = call(
        "simulate",
        json!({ "model_path": fixture("step_gain_scope"), "max_points": 1 }),
    );
    assert_eq!(r["isError"], true);
}

#[test]
fn sample_indices_keep_the_ends() {
    assert_eq!(sample_indices(3, 10), vec![0, 1, 2]);
    assert_eq!(sample_indices(5, 3), vec![0, 2, 4]);
    assert_eq!(sample_indices(101, 2), vec![0, 100]);
    assert!(sample_indices(0, 5).is_empty());
}

#[test]
fn binary_serves_over_stdio() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_simpylink"))
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        writeln!(
            stdin,
            "{}",
            request("initialize", json!({ "protocolVersion": "2025-11-25" }))
        )
        .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let line: Value =
        serde_json::from_slice(out.stdout.split(|b| *b == b'\n').next().unwrap()).unwrap();
    assert_eq!(line["result"]["protocolVersion"], "2025-11-25");
}

#[test]
fn binary_simulation_never_reuses_or_removes_preexisting_scratch_directories() {
    let root = tempfile::tempdir().unwrap();
    // Isolate the child's scratch namespace on both Unix and Windows.
    let mut child = Command::new(env!("CARGO_BIN_EXE_simpylink"))
        .arg("mcp")
        .env("TMPDIR", root.path())
        .env("TMP", root.path())
        .env("TEMP", root.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // The old PID/counter allocator chose exactly these directories; neither
    // may be written into or removed by a success or timeout.
    let occupied: Vec<_> = (0..2)
        .map(|n| {
            root.path()
                .join(format!("simpylink-mcp-{}-{n}", child.id()))
        })
        .collect();
    for (n, dir) in occupied.iter().enumerate() {
        std::fs::create_dir(dir).unwrap();
        std::fs::write(dir.join("sentinel"), format!("existing-{n}")).unwrap();
    }
    {
        let mut stdin = child.stdin.take().unwrap();
        for arguments in [
            json!({"model_path": fixture("step_gain_scope"), "max_points": 3}),
            json!({"model_path": fixture("step_gain_scope"), "timeout_s": 0.000000001}),
        ] {
            writeln!(
                stdin,
                "{}",
                request(
                    "tools/call",
                    json!({"name": "simulate", "arguments": arguments})
                )
            )
            .unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let responses: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(responses.len(), 2);
    assert_eq!(responses[0]["result"]["isError"], false);
    assert_eq!(
        responses[0]["result"]["structuredContent"]["channels"][0]["final"],
        6.0
    );
    assert_eq!(responses[1]["result"]["isError"], true);
    assert!(
        responses[1]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("timed out"),
        "{:?}",
        responses[1]
    );
    for (n, dir) in occupied.iter().enumerate() {
        assert_eq!(
            std::fs::read_to_string(dir.join("sentinel")).unwrap(),
            format!("existing-{n}")
        );
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
    }
    // Both new scratch guards have been dropped, even on timeout.
    let entries: std::collections::HashSet<_> = std::fs::read_dir(root.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(entries, occupied.into_iter().collect());
}

#[test]
fn simulate_returns_assertion_warning_in_existing_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("warning.json");
    let mut m =
        sim_core::json::load_from_path(std::path::Path::new(&fixture("step_gain_scope"))).unwrap();
    m.name = "assertion_warning_mcp_test".into();
    let a = sim_core::library::new_block(
        &m.root,
        "Assertion",
        sim_core::ids::BlockId(4),
        sim_core::geom::Point::new(300.0, 0.0),
    )
    .unwrap();
    m.root.blocks.push(a);
    m.root
        .block_mut(sim_core::ids::BlockId(4))
        .unwrap()
        .params
        .insert("stopWhenAssertionFail".into(), "off".into());
    m.root.lines.push(sim_core::model::Line {
        id: sim_core::ids::LineId(3),
        src: sim_core::model::PortRef {
            block: sim_core::ids::BlockId(2),
            port: 1,
        },
        dst: Some(sim_core::model::PortRef {
            block: sim_core::ids::BlockId(4),
            port: 1,
        }),
        points: vec![],
        branches: vec![],
        name: String::new(),
    });
    m.next_sid = 5;
    m.next_line_id = 4;
    sim_core::json::save_to_path(&m, &path).unwrap();
    let result = ok("simulate", json!({"model_path":path}));
    let warnings = result["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "W_ASSERTION_FAILED")
        .collect::<Vec<_>>();
    assert_eq!(warnings.len(), 1, "{result}");
    assert_eq!(warnings[0]["block_sid"], 4);
    assert_eq!(warnings[0]["severity"], "warning");
    assert!(warnings[0]["message"].as_str().unwrap().contains("t=0.0"));
    assert_eq!(result["channels"][0]["final"], 6.0);
}

#[cfg(unix)]
#[test]
fn malformed_assertion_markers_are_not_swallowed_on_cli_and_mcp_failure() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let python = dir.path().join("python-wrapper");
    // Synthetic interpreter responses at the process boundary. Real generated
    // assertions are separately covered by the ordinary simulation tests.
    std::fs::write(&python, r#"#!/bin/sh
if [ "$1" = "-c" ]; then
  case "$2" in
    *sys.version_info*) printf '3.12.0\n';;
    *) printf '2.0.0\n1.16.0\n';;
  esac
  exit 0
fi
printf '%s\n' 'SIMPYLINK:ASSERTION_WARNING {"sid":3,"time":0,"name":"prior warning"}' 'SIMPYLINK:ASSERTION_WARNING {"sid":2,"time":1e999,"name":"bad time"}' 'SIMPYLINK:ASSERTION_WARNING broken-json' 'SIMPYLINK:ERROR primary failure' >&2
exit 1
"#).unwrap();
    std::fs::set_permissions(&python, std::fs::Permissions::from_mode(0o700)).unwrap();
    let output_dir = dir.path().join("cli");
    std::fs::create_dir(&output_dir).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_simpylink"))
        .arg("run")
        .arg(fixture("step_gain_scope"))
        .arg("--out-dir")
        .arg(&output_dir)
        .env("SIMPYLINK_PYTHON", &python)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    for text in [
        "primary failure",
        "bad time",
        "broken-json",
        "W_ASSERTION_FAILED",
        "prior warning",
    ] {
        assert!(stderr.contains(text), "{text}: {stderr}");
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_simpylink"))
        .arg("mcp")
        .env("TMPDIR", dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin,"{}",request("tools/call",json!({"name":"simulate","arguments":{"model_path":fixture("step_gain_scope"),"python":python}}))).unwrap();
    }
    let output = child.wait_with_output().unwrap();
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["result"]["isError"], true, "{response}");
    let msg = response.to_string();
    for text in [
        "primary failure",
        "bad time",
        "broken-json",
        "W_ASSERTION_FAILED",
        "prior warning",
    ] {
        assert!(msg.contains(text), "{text}: {response}");
    }
}
