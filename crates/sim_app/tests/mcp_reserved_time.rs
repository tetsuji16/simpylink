//! MCP must expose the same reserved-time channel alias and underlying signal.
use serde_json::{json, Value};
use sim_core::{geom::Point, ids::BlockId, library::new_block};
use std::path::PathBuf;

#[test]
fn mcp_simulation_keeps_reserved_time_alias_and_signal_identity() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/models/step_gain_scope.json");
    let mut model = sim_core::json::load_from_path(&fixture).unwrap();
    let mut sink = new_block(
        &model.root,
        "ToWorkspace",
        BlockId(3),
        Point::new(210.0, 49.0),
    )
    .unwrap();
    sink.params.insert("VariableName".into(), "time".into());
    model.root.blocks[2] = sink;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("time_model.json");
    sim_core::json::save_to_path(&model, &path).unwrap();
    let request = |id, tool| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":tool,"arguments":{"model_path":path}}});
    let input = format!(
        "{}\n{}\n",
        request(1, "validate_model"),
        request(2, "simulate")
    );
    let mut bytes = Vec::new();
    sim_app::mcp::serve(input.as_bytes(), &mut bytes).unwrap();
    let responses = String::from_utf8(bytes)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(responses.len(), 2);
    assert_eq!(
        responses[0]["result"]["isError"],
        json!(false),
        "{responses:?}"
    );
    assert_eq!(
        responses[1]["result"]["isError"],
        json!(false),
        "{responses:?}"
    );
    let checked = &responses[0]["result"]["structuredContent"];
    let simulated = &responses[1]["result"]["structuredContent"];
    assert_eq!(checked["logged_channels"], json!(["time_2"]));
    assert_eq!(simulated["time"], json!([0.0, 0.5, 1.0, 1.5, 2.0]));
    let channel = &simulated["channels"][0];
    assert_eq!(channel["name"], json!("time_2"));
    assert_eq!(channel["block_sid"], json!(3));
    assert_eq!(channel["port"], json!(1));
    assert_eq!(channel["values"], json!([0.0, 0.0, 6.0, 6.0, 6.0]));
    assert_eq!(channel["min"], json!(0.0));
    assert_eq!(channel["max"], json!(6.0));
    assert_eq!(channel["final"], json!(6.0));
}
