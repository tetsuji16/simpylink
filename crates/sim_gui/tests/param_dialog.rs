//! Block Parameters dialog tests (M1-10, issue #51).

use sim_core::edit::Command;
use sim_core::ids::BlockId;
use sim_core::path::SystemPath;
use sim_gui::canvas::controller::CanvasAction;
use sim_gui::dialogs::block_params::ParamDialogState;
use sim_gui::dialogs::{DialogButton, DialogOutcome};
use sim_gui::state::AppState;

fn fixture() -> sim_core::model::Model {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("models")
        .join("step_gain_scope.json");
    sim_core::json::load_from_path(&p).expect("fixture loads")
}

fn open_gain() -> ParamDialogState {
    ParamDialogState::open(&fixture(), &SystemPath::root(), BlockId(2)).expect("gain dialog")
}

#[test]
fn open_gain_lists_fields_without_errors() {
    let d = open_gain();
    assert_eq!(d.title, "Block Parameters: Gain");
    let got: Vec<(&str, &str)> = d
        .fields
        .iter()
        .map(|f| (f.name.as_str(), f.value.as_str()))
        .collect();
    assert_eq!(got, vec![("Gain", "3"), ("SampleTime", "-1")]);
    assert!(!d.has_errors());
}

#[test]
fn ok_with_change_closes_and_executes() {
    let mut d = open_gain();
    d.set_value(0, "5".into());
    assert_eq!(
        d.changed(),
        vec![("Gain".to_string(), Some("5".to_string()))]
    );
    assert_eq!(
        d.press(DialogButton::Ok),
        DialogOutcome::CloseAndExecute(Command::SetParams {
            path: SystemPath::root(),
            block: BlockId(2),
            params: vec![("Gain".to_string(), Some("5".to_string()))],
        })
    );
}

#[test]
fn invalid_value_keeps_dialog_open() {
    let mut d = open_gain();
    d.set_value(0, "K".into());
    assert_eq!(
        d.fields[0].error,
        Some("unknown identifier 'K' (at byte 0)".to_string())
    );
    assert_eq!(d.press(DialogButton::Ok), DialogOutcome::KeepOpen);
}

#[test]
fn apply_executes_then_keeps_open_when_clean() {
    let mut d = open_gain();
    d.set_value(0, "4".into());
    assert_eq!(
        d.press(DialogButton::Apply),
        DialogOutcome::Execute(Command::SetParams {
            path: SystemPath::root(),
            block: BlockId(2),
            params: vec![("Gain".to_string(), Some("4".to_string()))],
        })
    );
    assert_eq!(d.press(DialogButton::Apply), DialogOutcome::KeepOpen);
}

#[test]
fn cancel_closes() {
    let mut d = open_gain();
    assert_eq!(d.press(DialogButton::Cancel), DialogOutcome::Close);
}

#[test]
fn ok_without_change_closes() {
    let mut d = open_gain();
    assert_eq!(d.press(DialogButton::Ok), DialogOutcome::Close);
}

#[test]
fn unknown_block_has_no_dialog() {
    assert!(ParamDialogState::open(&fixture(), &SystemPath::root(), BlockId(99)).is_none());
}

#[test]
fn enum_field_rejects_unknown_value() {
    // Sum is not in the fixture; build a model with one to test the Enum kind.
    let mut m = sim_core::model::Model::new("sum");
    let mut sys = sim_core::model::System::default();
    let b = sim_core::library::new_block(
        &sys,
        "Sum",
        BlockId(1),
        sim_core::geom::Point::new(0.0, 0.0),
    )
    .expect("sum block");
    sys.insert_block_sorted(b);
    m.root = sys;
    let mut d = ParamDialogState::open(&m, &SystemPath::root(), BlockId(1)).expect("sum dialog");
    assert_eq!(d.fields[1].name, "IconShape");
    d.set_value(1, "Round".into());
    assert_eq!(
        d.fields[1].error,
        Some("must be one of: round, rectangular".to_string())
    );
}

/// A model with a single block of `block_type`.
fn model_with(block_type: &str) -> sim_core::model::Model {
    let mut m = sim_core::model::Model::new("one");
    let mut sys = sim_core::model::System::default();
    let b = sim_core::library::new_block(
        &sys,
        block_type,
        BlockId(1),
        sim_core::geom::Point::new(0.0, 0.0),
    )
    .expect("block");
    sys.insert_block_sorted(b);
    m.root = sys;
    m
}

fn open_block(model: &sim_core::model::Model) -> ParamDialogState {
    ParamDialogState::open(model, &SystemPath::root(), BlockId(1)).expect("dialog")
}

#[test]
fn port_count_above_the_limit_is_rejected_before_it_is_applied() {
    // 256 inputs are drawn; 257 would make port_counts fail and the ports disappear.
    let m = model_with("Mux");
    let mut d = open_block(&m);
    assert_eq!(d.fields[0].name, "Inputs");
    d.set_value(0, "256".into());
    assert_eq!(d.fields[0].error, None);
    assert!(matches!(
        d.press(DialogButton::Ok),
        DialogOutcome::CloseAndExecute(_)
    ));

    let mut d = open_block(&m);
    d.set_value(0, "257".into());
    assert_eq!(d.fields[0].error, Some("must be at most 256".to_string()));
    assert_eq!(d.press(DialogButton::Ok), DialogOutcome::KeepOpen);
    assert_eq!(d.press(DialogButton::Apply), DialogOutcome::KeepOpen);
}

