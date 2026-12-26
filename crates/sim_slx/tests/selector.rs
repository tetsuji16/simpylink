use sim_core::json::load_from_path;
use sim_slx::{read_slx_bytes, write_slx_bytes};

fn selector_fixture() -> sim_core::model::Model {
    let mut m = load_from_path(&std::path::PathBuf::from(format!(
        "{}/../../tests/fixtures/models/gain_constant.json",
        env!("CARGO_MANIFEST_DIR")
    )))
    .unwrap();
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

#[test]
fn selector_fresh_char_properties_and_single_cell_edit_round_trip() {
    let mut m = selector_fixture();
    let raw = write_slx_bytes(&m, None).unwrap();
    let back = read_slx_bytes(&raw, "selector").unwrap();
    assert!(
        back.report.unsupported_blocks.is_empty(),
        "{:?}",
        back.report
    );
    assert_eq!(back.model.root.blocks[1].params, m.root.blocks[1].params);
    let expected = m.root.blocks[1].params.clone();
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
        m.root.blocks[1].params.insert(alias.into(), value.into());
    }
    let raw = write_slx_bytes(&m, None).unwrap();
    let imported = read_slx_bytes(&raw, "selector").unwrap();
    assert!(
        imported.report.unsupported_blocks.is_empty(),
        "{:?}",
        imported.report
    );
    assert_eq!(imported.model.root.blocks[1].params, expected);
    let topology = |m: &sim_core::model::Model| {
        m.root
            .lines
            .iter()
            .map(|l| (l.src, l.dst))
            .collect::<Vec<_>>()
    };
    assert_eq!(topology(&imported.model), topology(&m));
    let mut edited = imported.model;
    edited.root.blocks[1]
        .params
        .insert("Indices".into(), "[2 1]".into());
    let bytes = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
    let again = read_slx_bytes(&bytes, "selector").unwrap();
    assert_eq!(
        again.model.root.blocks[1].params,
        edited.root.blocks[1].params
    );
    assert_eq!(topology(&again.model), topology(&edited));
}

#[test]
fn selector_both_aliases_consistent_edits_and_raw_conflicts_retained() {
    let mut m = selector_fixture();
    m.root.blocks[1]
        .params
        .insert("IndexParamArray".into(), "{'[3 1 3]'}".into());
    let imported = read_slx_bytes(&write_slx_bytes(&m, None).unwrap(), "selector").unwrap();
    assert!(!imported.model.root.blocks[1]
        .params
        .contains_key("IndexParamArray"));
    let mut edited = imported.model;
    edited.root.blocks[1]
        .params
        .insert("Indices".into(), "2".into());
    let again = read_slx_bytes(
        &write_slx_bytes(&edited, Some(&imported.preserved)).unwrap(),
        "selector",
    )
    .unwrap();
    assert_eq!(
        again.model.root.blocks[1].params,
        edited.root.blocks[1].params
    );

    for raw in ["{'[1 2]'}", "{'1','2'}"] {
        let mut m = selector_fixture();
        m.root.blocks[1]
            .params
            .insert("IndexParamArray".into(), raw.into());
        let imported = read_slx_bytes(&write_slx_bytes(&m, None).unwrap(), "selector").unwrap();
        assert_eq!(imported.model.root.blocks[1].params["Indices"], "[3 1 3]");
        assert_eq!(imported.model.root.blocks[1].params["IndexParamArray"], raw);
        let again = read_slx_bytes(
            &write_slx_bytes(&imported.model, Some(&imported.preserved)).unwrap(),
            "selector",
        )
        .unwrap();
        assert_eq!(
            again.model.root.blocks[1].params,
            imported.model.root.blocks[1].params
        );
    }
}

#[test]
fn nested_effective_properties_are_never_flattened_or_silently_rewritten() {
    use sim_slx::opc::{read_package, write_package};
    for (name, raw) in [
        ("IndexParamArray", "{'[3 1 3]'}<Cell>unrecognized</Cell>"),
        ("IndexParamArray", "<Cell>unrecognized</Cell>"),
        ("Indices", "[3 1 3]<Cell>unrecognized</Cell>"),
    ] {
        let mut m = selector_fixture();
        let b = &mut m.root.blocks[1];
        if name == "IndexParamArray" {
            b.params.remove("Indices");
            b.params.insert(name.into(), "{'[3 1 3]'}".into());
        }
        let normal = write_slx_bytes(&m, None).unwrap();
        let mut zip = read_package(&normal).unwrap();
        let prefix = format!("<P Name=\"{name}\">");
        let mut changed = false;
        for part in &mut zip.parts {
            if let Ok(xml) = std::str::from_utf8(&part.data) {
                if let Some(at) = xml.find(&prefix) {
                    let content = at + prefix.len();
                    let end = content + xml[content..].find("</P>").unwrap();
                    let mut xml = xml.to_owned();
                    xml.replace_range(content..end, raw);
                    part.data = xml.into_bytes();
                    changed = true;
                }
            }
        }
        assert!(changed);
        let imported = read_slx_bytes(&write_package(&zip).unwrap(), "selector").unwrap();
        assert!(sim_core::library::selector_has_nested_xml(
            &imported.model.root.blocks[1]
        ));
        assert!(write_slx_bytes(&imported.model, None).is_err());
        let mut edited = imported.model;
        // A harmless name edit must retain the original unsupported element.
        edited.root.blocks[0].name = "renamed source".into();
        let output = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
        let parts = read_package(&output).unwrap();
        assert!(parts
            .parts
            .iter()
            .any(|part| std::str::from_utf8(&part.data).is_ok_and(|xml| xml.contains(raw))));
        let back = read_slx_bytes(&output, "selector").unwrap();
        assert!(sim_core::library::selector_has_nested_xml(
            &back.model.root.blocks[1]
        ));
        edited.root.blocks[1]
            .params
            .insert("Indices".into(), "2".into());
        assert!(write_slx_bytes(&edited, Some(&imported.preserved)).is_err());
    }
}
