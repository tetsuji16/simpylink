//! `simpylink mcp`: a Model Context Protocol server over stdio (#231).
//!
//! Messages are JSON-RPC 2.0, one per line on stdin and stdout; nothing else is
//! written to stdout. The server speaks the stateless revision `2026-07-28`
//! (`server/discover`, per-request `_meta`) and, for older clients, the
//! `initialize` handshake of `2025-11-25` and earlier.
//!
//! Tools (in this order in `tools/list`):
//! - `list_blocks`: the block library (types, ports, parameters and defaults).
//! - `validate_model`: compile a model and report its diagnostics.
//! - `generate_python`: generate the Python script of a model.
//! - `simulate`: run a model and return a summary and down-sampled channels.
//! - `import_slx`: convert an SLX file to a model JSON file.
//! - `export_slx`: write a model as a new SLX file.
//!
//! Models are read from `.json` (simpylink model) or `.slx` files. Files are never
//! overwritten.
use serde_json::{json, Map, Value};
use sim_core::diag::{Diagnostic, Severity};
use sim_core::model::Model;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// Protocol revisions this server accepts, newest first.
pub const SUPPORTED_VERSIONS: [&str; 4] = ["2026-07-28", "2025-11-25", "2025-06-18", "2025-03-26"];

/// Newest revision that still uses the `initialize` handshake.
const LEGACY_VERSION: &str = "2025-11-25";

/// Most samples per channel returned by `simulate` unless `max_points` says otherwise.
const DEFAULT_MAX_POINTS: usize = 200;

/// Largest accepted `max_points`.
const MAX_POINTS_LIMIT: usize = 10_000;

/// Seconds a `simulate` call may run unless `timeout_s` says otherwise.
const DEFAULT_TIMEOUT_S: f64 = 300.0;

const VERSION_META: &str = "io.modelcontextprotocol/protocolVersion";
const SERVER_INFO_META: &str = "io.modelcontextprotocol/serverInfo";

const INSTRUCTIONS: &str = "simpylink simulates Simulink-style block diagrams with Python. \
Give absolute paths to model files (.json simpylink models or .slx files). \
Call validate_model before simulate to see errors; simulate needs Python 3.10+ with NumPy and SciPy.";

/// JSON-RPC error: method not found.
const METHOD_NOT_FOUND: i64 = -32601;
/// JSON-RPC error: invalid params.
const INVALID_PARAMS: i64 = -32602;
/// JSON-RPC error: invalid request.
const INVALID_REQUEST: i64 = -32600;
/// JSON-RPC error: parse error.
const PARSE_ERROR: i64 = -32700;
/// MCP error: unsupported protocol version (2026-07-28).
const UNSUPPORTED_VERSION: i64 = -32022;

/// Runs the server until stdin is closed. Returns the CLI exit code.
pub fn run_mcp() -> i32 {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    match serve(stdin.lock(), stdout.lock()) {
        Ok(()) => crate::cli::EXIT_OK,
        Err(e) => {
            eprintln!("error[E_IO]: {e}");
            crate::cli::EXIT_IO_ERROR
        }
    }
}

/// Reads one JSON-RPC message per line from `input` and writes each response as one
/// line to `output`, until `input` ends.
pub fn serve(input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle_message(&msg),
            Err(e) => Some(error_response(
                Value::Null,
                PARSE_ERROR,
                &format!("parse error: {e}"),
                None,
            )),
        };
        if let Some(r) = response {
            writeln!(output, "{r}")?;
            output.flush()?;
        }
    }
    Ok(())
}

