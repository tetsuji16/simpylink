use sim_core::model::Model;
use sim_integration::{
    e2e::{assert_close, simulate_model},
    load_fixture,
};

fn selector() -> Model {
    let mut m = load_fixture("gain_constant");
    m.root.blocks[0]
        .params
        .insert("Value".into(), "[10 20 30]".into());
    let b = &mut m.root.blocks[1];
    b.block_type = "Selector".into();
    b.name = "Selector".into();
    b.params.clear();
    for (k, v) in [
        ("NumberOfDimensions", "1"),
        ("IndexMode", "One-based"),
        ("IndexOptions", "Index vector (dialog)"),
        ("Indices", "[3 1 3]"),
        ("InputPortWidth", "3"),
        ("OutputSizes", "1"),
        ("SampleTime", "-1"),
    ] {
        b.params.insert(k.into(), v.into());
    }
    m
}

fn set(m: &mut Model, key: &str, value: &str) {
    m.root.blocks[1].params.insert(key.into(), value.into());
}

#[test]
fn selector_reorders_and_repeats_indices() {
    let m = selector();
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.channels.len(), 3);
    assert_close(&r.channels[0].values, &[30., 30., 30.], 0.);
    assert_close(&r.channels[1].values, &[10., 10., 10.], 0.);
    assert_close(&r.channels[2].values, &[30., 30., 30.], 0.);
}

#[test]
fn zero_based_and_single_scalar_selection_shape() {
    let mut m = selector();
    set(&mut m, "IndexMode", "Zero-based");
    set(&mut m, "Indices", "[2 0 2]");
    set(&mut m, "InputPortWidth", "-1");
    let r = simulate_model(&m).unwrap();
    assert_eq!(
        r.channels.iter().map(|c| c.element).collect::<Vec<_>>(),
        [Some(1), Some(2), Some(3)]
    );
    assert_eq!(
        r.channels.iter().map(|c| c.values[0]).collect::<Vec<_>>(),
        [30., 10., 30.]
    );
    // Inactive OutputSizes does not override the index-derived shape.
    set(&mut m, "OutputSizes", "99");
    set(&mut m, "Indices", "1");
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.channels.len(), 1);
    assert_eq!(r.channels[0].element, None);
    assert_close(&r.channels[0].values, &[20., 20., 20.], 0.);
}

#[test]
fn scalar_input_repeated_and_named_workspace_indices() {
    let mut m = selector();
    m.root.blocks[0].params.insert("Value".into(), "7".into());
    m.variables.insert("idx".into(), "[1;1;1]".into());
    set(&mut m, "Indices", "idx");
    set(&mut m, "InputPortWidth", "1");
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.channels.len(), 3);
    assert!(r.channels.iter().all(|c| c.values == [7., 7., 7.]));
    set(&mut m, "Indices", "1");
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.channels.len(), 1);
    assert_eq!(r.channels[0].element, None);
    assert_eq!(r.channels[0].values, [7., 7., 7.]);
}

#[test]
fn direct_cell_aliases_and_consistent_duplicate_alias() {
    let mut m = selector();
    for (canonical, alias, value) in [
        (
            "IndexOptions",
            "IndexOptionArray",
            "{'Index vector (dialog)'}",
        ),
        ("Indices", "IndexParamArray", "{'[3 1 3]'}"),
        ("OutputSizes", "OutputSizeArray", "{'1'}"),
    ] {
        m.root.blocks[1].params.remove(canonical);
        set(&mut m, alias, value);
    }
    let r = simulate_model(&m).unwrap();
    assert_eq!(
        r.channels.iter().map(|c| c.values[0]).collect::<Vec<_>>(),
        [30., 10., 30.]
    );
    set(&mut m, "Indices", "[3 1 3]");
    assert!(sim_ir::compile(&m).is_ok());
}

#[test]
fn invalid_static_indices_width_and_options_fail_before_execution() {
    for (key, value) in [
        ("Indices", "[]"),
        ("Indices", "[0 1]"),
        ("Indices", "[-1 1]"),
        ("Indices", "[4 1]"),
        ("Indices", "[1.5 2]"),
        ("Indices", "NaN"),
        ("Indices", "Inf"),
        ("Indices", "4294967296"),
        ("Indices", "[1 2;3 1]"),
        ("InputPortWidth", "2"),
        ("InputPortWidth", "0"),
        ("InputPortWidth", "1.5"),
        ("NumberOfDimensions", "2"),
        ("SampleTime", "0"),
        ("SampleTime", "[1 0.5]"),
        ("IndexOptions", "Index vector (port)"),
        ("IndexOptions", "Starting index (dialog)"),
        ("IndexOptions", "Select all"),
        ("OutputSizes", "0"),
        ("OutputSizes", "NaN"),
        ("IndexParamArray", "{'[2 1]'}"),
        ("IndexOptionArray", "{'Index vector (port)'}"),
        ("IndexParamArray", "{'1','2'}"),
        ("OutputSizeArray", "{'2'}"),
    ] {
        let mut m = selector();
        set(&mut m, key, value);
        let err = sim_ir::compile(&m).unwrap_err();
        assert!(
            err.diagnostics
                .iter()
                .any(|d| d.to_string().contains("block 2")),
            "{key}={value}: {:?}",
            err.diagnostics
        );
    }
    let mut m = selector();
    set(&mut m, "IndexMode", "Zero-based");
    set(&mut m, "Indices", "3");
    assert!(sim_ir::compile(&m)
        .unwrap_err()
        .diagnostics
        .iter()
        .any(|d| d.to_string().contains("E_DIMENSION")));
}
