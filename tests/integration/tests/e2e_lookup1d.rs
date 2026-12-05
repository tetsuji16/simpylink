//! #173: 1-D Lookup Table (Lookup_n-D with one dimension).
use sim_core::model::Model;
use sim_integration::e2e::{assert_close, simulate_model};
use sim_integration::load_fixture;

fn codes(m: &Model) -> Vec<String> {
    sim_ir::compile(m)
        .err()
        .map(|f| f.diagnostics.into_iter().map(|d| d.code).collect())
        .unwrap_or_default()
}

fn set(m: &mut Model, sid: u32, k: &str, v: &str) {
    m.root
        .blocks
        .iter_mut()
        .find(|b| b.sid.0 == sid)
        .unwrap()
        .params
        .insert(k.into(), v.into());
}

#[test]
fn interpolation_and_extrapolation_modes() {
    let r = simulate_model(&load_fixture("lookup1d")).unwrap();
    let expected: [&[f64]; 4] = [
        &[0.0, 5.0, 10.0, 25.0, 40.0, 55.0],
        &[0.0, 5.0, 10.0, 25.0, 40.0, 40.0],
        &[0.0, 0.0, 10.0, 10.0, 40.0, 40.0],
        &[0.0, 10.0, 10.0, 40.0, 40.0, 40.0],
    ];
    for (ch, e) in r.channels.iter().zip(expected) {
        assert_close(&ch.values, e, 1e-12);
    }
}

#[test]
fn default_table_is_tanh() {
    let mut m = load_fixture("lookup1d");
    let b = m.root.blocks.iter_mut().find(|b| b.sid.0 == 2).unwrap();
    b.params = sim_core::library::spec("Lookup_n-D")
        .unwrap()
        .params
        .iter()
        .map(|p| (p.name.to_string(), p.default.to_string()))
        .collect();
    let r = simulate_model(&m).unwrap();
    assert!((r.channels[0].values[1] - 0.3807970779778824).abs() <= 1e-15);
}

#[test]
fn invalid_tables_are_rejected() {
    let mut m = load_fixture("lookup1d");
    set(&mut m, 2, "BreakpointsForDimension1", "[0 2 1]");
    assert!(codes(&m).contains(&"E_PARAM_DOMAIN".to_string()));
    let mut m = load_fixture("lookup1d");
    set(&mut m, 2, "Table", "[0 10]");
    assert!(codes(&m).contains(&"E_PARAM_DOMAIN".to_string()));
    let mut m = load_fixture("lookup1d");
    set(&mut m, 2, "NumberOfTableDimensions", "2");
    assert!(codes(&m).contains(&"E_UNSUPPORTED_FEATURE".to_string()));
    let mut m = load_fixture("lookup1d");
    set(&mut m, 2, "InterpMethod", "Cubic spline");
    assert!(codes(&m).contains(&"E_UNSUPPORTED_FEATURE".to_string()));
}
