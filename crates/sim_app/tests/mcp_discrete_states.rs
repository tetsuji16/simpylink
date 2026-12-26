//! Public MCP validation reports mathematical model states, not internal output caches.
use serde_json::{json, Value};
use sim_app::mcp::handle_message;
use std::path::{Path, PathBuf};
fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/models")
        .join(format!("{name}.json"))
}
fn states(path: &Path, expected: u64) {
    let response=handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"validate_model","arguments":{"model_path":path}}})).unwrap();
    let result = &response["result"];
    assert_eq!(result["isError"], Value::Bool(false), "{response}");
    let content = &result["structuredContent"];
    assert_eq!(content["ok"], true, "{response}");
    assert_eq!(content["discrete_states"], expected, "{response}");
}
#[test]
fn mcp_discrete_state_count_does_not_include_held_output_storage() {
    states(&fixture("accumulator"), 1);
    states(&fixture("zoh_integrator"), 1);
    states(&fixture("const_integrator"), 0);
    let mut m = sim_core::json::load_from_path(&fixture("vector_gain_integrator")).unwrap();
    m.root.blocks[0]
        .params
        .insert("Value".into(), "[1 2]".into());
    let b = &mut m.root.blocks[1];
    b.block_type = "UnitDelay".into();
    b.params.clear();
    b.params.insert("InitialCondition".into(), "[0 0]".into());
    b.params.insert("SampleTime".into(), "1".into());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("vector_delay.json");
    sim_core::json::save_to_path(&m, &file).unwrap();
    states(&file, 2);
}
