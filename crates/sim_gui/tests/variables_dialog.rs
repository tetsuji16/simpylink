//! Model Variables dialog (#157).
use sim_core::model::Model;
use sim_gui::dialogs::variables::{VariableRow, VariablesDialog};
use sim_gui::dialogs::{DialogButton, DialogOutcome};
use std::collections::BTreeMap;

fn vars(v: &[(&str, &str)]) -> BTreeMap<String, String> {
    v.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

#[test]
fn add_row_and_validate() {
    let mut d = VariablesDialog::new(&vars(&[("K", "3")]));
    assert_eq!(d.rows.len(), 1);
    d.add_row();
    assert_eq!(
        d.rows[1],
        VariableRow {
            name: String::new(),
            expr: "0".into()
        }
    );
    d.rows[1].name = "Ts".into();
    d.rows[1].expr = "0.1".into();
    assert_eq!(d.validate(), Some(vars(&[("K", "3"), ("Ts", "0.1")])));
    assert_eq!(d.preview().get(&1).map(String::as_str), Some("0.1"));
}

#[test]
fn row_errors() {
    let mut d = VariablesDialog::new(&vars(&[("K", "3")]));
    d.add_row();
    d.rows[1].name = "1x".into();
    assert_eq!(d.validate(), None);
    assert_eq!(
        d.errors.get(&1).map(String::as_str),
        Some("invalid variable name")
    );

    d.rows[1].name = "K".into();
    assert_eq!(d.validate(), None);
    assert_eq!(d.errors.get(&1).map(String::as_str), Some("duplicate name"));

    let mut d = VariablesDialog::new(&vars(&[("K", "K+1")]));
    assert_eq!(d.validate(), None);
    assert!(d.errors[&0].contains("cyclic"), "{:?}", d.errors);
}

#[test]
fn blank_rows_are_ignored_and_matrix_preview() {
    let mut d = VariablesDialog::new(&vars(&[("M", "[1 2; 3 4]")]));
    d.add_row();
    d.rows[1].expr = String::new();
    assert_eq!(d.validate(), Some(vars(&[("M", "[1 2; 3 4]")])));
    assert_eq!(d.preview().get(&0).map(String::as_str), Some("[1 2; 3 4]"));
}

#[test]
fn press_rules_match_model_settings() {
    let mut d = VariablesDialog::new(&vars(&[("K", "3")]));
    assert_eq!(d.press(DialogButton::Ok), DialogOutcome::Close);
    assert_eq!(d.press(DialogButton::Apply), DialogOutcome::KeepOpen);
    d.rows[0].expr = "4".into();
    assert!(matches!(
        d.press(DialogButton::Apply),
        DialogOutcome::Execute(_)
    ));
    // Applied: pressing Apply again changes nothing.
    assert_eq!(d.press(DialogButton::Apply), DialogOutcome::KeepOpen);
    assert_eq!(d.press(DialogButton::Cancel), DialogOutcome::Close);
}

#[test]
fn removing_every_row_clears_variables_and_format_version() {
    let mut st = sim_gui::state::AppState::new();
    st.doc.model = Model::new("m");
    st.open_variables_dialog();
    let d = st.variables_dialog.as_mut().unwrap();
    d.add_row();
    d.rows[0].name = "K".into();
    d.rows[0].expr = "3".into();
    st.variables_dialog_press(DialogButton::Ok);
    assert!(st.variables_dialog.is_none());
    assert_eq!(st.doc.model.variables, vars(&[("K", "3")]));
    assert_eq!(st.doc.model.required_format_version(), 2);

    st.open_variables_dialog();
    st.variables_dialog.as_mut().unwrap().remove_row(0);
    st.variables_dialog_press(DialogButton::Ok);
    assert!(st.doc.model.variables.is_empty());
    assert_eq!(st.doc.model.required_format_version(), 1);
    assert!(!sim_core::json::to_json_string(&st.doc.model).contains("variables"));

    // Undo brings K back.
    assert!(st.doc.history.undo(&mut st.doc.model).unwrap());
    assert_eq!(st.doc.model.variables, vars(&[("K", "3")]));
}

/// #158: importing a .m script fills rows and lists skipped lines.
#[test]
fn import_m_script_into_dialog() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("params.m");
    std::fs::write(&p, "K = 5;\nTs = 0.1\nplot(x)\n").unwrap();
    let mut st = sim_gui::state::AppState::new();
    st.doc.model = Model::new("m");
    st.doc.model.variables = vars(&[("K", "3")]);
    st.open_variables_dialog();
    st.import_m_into_variables_dialog(&p).unwrap();
    let dlg = st.variables_dialog.as_mut().unwrap();
    assert_eq!(dlg.validate(), Some(vars(&[("K", "5"), ("Ts", "0.1")])));
    assert_eq!(
        dlg.import_note[0],
        "Imported 2 variables from params.m (1 lines skipped)"
    );
    assert_eq!(dlg.import_note[1], "  line 3: plot(x)");
    assert!(st
        .import_m_into_variables_dialog(&d.path().join("missing.m"))
        .is_err());
}

#[test]
fn block_commented_script_values_do_not_reach_document() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("params.m");
    std::fs::write(
        &p,
        "\u{feff}%{\r\nK = 99;\r\nUnwanted = 42;\r\n%}\r\nK = 5;\r\nTs = 0.1;\r\n",
    )
    .unwrap();
    let mut st = sim_gui::state::AppState::new();
    st.doc.model = Model::new("m");
    st.doc.model.variables = vars(&[("K", "3")]);
    st.open_variables_dialog();
    st.import_m_into_variables_dialog(&p).unwrap();
    assert_eq!(st.doc.model.variables, vars(&[("K", "3")]));
    st.variables_dialog_press(DialogButton::Ok);
    assert_eq!(st.doc.model.variables, vars(&[("K", "5"), ("Ts", "0.1")]));
    assert!(st.doc.history.undo(&mut st.doc.model).unwrap());
    assert_eq!(st.doc.model.variables, vars(&[("K", "3")]));
}
