use sim_core::{ids::BlockId, path::SystemPath};
use sim_gui::{
    canvas::controller::CanvasAction,
    dialogs::{block_params::ParamDialogState, DialogButton, DialogOutcome},
    state::AppState,
};

fn alias_model() -> sim_core::model::Model {
    let mut m = sim_core::json::load_from_path(&std::path::PathBuf::from(format!(
        "{}/../../tests/fixtures/models/gain_constant.json",
        env!("CARGO_MANIFEST_DIR")
    )))
    .unwrap();
    m.root.blocks[0]
        .params
        .insert("Value".into(), "[10 20 30]".into());
    let b = &mut m.root.blocks[1];
    b.block_type = "Selector".into();
    b.name = "Selector".into();
    b.params.clear();
    for (key, value) in [
        ("NumberOfDimensions", "1"),
        ("IndexMode", "One-based"),
        ("IndexOptionArray", "{'Index vector (dialog)'}"),
        ("IndexParamArray", "{'[3 1 3]'}"),
        ("InputPortWidth", "3"),
        ("OutputSizeArray", "{'1'}"),
        ("SampleTime", "-1"),
    ] {
        b.params.insert(key.into(), value.into());
    }
    m
}

fn selected(m: &sim_core::model::Model) -> Vec<usize> {
    let ir = sim_ir::compile(m).unwrap().ir;
    let block = ir.blocks.iter().find(|b| b.sid == BlockId(2)).unwrap();
    match &block.kind {
        sim_ir::IrBlockKind::Selector { indices, .. } => indices.clone(),
        other => panic!("unexpected block {other:?}"),
    }
}

#[test]
fn native_alias_only_json_opens_edits_saves_and_reopens() {
    let mut m = alias_model();
    m.variables.insert("idx".into(), "[2 1]".into());
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("aliases.json");
    sim_core::json::save_to_path(&m, &source).unwrap();
    let mut st = AppState::new();
    st.open_path(&source).unwrap();
    assert_eq!(selected(&st.doc.model), [2, 0, 2]);
    assert_eq!(st.doc.model.root.blocks[1].params["Indices"], "[3 1 3]");
    assert!(!st.doc.model.root.blocks[1]
        .params
        .contains_key("IndexParamArray"));
    let mut dialog =
        ParamDialogState::open(&st.doc.model, &SystemPath::root(), BlockId(2)).unwrap();
    let index = dialog
        .fields
        .iter()
        .position(|f| f.name == "Indices")
        .unwrap();
    dialog.set_value(index, "idx'".into());
    let DialogOutcome::CloseAndExecute(command) = dialog.press(DialogButton::Ok) else {
        panic!("valid transpose index did not commit");
    };
    st.handle_action(CanvasAction::Execute(command));
    assert_eq!(selected(&st.doc.model), [1, 0]);
    let dest = dir.path().join("edited.json");
    st.save_as(&dest).unwrap();
    let mut reopened = AppState::new();
    reopened.open_path(&dest).unwrap();
    assert_eq!(reopened.doc.model.root.blocks[1].params["Indices"], "idx'");
    assert_eq!(selected(&reopened.doc.model), [1, 0]);
    assert!(!reopened.doc.model.root.blocks[1]
        .params
        .contains_key("IndexParamArray"));
}

#[test]
fn slx_cell_alias_edit_preserves_transposed_expression_and_compiles() {
    let original = sim_slx::write_slx_bytes(&alias_model(), None).unwrap();
    let imported = sim_slx::read_slx_bytes(&original, "selector").unwrap();
    let mut edited = imported.model;
    edited.root.blocks[1]
        .params
        .insert("Indices".into(), "idx'".into());
    let exported = sim_slx::write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
    let mut reopened = sim_slx::read_slx_bytes(&exported, "selector")
        .unwrap()
        .model;
    assert_eq!(reopened.root.blocks[1].params["Indices"], "idx'");
    assert!(!reopened.root.blocks[1]
        .params
        .contains_key("IndexParamArray"));
    // Workspace variable import/export is a separate contract; supply the
    // existing numeric definition for this alias serialization test.
    reopened.variables.insert("idx".into(), "[2 1]".into());
    assert_eq!(selected(&reopened), [1, 0]);
}

#[test]
fn nested_alias_is_diagnosed_before_native_compile() {
    use sim_slx::opc::{read_package, write_package};
    let original = sim_slx::write_slx_bytes(&alias_model(), None).unwrap();
    let mut package = read_package(&original).unwrap();
    let mut changed = false;
    for part in &mut package.parts {
        if let Ok(xml) = std::str::from_utf8(&part.data) {
            let prefix = "<P Name=\"IndexParamArray\">";
            if let Some(at) = xml.find(prefix) {
                let start = at + prefix.len();
                let end = start + xml[start..].find("</P>").unwrap();
                let mut xml = xml.to_owned();
                xml.replace_range(start..end, "{'[3 1 3]'}<Cell>unrecognized</Cell>");
                part.data = xml.into_bytes();
                changed = true;
            }
        }
    }
    assert!(changed);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested.slx");
    std::fs::write(&path, write_package(&package).unwrap()).unwrap();
    let mut st = AppState::new();
    st.open_path(&path).unwrap();
    assert!(sim_ir::compile(&st.doc.model)
        .unwrap_err()
        .diagnostics
        .iter()
        .any(|d| d.message.contains("nested XML")));
}