#[test]
fn scope_and_minmax_port_counts_are_limited() {
    for (block_type, field) in [("Scope", "NumInputPorts"), ("MinMax", "Inputs")] {
        let m = model_with(block_type);
        let mut d = open_block(&m);
        let index = d
            .fields
            .iter()
            .position(|f| f.name == field)
            .unwrap_or_else(|| panic!("{block_type} has no {field} field"));
        d.set_value(index, "257".into());
        assert_eq!(
            d.fields[index].error,
            Some("must be at most 256".to_string()),
            "{block_type}"
        );
        assert_eq!(d.press(DialogButton::Ok), DialogOutcome::KeepOpen);
    }
}

#[test]
fn demux_vector_with_too_many_outputs_is_rejected() {
    let m = model_with("Demux");
    let mut d = open_block(&m);
    assert_eq!(d.fields[0].name, "Outputs");
    let wide = format!("[{}]", vec!["1"; 257].join(" "));
    d.set_value(0, wide);
    assert_eq!(
        d.fields[0].error,
        Some("parameter Outputs must be at most 256".to_string())
    );
    assert_eq!(d.press(DialogButton::Ok), DialogOutcome::KeepOpen);

    // 256 outputs are still fine.
    let ok = format!("[{}]", vec!["1"; 256].join(" "));
    d.set_value(0, ok);
    assert_eq!(d.fields[0].error, None);
}

#[test]
fn app_state_keeps_the_model_when_the_port_count_is_rejected() {
    let mut st = AppState::new();
    st.doc.model = model_with("Mux");
    st.handle_action(CanvasAction::OpenBlockDialog(BlockId(1)));
    let d = st.param_dialog.as_mut().expect("dialog opened");
    d.set_value(0, "257".into());
    st.param_dialog_press(DialogButton::Ok);
    assert!(st.param_dialog.is_some(), "the dialog must stay open");
    assert_eq!(
        st.doc.model.root.block(BlockId(1)).unwrap().params["Inputs"],
        "2"
    );
}

#[test]
fn a_broken_original_count_does_not_let_a_broken_edit_through() {
    // A model that already stores Inputs = 257: editing it to 258 must still be rejected.
    let mut m = model_with("Mux");
    m.root
        .block_mut(BlockId(1))
        .expect("mux")
        .params
        .insert("Inputs".into(), "257".into());
    let mut d = open_block(&m);
    d.set_value(0, "258".into());
    assert_eq!(d.fields[0].error, Some("must be at most 256".to_string()));
    assert_eq!(d.press(DialogButton::Ok), DialogOutcome::KeepOpen);
    // Fixing it is accepted.
    d.set_value(0, "8".into());
    assert_eq!(d.fields[0].error, None);
    assert!(matches!(
        d.press(DialogButton::Ok),
        DialogOutcome::CloseAndExecute(_)
    ));
}

#[test]
fn app_state_applies_and_undoes_param_change() {
    let mut st = AppState::new();
    st.doc.model = fixture();
    st.handle_action(CanvasAction::OpenBlockDialog(BlockId(2)));
    let d = st.param_dialog.as_mut().expect("dialog opened");
    d.set_value(0, "5".into());
    st.param_dialog_press(DialogButton::Ok);
    assert!(st.param_dialog.is_none());
    assert_eq!(
        st.doc.model.root.block(BlockId(2)).unwrap().params["Gain"],
        "5"
    );
    st.handle_action(CanvasAction::Undo);
    assert_eq!(
        st.doc.model.root.block(BlockId(2)).unwrap().params["Gain"],
        "3"
    );
}

#[test]
fn multiline_display_name_is_edited_exactly_with_one_history_step() {
    let mut st = AppState::new();
    st.doc.model = fixture();
    st.doc.model.root.block_mut(BlockId(2)).unwrap().name = "A\nB".into();
    st.open_parameters(BlockId(2));
    let d = st.param_dialog.as_mut().unwrap();
    assert_eq!(d.display_name, "A\nB");
    d.set_display_name("計画\n増幅".into(), &st.doc.model);
    d.set_value(0, "7".into());
    st.param_dialog_press(DialogButton::Apply);
    let d = st.param_dialog.as_ref().unwrap();
    assert_eq!(d.display_name, "計画\n増幅");
    let block = st.doc.model.root.block(BlockId(2)).unwrap();
    assert_eq!(block.name, "計画\n増幅");
    assert_eq!(block.params["Gain"], "7");
    // Cancel after a subsequent edit must not undo the applied command.
    st.param_dialog
        .as_mut()
        .unwrap()
        .set_display_name("cancel\nme".into(), &st.doc.model);
    st.param_dialog_press(DialogButton::Cancel);
    assert_eq!(
        st.doc.model.root.block(BlockId(2)).unwrap().name,
        "計画\n増幅"
    );
    st.handle_action(CanvasAction::Undo);
    let block = st.doc.model.root.block(BlockId(2)).unwrap();
    assert_eq!(block.name, "A\nB");
    assert_eq!(block.params["Gain"], "3");
    st.handle_action(CanvasAction::Redo);
    let block = st.doc.model.root.block(BlockId(2)).unwrap();
    assert_eq!(block.name, "計画\n増幅");
    assert_eq!(block.params["Gain"], "7");
}

