//! #175: undo and redo across subsystem levels.
use sim_core::edit::Command;
use sim_core::ids::BlockId;
use sim_core::path::SystemPath;
use sim_gui::state::AppState;

fn gain_value(st: &AppState) -> String {
    let path = SystemPath::root().child(BlockId(2));
    st.doc
        .model
        .system(&path)
        .unwrap()
        .block(BlockId(4))
        .unwrap()
        .params["Gain"]
        .clone()
}

#[test]
fn undo_inside_a_subsystem_from_the_parent() {
    let mut st = AppState::new();
    st.open_path(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/models/subsystem_gain.json"),
    )
    .expect("open fixture");
    st.open_subsystem(BlockId(2));
    assert_eq!(st.doc.path, SystemPath::root().child(BlockId(2)));
    assert!(st.execute(Command::SetParams {
        path: st.doc.path.clone(),
        block: BlockId(4),
        params: vec![("Gain".into(), Some("5".into()))],
    }));
    assert_eq!(gain_value(&st), "5");
    st.go_to_parent();
    assert!(st.doc.path.is_root());
    st.undo();
    assert_eq!(gain_value(&st), "3");
    assert!(st.doc.path.is_root());
    st.redo();
    assert_eq!(gain_value(&st), "5");
}
