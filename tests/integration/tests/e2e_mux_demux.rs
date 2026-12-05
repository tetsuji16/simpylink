//! #163: Mux joins signals and Demux splits them in the generated Python.
use sim_integration::e2e::{assert_close, simulate_model};
use sim_integration::load_fixture;

#[test]
fn mux_gain_demux_routes_each_element() {
    let r = simulate_model(&load_fixture("mux_demux")).unwrap();
    assert_eq!(r.channels.len(), 2);
    assert_close(&r.channels[0].values, &[10.0, 10.0, 10.0], 1e-9);
    assert_close(
        &r.channels[1].values,
        &[0.0, 47.942553860420304, 84.14709848078965],
        1e-9,
    );
}

#[test]
fn unconnected_mux_input_is_zeros() {
    let mut m = load_fixture("mux_demux");
    m.root.lines.retain(|l| l.id.0 != 2);
    let r = simulate_model(&m).unwrap();
    assert_close(&r.channels[1].values, &[0.0, 0.0, 0.0], 1e-12);
}

#[test]
fn demux_outputs_must_match_the_input_width() {
    let mut m = load_fixture("mux_demux");
    for b in &mut m.root.blocks {
        match b.block_type.as_str() {
            "Constant" => {
                b.params.insert("Value".into(), "[1 2]".into());
            }
            "Gain" => {
                b.params.insert("Gain".into(), "2".into());
            }
            "Demux" => {
                b.params.insert("Outputs".into(), "[1 1]".into());
            }
            _ => {}
        }
    }
    let err = simulate_model(&m).unwrap_err();
    assert!(
        err.contains("E_DIMENSION") && err.contains("Demux"),
        "{err}"
    );
}