#[test]
fn name_editor_rejects_exact_duplicate_and_other_controls_not_spaces() {
    let mut st = AppState::new();
    st.doc.model = fixture();
    st.doc.model.root.block_mut(BlockId(1)).unwrap().name = "A\nB".into();
    st.open_parameters(BlockId(2));
    for rejected in ["A\nB", "", "\n", "a\tb", "a\rb", "a\u{2028}b"] {
        let d = st.param_dialog.as_mut().unwrap();
        d.set_display_name(rejected.into(), &st.doc.model);
        assert!(d.name_error.is_some(), "{rejected:?}");
        st.param_dialog_press(DialogButton::Ok);
        assert!(st.param_dialog.is_some());
        assert_eq!(st.doc.model.root.block(BlockId(2)).unwrap().name, "Gain");
    }
    // The original newline spelling and a space spelling remain different.
    st.param_dialog
        .as_mut()
        .unwrap()
        .set_display_name("A B".into(), &st.doc.model);
    st.param_dialog_press(DialogButton::Ok);
    assert!(st.param_dialog.is_none());
    assert_eq!(st.doc.model.root.block(BlockId(2)).unwrap().name, "A B");
}

#[test]
fn stale_name_conflict_preserves_draft_without_mutating_model() {
    let mut st = AppState::new();
    st.doc.model = fixture();
    st.open_parameters(BlockId(2));
    let d = st.param_dialog.as_mut().unwrap();
    d.set_display_name("Taken\nName".into(), &st.doc.model);
    assert!(d.name_error.is_none());
    // Another command changes the sibling after the dialog has opened.
    assert!(st.execute(Command::RenameBlock {
        path: SystemPath::root(),
        block: BlockId(1),
        name: "Taken\nName".into(),
    }));
    st.param_dialog_press(DialogButton::Apply);
    let d = st.param_dialog.as_ref().unwrap();
    assert_eq!(d.display_name, "Taken\nName");
    assert!(d.name_error.is_some());
    assert_eq!(st.doc.model.root.block(BlockId(2)).unwrap().name, "Gain");
    assert!(st.doc.history.is_dirty());
    // The dialog remains open while the user invokes toolbar Undo.
    st.handle_action(CanvasAction::Undo);
    let d = st.param_dialog.as_mut().unwrap();
    d.refresh_name_conflicts(&st.doc.model);
    assert_eq!(d.display_name, "Taken\nName");
    assert!(d.name_error.is_none(), "live refresh must re-enable Apply");
    st.param_dialog_press(DialogButton::Apply);
    assert_eq!(
        st.doc.model.root.block(BlockId(2)).unwrap().name,
        "Taken\nName"
    );
}

#[test]
fn open_dialog_tracks_own_name_undo_and_refuses_concurrent_rename() {
    let mut st = AppState::new();
    st.doc.model = fixture();
    st.open_parameters(BlockId(2));
    st.param_dialog
        .as_mut()
        .unwrap()
        .set_display_name("Applied\nName".into(), &st.doc.model);
    st.param_dialog_press(DialogButton::Apply);
    assert_eq!(
        st.doc.model.root.block(BlockId(2)).unwrap().name,
        "Applied\nName"
    );
    st.handle_action(CanvasAction::Undo);
    let d = st.param_dialog.as_mut().unwrap();
    d.refresh_name_conflicts(&st.doc.model);
    assert_eq!(d.display_name, "Gain");
    assert!(d.name_error.is_none());
    d.set_display_name("Next\nName".into(), &st.doc.model);
    st.param_dialog_press(DialogButton::Apply);
    assert_eq!(
        st.doc.model.root.block(BlockId(2)).unwrap().name,
        "Next\nName"
    );
    st.handle_action(CanvasAction::Undo);
    st.handle_action(CanvasAction::Redo);
    let d = st.param_dialog.as_mut().unwrap();
    d.refresh_name_conflicts(&st.doc.model);
    assert_eq!(d.display_name, "Next\nName");
    d.set_display_name("Draft\nName".into(), &st.doc.model);
    assert!(st.execute(Command::RenameBlock {
        path: SystemPath::root(),
        block: BlockId(2),
        name: "External\nName".into(),
    }));
    st.param_dialog_press(DialogButton::Apply);
    let d = st.param_dialog.as_ref().unwrap();
    assert_eq!(d.display_name, "Draft\nName");
    assert!(d.name_error.is_some());
    assert_eq!(
        st.doc.model.root.block(BlockId(2)).unwrap().name,
        "External\nName"
    );
}
