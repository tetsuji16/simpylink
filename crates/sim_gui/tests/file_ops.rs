//! File operation tests (M1-12, issue #53).

use sim_core::edit::Command;
use sim_core::ids::BlockId;
use sim_core::path::SystemPath;
use sim_gui::canvas::controller::CanvasAction;
use sim_gui::state::{AppState, PendingAction, SaveResult};

fn fixture_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("models")
        .join("step_gain_scope.json")
}

fn opened() -> AppState {
    let mut st = AppState::new();
    st.open_path(&fixture_path()).expect("fixture opens");
    st
}

fn nudge(st: &mut AppState) {
    st.handle_action(CanvasAction::Execute(Command::MoveBlocks {
        path: SystemPath::root(),
        blocks: vec![BlockId(2)],
        dx: 10.0,
        dy: 0.0,
    }));
}

#[test]
fn open_fixture_is_clean_and_has_file() {
    let st = opened();
    assert_eq!(st.doc.model.root.blocks.len(), 3);
    assert!(!st.doc.history.is_dirty());
    assert!(st.doc.file.is_some());
}

#[test]
fn save_as_writes_file_and_clears_dirty() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = opened();
    nudge(&mut st);
    assert!(st.doc.history.is_dirty());
    st.save_as(&dir.path().join("a")).expect("save_as");
    let written = dir.path().join("a.json");
    assert!(written.is_file());
    assert!(!st.doc.history.is_dirty());
    let reloaded = sim_core::json::load_from_path(&written).unwrap();
    assert_eq!(reloaded, st.doc.model);
}

#[test]
fn second_save_uses_the_same_path() {
    let dir = tempfile::tempdir().unwrap();
    let mut st = opened();
    st.save_as(&dir.path().join("b.json")).expect("save_as");
    nudge(&mut st);
    assert_eq!(st.save(), Ok(SaveResult::Saved));
}

#[test]
fn untitled_document_needs_a_path() {
    let mut st = AppState::new();
    st.new_document();
    assert_eq!(st.doc.model.name, "untitled");
    assert_eq!(st.doc.model.root.blocks.len(), 0);
    assert_eq!(st.save(), Ok(SaveResult::NeedsPath));
}

#[test]
fn request_new_when_dirty_asks_for_confirmation() {
    let mut st = opened();
    nudge(&mut st);
    assert!(!st.request(PendingAction::New));
    assert_eq!(st.confirm, Some(PendingAction::New));
    assert_eq!(st.doc.model.root.blocks.len(), 3);

    let mut clean = opened();
    assert!(clean.request(PendingAction::New));
    assert_eq!(clean.doc.model.name, "untitled");
}

#[test]
fn open_missing_file_keeps_current_model() {
    let mut st = opened();
    let before = st.doc.model.clone();
    let err = st.open_path(std::path::Path::new("nope.json")).unwrap_err();
    assert!(err.contains("Could not open"), "error was {err:?}");
    assert_eq!(st.doc.model, before);
}

#[test]
fn open_invalid_json_reports_parse_error() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("bad.json");
    std::fs::write(&bad, "{").unwrap();
    let mut st = opened();
    let err = st.open_path(&bad).unwrap_err();
    assert!(err.contains("invalid JSON"), "error was {err:?}");
}

#[test]
fn missing_params_are_filled_with_defaults() {
    let dir = tempfile::tempdir().unwrap();
    // A Gain block whose params omit SampleTime.
    let json = r#"{
  "format": "simpylink-model",
  "format_version": 1,
  "name": "no_sample_time",
  "config": {
    "start_time": 0.0,
    "stop_time": 10.0,
    "solver": "auto",
    "rel_tol": 0.001,
    "abs_tol": 1e-6,
    "max_step": null,
    "output_step": 0.01
  },
  "next_sid": 2,
  "next_line_id": 1,
  "root": {
    "blocks": [
      {
        "sid": 1,
        "block_type": "Gain",
        "name": "Gain",
        "position": [0.0, 0.0, 30.0, 30.0],
        "orientation": "right",
        "params": { "Gain": "2" }
      }
    ],
    "lines": []
  }
}"#;
    let path = dir.path().join("no_sample_time.json");
    std::fs::write(&path, json).unwrap();

    let mut st = AppState::new();
    st.open_path(&path).expect("opens");
    let gain = st.doc.model.root.block(BlockId(1)).expect("gain");
    assert_eq!(
        gain.params.get("SampleTime").map(String::as_str),
        Some("-1")
    );
    assert!(!st.doc.history.is_dirty());
}

