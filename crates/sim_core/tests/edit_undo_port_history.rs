//! Historical range diagnostics must not strand Undo or widen fresh edit permissions (#355).
use sim_core::diag::{codes::E_PORT_OUT_OF_RANGE, has_errors};
use sim_core::edit::{apply, command_label, Command, EditError, History};
use sim_core::ids::{BlockId, LineId};
use sim_core::json::{from_json_str, to_json_string};
use sim_core::model::{Branch, Model, PortRef, TapPoint};
use sim_core::path::SystemPath;
use sim_core::validate::validate_model;
fn root() -> SystemPath {
    SystemPath::root()
}
fn setup() -> (Model, History) {
    let mut m = from_json_str(include_str!(
        "../../../tests/fixtures/models/step_gain_scope.json"
    ))
    .unwrap();
    m.root.blocks[2]
        .params
        .insert("NumInputPorts".into(), "2".into());
    m.root.lines[1].dst.as_mut().unwrap().port = 2;
    assert!(
        !has_errors(&validate_model(&m)),
        "initial fixture has valid endpoints"
    );
    let mut h = History::new(10);
    h.mark_saved();
    (m, h)
}
fn shrink(m: &mut Model, h: &mut History) {
    h.execute(
        m,
        Command::SetParams {
            path: root(),
            block: BlockId(3),
            params: vec![("NumInputPorts".into(), Some("1".into()))],
        },
    )
    .unwrap();
    assert!(validate_model(m)
        .iter()
        .any(|d| d.code == E_PORT_OUT_OF_RANGE));
    assert!(h.is_dirty());
}
fn check_deleted(mut m: Model, mut h: History, blocks: Vec<BlockId>, lines: Vec<LineId>) {
    let before = m.clone();
    h.mark_saved();
    h.execute(
        &mut m,
        Command::DeleteItems {
            path: root(),
            blocks,
            lines,
        },
    )
    .unwrap();
    let after = m.clone();
    assert!(h.is_dirty());
    assert!(h.can_undo() && !h.can_redo());
    let result = h.undo(&mut m);
    assert_eq!(
        result,
        Ok(true),
        "Undo must restore previous model even if its diagnostic remains"
    );
    assert_eq!(m, before);
    assert!(!h.is_dirty());
    assert_eq!(from_json_str(&to_json_string(&m)).unwrap(), before);
    assert_eq!(h.redo(&mut m), Ok(true));
    assert_eq!(m, after);
    assert!(h.is_dirty());
}
#[test]
fn delete_source_with_shrunk_destination_undo() {
    let (mut m, mut h) = setup();
    shrink(&mut m, &mut h);
    check_deleted(m, h, vec![BlockId(2)], vec![])
}
#[test]
fn delete_selected_line_with_shrunk_destination_undo() {
    let (mut m, mut h) = setup();
    shrink(&mut m, &mut h);
    check_deleted(m, h, vec![], vec![LineId(2)])
}
#[test]
fn deleting_destination_prunes_line_and_undo_control() {
    let (mut m, mut h) = setup();
    shrink(&mut m, &mut h);
    check_deleted(m, h, vec![BlockId(3)], vec![])
}
#[test]
fn normal_delete_source_control() {
    let (m, h) = setup();
    check_deleted(m, h, vec![BlockId(2)], vec![])
}
#[test]
fn repairing_invalid_connection_must_be_undoable() {
    let (mut m, mut h) = setup();
    shrink(&mut m, &mut h);
    let before = m.clone();
    h.mark_saved();
    let mut l = m.root.line(LineId(2)).unwrap().clone();
    l.dst.as_mut().unwrap().port = 1;
    h.execute(
        &mut m,
        Command::ReplaceLine {
            path: root(),
            line: l,
        },
    )
    .unwrap();
    assert!(!has_errors(&validate_model(&m)));
    let repaired = m.clone();
    let result = h.undo(&mut m);
    assert_eq!(result, Ok(true));
    assert_eq!(m, before);
    assert!(!h.is_dirty());
    assert_eq!(h.redo(&mut m), Ok(true));
    assert_eq!(m, repaired);
}

