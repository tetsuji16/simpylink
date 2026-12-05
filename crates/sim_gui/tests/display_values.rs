//! #172: Display blocks show the last logged value after a run.
use sim_core::ids::BlockId;
use sim_gui::canvas::widget::display_text;
use sim_gui::state::AppState;
use sim_runner::{Channel, SimResults};

fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/models")
        .join(name)
}

#[test]
fn display_values_come_from_the_last_results() {
    let mut st = AppState::new();
    st.open_path(&fixture("sinks_dtc.json"))
        .expect("open fixture");
    assert!(st.display_values().is_empty());
    let ch = |name: &str, sid: u32, values: Vec<f64>| Channel {
        name: name.into(),
        block_sid: sid,
        port: 1,
        element: None,
        values,
    };
    st.set_results(Some(SimResults {
        model: "sinks_dtc".into(),
        time: vec![0.0, 0.5, 1.0],
        channels: vec![
            ch("Scope/1", 11, vec![0.0, 0.5, 1.0]),
            ch("Display", 4, vec![0.0, 1.0, 2.0]),
            ch("y", 6, vec![0.0, 1.0, 2.0]),
        ],
    }));
    let values = st.display_values();
    assert_eq!(values.len(), 1);
    assert_eq!(values[&BlockId(4)], vec![2.0]);
    assert_eq!(display_text(&values[&BlockId(4)]), "2.0000");
}