#[test]
fn failed_slx_open_is_reported_in_the_status_bar() {
    let mut st = opened();
    let missing = std::env::temp_dir().join("simpylink-no-such-model.slx");
    let err = st.open_path(&missing).expect_err("missing file");
    assert!(err.starts_with("Could not open "), "{err}");
    assert_eq!(st.status, err);
    // The document that was open stays open.
    assert_eq!(st.doc.model.root.blocks.len(), 3);
}

#[test]
fn replacing_the_document_leaves_no_simulation_behind() {
    let mut st = opened();
    st.perform(PendingAction::New);
    assert!(!st.sim.is_running());
    assert!(st.results.is_none());
    st.perform(PendingAction::Quit);
    assert!(!st.sim.is_running());
    assert!(st.quit_confirmed);
}

/// #213: the dialog text names the pending action, and the dialog is modal.
#[test]
fn confirm_message_matches_the_pending_action() {
    let mut st = opened();
    assert_eq!(st.confirm_message(), None);
    assert!(!st.modal_open());
    nudge(&mut st);
    let name = st.doc.model.name.clone();
    for (action, text) in [
        (PendingAction::New, "creating a new model"),
        (
            PendingAction::Open(std::path::PathBuf::from("other.json")),
            "opening another model",
        ),
        (PendingAction::Quit, "closing"),
    ] {
        assert!(!st.request(action));
        assert!(st.modal_open());
        assert_eq!(
            st.confirm_message(),
            Some(format!("Save changes to {name} before {text}?"))
        );
        st.confirm = None;
    }
    assert!(!st.modal_open());
}

fn open_document_drafts(st: &mut AppState) {
    use sim_gui::dialogs::model_settings::SettingsDialogState;
    st.doc.model.variables.insert("K".into(), "3".into());
    st.open_variables_dialog();
    st.variables_dialog.as_mut().unwrap().rows[0].expr = "99".into();
    st.settings_dialog = Some(SettingsDialogState::open(&st.doc.model.config));
    st.settings_dialog.as_mut().unwrap().stop = "23".into();
    st.handle_action(CanvasAction::QuickInsert {
        at: sim_core::geom::Point::new(70.0, 40.0),
    });
}

#[test]
fn document_switch_does_not_apply_old_dialog_to_new_model() {
    use sim_gui::dialogs::DialogButton;
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("other.json");
    let mut model = sim_core::model::Model::new("other");
    model.variables.insert("X".into(), "7".into());
    model.config.stop_time = 12.0;
    sim_core::json::save_to_path(&model, &other).unwrap();
    for action in [PendingAction::New, PendingAction::Open(other.clone())] {
        let mut st = opened();
        open_document_drafts(&mut st);
        assert!(st.request(action));
        let expected = st.doc.model.clone();
        // A late Apply must be a no-op in the replacement document.
        st.variables_dialog_press(DialogButton::Apply);
        st.settings_dialog_press(DialogButton::Apply);
        assert_eq!(st.doc.model, expected);
        assert!(!st.doc.history.is_dirty());
        assert!(st.variables_dialog.is_none());
        assert!(st.settings_dialog.is_none());
        assert!(st.quick_insert.is_none());
    }
}