fn port(sid: u32, port: u32) -> PortRef {
    PortRef {
        block: BlockId(sid),
        port,
    }
}
fn delete_line() -> Command {
    Command::DeleteItems {
        path: root(),
        blocks: vec![],
        lines: vec![LineId(2)],
    }
}
fn bad_fixture() -> Model {
    let (mut m, mut h) = setup();
    shrink(&mut m, &mut h);
    m
}
fn assert_rejected(m: &mut Model, cmd: Command, err: EditError) {
    let before = m.clone();
    assert_eq!(apply(m, cmd), Err(err));
    assert_eq!(*m, before);
}
#[test]
fn inverse_is_directly_replayable_and_normal_shape_is_unchanged() {
    let (mut normal, _) = setup();
    let before = normal.clone();
    let inv = apply(&mut normal, delete_line()).unwrap();
    assert!(matches!(&inv, Command::RestoreItems { .. }));
    assert_eq!(apply(&mut normal, inv).unwrap(), delete_line());
    assert_eq!(normal, before);
    let mut invalid = bad_fixture();
    let before = invalid.clone();
    let inverse = apply(&mut invalid, delete_line()).unwrap();
    assert_eq!(command_label(&inverse), "Restore");
    assert_eq!(inverse.clone(), inverse);
    assert!(matches!(&inverse, Command::HistoricalLineEdit(_)));
    let redo = apply(&mut invalid, inverse).unwrap();
    assert_eq!(invalid, before);
    assert_eq!(redo, delete_line());
    let inv = apply(&mut invalid, redo).unwrap();
    assert!(matches!(&inv, Command::HistoricalLineEdit(_)));
    apply(&mut invalid, inv).unwrap();
    assert_eq!(invalid, before);
}
#[test]
fn direct_repair_inverse_and_redo_have_same_history_contract() {
    let mut m = bad_fixture();
    let before = m.clone();
    let mut line = m.root.line(LineId(2)).unwrap().clone();
    line.dst = Some(port(3, 1));
    let repair = Command::ReplaceLine { path: root(), line };
    let inverse = apply(&mut m, repair.clone()).unwrap();
    assert_eq!(command_label(&inverse), "Edit Line");
    assert!(matches!(&inverse, Command::HistoricalLineEdit(_)));
    let after = m.clone();
    assert_eq!(apply(&mut m, inverse).unwrap(), repair.clone());
    assert_eq!(m, before);
    apply(&mut m, repair).unwrap();
    assert_eq!(m, after);
}
#[test]
fn nested_batch_compensates_a_repair_and_full_delete() {
    for first in [delete_line(), {
        let m = bad_fixture();
        let mut line = m.root.line(LineId(2)).unwrap().clone();
        line.dst = Some(port(3, 1));
        Command::ReplaceLine { path: root(), line }
    }] {
        let mut m = bad_fixture();
        let before = m.clone();
        let mut history = History::new(10);
        let command = Command::Batch {
            label: "Outer".into(),
            commands: vec![
                Command::Batch {
                    label: "Inner".into(),
                    commands: vec![
                        first,
                        Command::RenameBlock {
                            path: root(),
                            block: BlockId(1),
                            name: "Temporary".into(),
                        },
                    ],
                },
                Command::RenameBlock {
                    path: root(),
                    block: BlockId(99),
                    name: "Missing".into(),
                },
            ],
        };
        assert_eq!(
            history.execute(&mut m, command),
            Err(EditError::BlockNotFound(BlockId(99)))
        );
        assert_eq!(m, before);
        assert!(!history.is_dirty());
        assert!(!history.can_undo());
        assert!(!history.can_redo());
    }
}
#[test]
fn fresh_replace_and_full_or_modified_restore_reject_new_invalid_ports() {
    let (mut m, _) = setup();
    let mut line = m.root.line(LineId(2)).unwrap().clone();
    line.dst = Some(port(3, 3));
    assert_rejected(
        &mut m,
        Command::ReplaceLine {
            path: root(),
            line: line.clone(),
        },
        EditError::PortNotFound(port(3, 3)),
    );
    assert_rejected(
        &mut m,
        Command::RestoreItems {
            path: root(),
            blocks: vec![],
            lines: vec![],
            modified_lines: vec![line.clone()],
        },
        EditError::PortNotFound(port(3, 3)),
    );
    apply(&mut m, delete_line()).unwrap();
    assert_rejected(
        &mut m,
        Command::RestoreItems {
            path: root(),
            blocks: vec![],
            lines: vec![line],
            modified_lines: vec![],
        },
        EditError::PortNotFound(port(3, 3)),
    );
}
#[test]
fn historical_range_exception_does_not_allow_a_missing_block_or_input_conflict() {
    let mut m = bad_fixture();
    let inverse = apply(&mut m, delete_line()).unwrap();
    apply(
        &mut m,
        Command::DeleteItems {
            path: root(),
            blocks: vec![BlockId(3)],
            lines: vec![],
        },
    )
    .unwrap();
    assert_rejected(&mut m, inverse, EditError::BlockNotFound(BlockId(3)));
    let mut m = bad_fixture();
    let mut occupying = m.root.line(LineId(2)).unwrap().clone();
    occupying.id = LineId(3);
    let inverse = apply(&mut m, delete_line()).unwrap();
    apply(
        &mut m,
        Command::AddLine {
            path: root(),
            line: occupying,
        },
    )
    .unwrap();
    assert_rejected(
        &mut m,
        inverse,
        EditError::InputAlreadyConnected(port(3, 2)),
    );
}
#[test]
fn captured_exception_does_not_exempt_a_different_newly_invalid_output() {
    // Start from existing port2 destination diagnostic, but a currently valid
    // Demux output2. While the line is removed a separate edit shrinks the
    // Demux, which is not part of the captured inverse's permission.
    let mut m = bad_fixture();
    let source = m.root.block_mut(BlockId(2)).unwrap();
    source.block_type = "Demux".into();
    source.params.clear();
    source.params.insert("Outputs".into(), "2".into());
    m.root.line_mut(LineId(2)).unwrap().src = port(2, 2);
    let inverse = apply(&mut m, delete_line()).unwrap();
    assert!(matches!(&inverse, Command::HistoricalLineEdit(_)));
    apply(
        &mut m,
        Command::SetParams {
            path: root(),
            block: BlockId(2),
            params: vec![("Outputs".into(), Some("1".into()))],
        },
    )
    .unwrap();
    assert_rejected(&mut m, inverse, EditError::PortNotFound(port(2, 2)));
}
#[test]
fn historical_branch_endpoint_is_preserved_exactly() {
    let mut m = bad_fixture();
    let line = m.root.line_mut(LineId(2)).unwrap();
    line.dst = Some(port(3, 1));
    line.branches = vec![Branch {
        tap: TapPoint { segment: 0, t: 0.5 },
        points: vec![],
        dst: None,
        branches: vec![Branch {
            tap: TapPoint {
                segment: 0,
                t: 0.25,
            },
            points: vec![],
            dst: Some(port(3, 2)),
            branches: vec![],
        }],
    }];
    let before = m.clone();
    let inv = apply(&mut m, delete_line()).unwrap();
    apply(&mut m, inv).unwrap();
    assert_eq!(m, before);
}