/// Handles one JSON-RPC message. Returns the response, or `None` for a notification
/// or a response from the client.
pub fn handle_message(msg: &Value) -> Option<Value> {
    if let Some(batch) = msg.as_array() {
        let replies: Vec<Value> = batch.iter().filter_map(handle_message).collect();
        return (!replies.is_empty()).then_some(Value::Array(replies));
    }
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        // A response to a request we never send, or garbage.
        return msg
            .get("id")
            .filter(|_| msg.get("result").is_none() && msg.get("error").is_none())
            .map(|id| {
                error_response(
                    id.clone(),
                    INVALID_REQUEST,
                    "invalid request: no method",
                    None,
                )
            });
    };
    let id = msg.get("id")?.clone();
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
    let requested = params
        .get("_meta")
        .and_then(|m| m.get(VERSION_META))
        .and_then(Value::as_str);
    if let Some(v) = requested {
        if !SUPPORTED_VERSIONS.contains(&v) {
            return Some(error_response(
                id,
                UNSUPPORTED_VERSION,
                &format!("unsupported protocol version {v}"),
                Some(json!({ "supported": SUPPORTED_VERSIONS, "requested": v })),
            ));
        }
    }
    let result = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "server/discover" => Ok(discover()),
        "tools/list" => Ok(tools_list()),
        "tools/call" => tools_call(&params),
        other => Err((METHOD_NOT_FOUND, format!("method not found: {other}"))),
    };
    Some(match result {
        Ok(mut r) => {
            if let Some(obj) = r.as_object_mut() {
                obj.insert("resultType".into(), json!("complete"));
                if requested.is_some() {
                    obj.insert("_meta".into(), json!({ SERVER_INFO_META: server_info() }));
                }
            }
            json!({ "jsonrpc": "2.0", "id": id, "result": r })
        }
        Err((code, message)) => error_response(id, code, &message, None),
    })
}

fn error_response(id: Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut err = json!({ "code": code, "message": message });
    if let (Some(d), Some(obj)) = (data, err.as_object_mut()) {
        obj.insert("data".into(), d);
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": err })
}

fn server_info() -> Value {
    json!({ "name": "simpylink", "version": env!("CARGO_PKG_VERSION") })
}

/// Legacy handshake: answers with the client's revision when it uses `initialize`.
fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = asked
        .filter(|v| SUPPORTED_VERSIONS[1..].contains(v))
        .unwrap_or(LEGACY_VERSION);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": server_info(),
        "instructions": INSTRUCTIONS,
    })
}

fn discover() -> Value {
    json!({
        "supportedVersions": SUPPORTED_VERSIONS,
        "capabilities": { "tools": {} },
        "_meta": { SERVER_INFO_META: server_info() },
        "instructions": INSTRUCTIONS,
        "ttlMs": 3_600_000,
        "cacheScope": "public",
    })
}

fn path_prop(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn tools_list() -> Value {
    let model = path_prop("Absolute path of a simpylink model (.json) or Simulink model (.slx).");
    json!({
        "tools": [
            {
                "name": "list_blocks",
                "title": "List blocks",
                "description": "List the block types simpylink can simulate, with their library, port counts, parameters and default values.",
                "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
                "annotations": { "readOnlyHint": true },
            },
            {
                "name": "validate_model",
                "title": "Validate model",
                "description": "Compile a model and return its errors and warnings. ok is true when the model can be simulated.",
                "inputSchema": {
                    "type": "object",
                    "properties": { "model_path": model },
                    "required": ["model_path"],
                    "additionalProperties": false,
                },
                "annotations": { "readOnlyHint": true },
            },
            {
                "name": "generate_python",
                "title": "Generate Python",
                "description": "Generate the standalone Python (NumPy/SciPy) script of a model. With output_path the script is written there (never overwriting a file); otherwise the source is returned.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "model_path": model,
                        "output_path": path_prop("Optional absolute path for the .py file; must not exist yet."),
                    },
                    "required": ["model_path"],
                    "additionalProperties": false,
                },
            },
            {
                "name": "simulate",
                "title": "Simulate model",
                "description": "Simulate a model with Python and return the logged channels (Scopes, root Outports, Display and To Workspace blocks) down-sampled to at most max_points samples, with min, max and final values computed from all samples.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "model_path": model,
                        "max_points": { "type": "integer", "minimum": 2, "maximum": MAX_POINTS_LIMIT, "description": "Most samples returned per channel (default 200)." },
                        "timeout_s": { "type": "number", "exclusiveMinimum": 0, "description": "Give up after this many seconds (default 300)." },
                        "python": path_prop("Optional Python interpreter; by default it is detected."),
                    },
                    "required": ["model_path"],
                    "additionalProperties": false,
                },
                "annotations": { "readOnlyHint": true },
            },
            {
                "name": "import_slx",
                "title": "Import SLX",
                "description": "Convert a Simulink .slx file to a simpylink model JSON file and return the import report (what was converted, approximated, kept or dropped).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "slx_path": path_prop("Absolute path of the .slx file."),
                        "output_path": path_prop("Absolute path for the model .json file; must not exist yet."),
                    },
                    "required": ["slx_path", "output_path"],
                    "additionalProperties": false,
                },
            },
            {
                "name": "export_slx",
                "title": "Export SLX",
                "description": "Write a simpylink model JSON file as a new Simulink .slx file.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "model_path": path_prop("Absolute path of the model .json file."),
                        "output_path": path_prop("Absolute path for the .slx file; must not exist yet."),
                    },
                    "required": ["model_path", "output_path"],
                    "additionalProperties": false,
                },
            },
        ],
        "ttlMs": 3_600_000,
        "cacheScope": "public",
    })
}