#[test]
fn failed_open_and_cancelled_document_switch_keep_original_drafts() {
    use sim_gui::dialogs::DialogButton;
    let mut st = opened();
    open_document_drafts(&mut st);
    let original = st.doc.model.clone();
    let dir = tempfile::tempdir().unwrap();
    assert!(st.open_path(&dir.path().join("missing.json")).is_err());
    assert_eq!(st.doc.model, original);
    assert!(st.variables_dialog.is_some());
    assert!(st.settings_dialog.is_some());
    assert!(st.quick_insert.is_some());

    nudge(&mut st);
    assert!(!st.request(PendingAction::New));
    assert!(st.modal_open());
    // The real Escape cancellation route must keep the original model/drafts.
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    ctx.run_ui(input, |ui| {
        assert!(sim_gui::panels::confirm_dialog(ui.ctx(), &mut st).is_none());
    })
    .drop_without_applying_deltas();
    assert!(!st.modal_open());
    assert!(st.variables_dialog.is_some());
    assert!(st.settings_dialog.is_some());
    assert!(st.quick_insert.is_some());
    st.variables_dialog_press(DialogButton::Apply);
    st.settings_dialog_press(DialogButton::Apply);
    assert_eq!(st.doc.model.variables["K"], "99");
    assert_eq!(st.doc.model.config.stop_time, 23.0);

    // The eventual confirmed discard closes the old UI state.
    assert!(!st.request(PendingAction::New));
    st.perform(PendingAction::New);
    assert!(st.variables_dialog.is_none());
    assert!(st.settings_dialog.is_none());
    assert!(st.quick_insert.is_none());
    assert!(!st.doc.history.is_dirty());
}

#[test]
fn quick_insert_is_scoped_to_current_system_but_model_drafts_are_not() {
    let mut st = AppState::new();
    let sid = st
        .add_block_at("SubSystem", sim_core::geom::Point::new(20.0, 30.0))
        .unwrap();
    open_document_drafts(&mut st);
    st.open_subsystem(BlockId(9999));
    assert!(st.quick_insert.is_some());
    st.handle_action(CanvasAction::OpenSubsystem(sid));
    assert!(st.quick_insert.is_none());
    assert!(st.settings_dialog.is_some());
    assert!(st.variables_dialog.is_some());
    st.handle_action(CanvasAction::QuickInsert {
        at: sim_core::geom::Point::new(0.0, 0.0),
    });
    st.handle_action(CanvasAction::GoToParent);
    assert!(st.quick_insert.is_none());

    st.handle_action(CanvasAction::OpenSubsystem(sid));
    st.handle_action(CanvasAction::QuickInsert {
        at: sim_core::geom::Point::new(0.0, 0.0),
    });
    st.handle_action(CanvasAction::Undo); // subsystem creation was last history entry
    assert!(st.doc.path.is_root());
    assert!(st.quick_insert.is_none());
}

#[test]
fn confirmation_is_exclusive_over_modeless_drafts_and_quick_insert() {
    use sim_gui::dialogs::DialogButton;
    let mut st = opened();
    open_document_drafts(&mut st);
    st.quick_insert.as_mut().unwrap().query = "Gain".into();
    st.open_parameters(BlockId(2));
    nudge(&mut st);
    let before = st.doc.model.clone();
    assert!(!st.request(PendingAction::New));
    let ctx = egui::Context::default();
    // Actual UI order: the modeless popup is rendered before the modal.
    for key in [egui::Key::Enter, egui::Key::Escape] {
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        ctx.run_ui(input, |ui| {
            sim_gui::panels::param_dialog(ui.ctx(), &mut st);
            sim_gui::panels::settings_dialog(ui.ctx(), &mut st);
            sim_gui::panels::quick_insert(ui.ctx(), &mut st, egui::Pos2::ZERO);
            assert!(sim_gui::panels::confirm_dialog(ui.ctx(), &mut st).is_none());
        })
        .drop_without_applying_deltas();
        assert_eq!(
            st.doc.model, before,
            "key {key:?} changed model behind modal"
        );
        assert!(
            st.quick_insert.is_some(),
            "key {key:?} closed draft behind modal"
        );
        assert_eq!(st.quick_insert.as_ref().unwrap().query, "Gain");
        if key == egui::Key::Enter {
            assert!(st.modal_open());
            // Even a late dialog event cannot commit while the confirmation owns input.
            st.variables_dialog_press(DialogButton::Apply);
            st.settings_dialog_press(DialogButton::Apply);
            st.param_dialog_press(DialogButton::Cancel);
            assert_eq!(st.doc.model, before);
            assert!(st.param_dialog.is_some());
        }
    }
    assert!(!st.modal_open());
    assert!(st.param_dialog.is_some());
    assert!(st.variables_dialog.is_some());
    assert!(st.settings_dialog.is_some());
}
