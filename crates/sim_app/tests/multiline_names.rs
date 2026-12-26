//! Actual MCP API round-trip for distinct multiline display names (#337).
use serde_json::json;
use sim_app::mcp::handle_message;
use sim_slx::opc::{write_package, OpcPackage};

#[test]
fn mcp_simulates_distinct_channels_with_colliding_sanitized_labels() {
    let mut pkg = OpcPackage::default();
    pkg.set_part(
        "[Content_Types].xml",
        br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_vec(),
    );
    pkg.set_part(
        "simulink/systems/system_root.xml",
        br#"<System>
 <Block BlockType="Constant" Name="First" SID="1"><P Name="Value">2</P></Block>
 <Block BlockType="Constant" Name="Second" SID="2"><P Name="Value">7</P></Block>
 <Block BlockType="Scope" Name="A&#10;B" SID="3"/>
 <Block BlockType="Scope" Name="A_B" SID="4"/>
 <Line><P Name="Src">1#out:1</P><P Name="Dst">3#in:1</P></Line>
 <Line><P Name="Src">2#out:1</P><P Name="Dst">4#in:1</P></Line>
</System>"#
            .to_vec(),
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("display-names.slx");
    std::fs::write(&path, write_package(&pkg).unwrap()).unwrap();
    let result = handle_message(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "simulate",
            "arguments": {"model_path": path, "max_points": 2, "timeout_s": 30}
        }
    }))
    .unwrap();
    assert_eq!(result["result"]["isError"], false, "{result}");
    let channels = result["result"]["structuredContent"]["channels"]
        .as_array()
        .unwrap();
    assert_eq!(channels.len(), 2);
    let by_sid = |sid: u64| {
        channels
            .iter()
            .find(|channel| channel["block_sid"].as_u64() == Some(sid))
            .unwrap()
    };
    assert_eq!(by_sid(3)["name"], "A_B/1");
    assert_eq!(by_sid(4)["name"], "A_B/1_2");
    assert_eq!(by_sid(3)["values"], json!([2.0, 2.0]));
    assert_eq!(by_sid(4)["values"], json!([7.0, 7.0]));
}
