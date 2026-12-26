//! Actual model validation and IR lowering use the same workspace subscript semantics.
use sim_core::diag::codes::{E_INVALID_PARAM, E_VARIABLE};
use sim_core::ids::BlockId;
use sim_core::json::load_from_path;
use sim_ir::{compile, IrBlockKind};

#[test]
fn indexed_workspace_values_lower_to_actual_gain() {
    let mut m = load_from_path(&std::path::PathBuf::from(format!(
        "{}/../../tests/fixtures/models/gain_variable.json",
        env!("CARGO_MANIFEST_DIR")
    )))
    .unwrap();
    m.variables.clear();
    m.variables.insert("K".into(), "z(2,3)".into());
    m.variables.insert("z".into(), "[11 12 13;21 22 23]".into());
    let result = compile(&m).unwrap_or_else(|f| panic!("{:?}", f.diagnostics));
    assert!(result
        .ir
        .blocks
        .iter()
        .any(|b| matches!(b.kind,IrBlockKind::Gain {gain} if gain==23.0)));
    m.root
        .block_mut(BlockId(2))
        .unwrap()
        .params
        .insert("Gain".into(), "z(3)".into());
    let result = compile(&m).unwrap();
    assert!(result
        .ir
        .blocks
        .iter()
        .any(|b| matches!(b.kind,IrBlockKind::Gain {gain} if gain==12.0)));
    m.root
        .block_mut(BlockId(2))
        .unwrap()
        .params
        .insert("Gain".into(), "z(3,1)".into());
    let error = compile(&m).unwrap_err();
    assert!(
        error
            .diagnostics
            .iter()
            .any(|d| d.code == E_INVALID_PARAM && d.location.block == Some(BlockId(2))),
        "{:?}",
        error.diagnostics
    );
    m.variables.insert("K".into(), "z(7)".into());
    let error = compile(&m).unwrap_err();
    assert!(
        error.diagnostics.iter().any(|d| d.code == E_VARIABLE),
        "{:?}",
        error.diagnostics
    );
}