/// Outcome of a tool: a JSON value for the caller, or an error message.
type ToolResult = Result<Value, String>;

fn tools_call(params: &Value) -> Result<Value, (i64, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or((INVALID_PARAMS, "tools/call needs a tool name".to_string()))?;
    let empty = Map::new();
    let args = params
        .get("arguments")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let outcome = match name {
        "list_blocks" => Ok(list_blocks()),
        "validate_model" => validate_model(args),
        "generate_python" => generate_python(args),
        "simulate" => simulate(args),
        "import_slx" => import_slx(args),
        "export_slx" => export_slx(args),
        other => return Err((INVALID_PARAMS, format!("unknown tool: {other}"))),
    };
    Ok(match outcome {
        Ok(v) => json!({
            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }],
            "structuredContent": v,
            "isError": false,
        }),
        Err(message) => json!({
            "content": [{ "type": "text", "text": message }],
            "isError": true,
        }),
    })
}

fn str_arg<'a>(args: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("argument '{key}' is required and must be a string"))
}

fn opt_str_arg<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.is_empty() => Ok(Some(s)),
        Some(_) => Err(format!("argument '{key}' must be a non-empty string")),
    }
}

/// Fails when `path` exists, so no tool overwrites a file.
fn new_file(path: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(path);
    if p.exists() {
        return Err(format!("{path} exists; simpylink never overwrites files"));
    }
    Ok(p)
}

fn is_slx(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("slx"))
}

/// Loads a `.json` model or imports an `.slx` file.
fn load_model(path: &str) -> Result<Model, String> {
    let p = Path::new(path);
    if is_slx(p) {
        sim_slx::read_slx(p)
            .map(|imp| imp.model)
            .map_err(|e| format!("cannot read {path}: {e}"))
    } else {
        sim_core::json::load_from_path(p).map_err(|e| format!("cannot read {path}: {e}"))
    }
}

fn diagnostics_json(diags: &[Diagnostic]) -> Value {
    Value::Array(
        diags
            .iter()
            .map(|d| {
                json!({
                    "severity": match d.severity {
                        Severity::Error => "error",
                        Severity::Warning => "warning",
                        Severity::Info => "info",
                    },
                    "code": d.code,
                    "message": d.message,
                    "block_sid": d.location.block.map(|b| b.0),
                    "line_id": d.location.line.map(|l| l.0),
                    "system_path": d.location.path.0.iter().map(|b| b.0).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

fn list_blocks() -> Value {
    let blocks: Vec<Value> = sim_core::library::registry()
        .iter()
        .map(|s| {
            let defaults: std::collections::BTreeMap<String, String> = s
                .params
                .iter()
                .map(|p| (p.name.to_string(), p.default.to_string()))
                .collect();
            let ports = (s.ports)(&defaults).ok();
            json!({
                "block_type": s.block_type,
                "name": s.display_name,
                "library": s.library,
                "description": s.description,
                "inputs": ports.map(|p| p.inputs),
                "outputs": ports.map(|p| p.outputs),
                "parameters": s.params.iter().map(|p| json!({
                    "name": p.name,
                    "label": p.label,
                    "default": p.default,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({ "blocks": blocks })
}

fn validate_model(args: &Map<String, Value>) -> ToolResult {
    let model = load_model(str_arg(args, "model_path")?)?;
    let (ok, diags, ir) = match sim_ir::compile(&model) {
        Ok(c) => (true, c.diagnostics, Some(c.ir)),
        Err(f) => (false, f.diagnostics, None),
    };
    Ok(json!({
        "ok": ok,
        "model": model.name,
        "diagnostics": diagnostics_json(&diags),
        "blocks": ir.as_ref().map(|ir| ir.blocks.len()),
        "continuous_states": ir.as_ref().map(|ir| ir.num_cont_states),
        "discrete_states": ir.as_ref().map(|ir| ir.num_disc_states),
        "logged_channels": ir.as_ref().map(|ir| ir.logs.iter().map(|l| l.name.clone()).collect::<Vec<_>>()),
    }))
}

/// Compiles and generates; the error text lists the compile errors.
fn build(model: &Model) -> Result<(sim_codegen_py::GeneratedCode, Vec<Diagnostic>), String> {
    let compiled = sim_ir::compile(model).map_err(|f| {
        let lines: Vec<String> = f
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| format!("{}: {}", d.code, d.message))
            .collect();
        format!("the model has errors:\n{}", lines.join("\n"))
    })?;
    let code = sim_codegen_py::generate(&compiled.ir, &sim_codegen_py::CodegenOptions::default())
        .map_err(|e| format!("code generation failed: {e}"))?;
    Ok((code, compiled.diagnostics))
}

fn generate_python(args: &Map<String, Value>) -> ToolResult {
    let model = load_model(str_arg(args, "model_path")?)?;
    let output = opt_str_arg(args, "output_path")?
        .map(new_file)
        .transpose()?;
    let (code, diags) = build(&model)?;
    match output {
        Some(p) => {
            std::fs::write(&p, &code.source)
                .map_err(|e| format!("cannot write {}: {e}", p.display()))?;
            Ok(json!({
                "written": p.display().to_string(),
                "diagnostics": diagnostics_json(&diags),
            }))
        }
        None => Ok(json!({
            "file_name": code.file_name,
            "source": code.source,
            "diagnostics": diagnostics_json(&diags),
        })),
    }
}

/// Evenly spaced indices into `n` samples, at most `max` of them, first and last included.
pub fn sample_indices(n: usize, max: usize) -> Vec<usize> {
    if n <= max {
        return (0..n).collect();
    }
    if max < 2 {
        return (0..max).collect();
    }
    let step = (n - 1) as f64 / (max - 1) as f64;
    let mut v: Vec<usize> = (0..max)
        .map(|k| (k as f64 * step).round() as usize)
        .collect();
    v.dedup();
    v
}

fn finite_json(x: f64) -> Value {
    if x.is_finite() {
        json!(x)
    } else {
        Value::Null
    }
}

/// A fresh scratch directory for one run.
fn scratch_dir() -> Result<PathBuf, String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("simpylink-mcp-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    Ok(dir)
}

fn simulate(args: &Map<String, Value>) -> ToolResult {
    let model = load_model(str_arg(args, "model_path")?)?;
    let max_points = match args.get("max_points") {
        None | Some(Value::Null) => DEFAULT_MAX_POINTS,
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| (2..=MAX_POINTS_LIMIT).contains(n))
            .ok_or_else(|| format!("max_points must be an integer from 2 to {MAX_POINTS_LIMIT}"))?,
    };
    let timeout = match args.get("timeout_s") {
        None | Some(Value::Null) => DEFAULT_TIMEOUT_S,
        Some(v) => v
            .as_f64()
            .filter(|t| t.is_finite() && *t > 0.0)
            .ok_or("timeout_s must be a positive number")?,
    };
    let timeout = std::time::Duration::try_from_secs_f64(timeout)
        .map_err(|_| "timeout_s is too large".to_string())?;
    let python = opt_str_arg(args, "python")?.map(PathBuf::from);
    let (code, diags) = build(&model)?;
    let cfg = sim_runner::RunnerConfig {
        python,
        timeout: Some(timeout),
    };
    let env = sim_runner::discover_python(&cfg)
        .and_then(|e| sim_runner::check_environment(&e).map(|_| e))
        .map_err(|e| format!("python environment: {e}"))?;
    let dir = scratch_dir()?;
    let result = run_in(&env, &code, &dir, timeout, max_points, &diags, &model);
    let _cleanup = std::fs::remove_dir_all(&dir);
    result
}

fn run_in(
    env: &sim_runner::PythonEnv,
    code: &sim_codegen_py::GeneratedCode,
    dir: &Path,
    timeout: std::time::Duration,
    max_points: usize,
    diags: &[Diagnostic],
    model: &Model,
) -> ToolResult {
    let script = dir.join(&code.file_name);
    std::fs::write(&script, &code.source)
        .map_err(|e| format!("cannot write {}: {e}", script.display()))?;
    let outcome = sim_runner::run_blocking(env, &script, dir, Some(timeout))
        .map_err(|e| format!("cannot run python: {e}"))?;
    let warnings = sim_runner::assertion_warnings(&outcome.stderr);
    let mut run_diags = diags.to_vec();
    for w in &warnings.warnings {
        let sid = sim_core::ids::BlockId(w.sid);
        let location = model
            .block_path(sid)
            .map(|p| sim_core::diag::Location::block(&p, sid))
            .unwrap_or_default();
        run_diags.push(Diagnostic::warning(
            "W_ASSERTION_FAILED",
            w.message(),
            location,
        ));
    }
    if let Some(msg) = warnings.omitted_message() {
        run_diags.push(Diagnostic::warning(
            "W_ASSERTION_WARNINGS_OMITTED",
            msg,
            Default::default(),
        ));
    }
    match &outcome.status {
        sim_runner::RunStatus::Succeeded => {}
        sim_runner::RunStatus::Failed { message, .. } => {
            let tail: Vec<&String> = outcome
                .stderr
                .iter()
                .filter(|l| !sim_runner::is_assertion_warning_marker(l))
                .rev()
                .take(20)
                .collect();
            let tail: Vec<&str> = tail.into_iter().rev().map(String::as_str).collect();
            let prior = run_diags[diags.len()..]
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n");
            return Err(format!(
                "simulation failed: {message}\n{}\n{prior}",
                tail.join("\n")
            ));
        }
        sim_runner::RunStatus::TimedOut => {
            return Err(format!(
                "simulation timed out after {} s",
                timeout.as_secs_f64()
            ))
        }
        sim_runner::RunStatus::Stopped => return Err("simulation was stopped".into()),
    }
    let r = sim_runner::load_results(dir).map_err(|e| format!("cannot read results: {e}"))?;
    let idx = sample_indices(r.time.len(), max_points);
    let channels: Vec<Value> = r
        .channels
        .iter()
        .map(|c| {
            let fin = || c.values.iter().copied().filter(|v| v.is_finite());
            json!({
                "name": c.name,
                "block_sid": c.block_sid,
                "port": c.port,
                "min": fin().reduce(f64::min).map_or(Value::Null, finite_json),
                "max": fin().reduce(f64::max).map_or(Value::Null, finite_json),
                "final": c.values.last().copied().map_or(Value::Null, finite_json),
                "values": idx.iter().map(|&i| c.values.get(i).copied().map_or(Value::Null, finite_json)).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({
        "model": model.name,
        "samples": r.time.len(),
        "returned_samples": idx.len(),
        "elapsed_s": outcome.elapsed.as_secs_f64(),
        "time": idx.iter().map(|&i| r.time.get(i).copied().map_or(Value::Null, finite_json)).collect::<Vec<_>>(),
        "channels": channels,
        "diagnostics": diagnostics_json(&run_diags),
    }))
}

fn import_slx(args: &Map<String, Value>) -> ToolResult {
    let slx = str_arg(args, "slx_path")?;
    let output = new_file(str_arg(args, "output_path")?)?;
    let imp = sim_slx::read_slx(Path::new(slx)).map_err(|e| format!("cannot read {slx}: {e}"))?;
    sim_core::json::save_to_path(&imp.model, &output)
        .map_err(|e| format!("cannot write {}: {e}", output.display()))?;
    Ok(json!({
        "written": output.display().to_string(),
        "model": imp.model.name,
        "report": imp.report.lines(),
    }))
}

fn export_slx(args: &Map<String, Value>) -> ToolResult {
    let path = str_arg(args, "model_path")?;
    if is_slx(Path::new(path)) {
        return Err("model_path must be a simpylink .json model".into());
    }
    let model = load_model(path)?;
    let output = new_file(str_arg(args, "output_path")?)?;
    sim_slx::write_slx(&model, None, &output)
        .map_err(|e| format!("cannot write {}: {e}", output.display()))?;
    Ok(json!({ "written": output.display().to_string() }))
}
