use sim_core::json::load_from_path;
use sim_slx::{read_slx_bytes, write_slx_bytes};
#[test]
fn finite_workspace_source_slx_preserves_parameters() {
    let mut m = load_from_path(&std::path::PathBuf::from(format!(
        "{}/../../tests/fixtures/models/gain_constant.json",
        env!("CARGO_MANIFEST_DIR")
    )))
    .unwrap();
    let b = &mut m.root.blocks[0];
    b.block_type = "FromWorkspace".into();
    b.name = "From Workspace".into();
    b.params.clear();
    for (k, v) in [
        ("VariableName", "[0.25 2; 0.75 4; 1.5 1]"),
        ("SampleTime", "0"),
        ("Interpolate", "on"),
        ("OutputAfterFinalValue", "Holding final value"),
        ("OutDataTypeStr", "double"),
        ("ZeroCross", "off"),
    ] {
        b.params.insert(k.into(), v.into());
    }
    let z = write_slx_bytes(&m, None).unwrap();
    let back = read_slx_bytes(&z, "from_workspace").unwrap();
    assert!(
        back.report.unsupported_blocks.is_empty(),
        "{:?}",
        back.report
    );
    assert_eq!(back.model.root.blocks[0].params, m.root.blocks[0].params);
    assert_eq!(
        back.model
            .root
            .lines
            .iter()
            .map(|l| (l.src, l.dst))
            .collect::<Vec<_>>(),
        m.root
            .lines
            .iter()
            .map(|l| (l.src, l.dst))
            .collect::<Vec<_>>()
    );
    // Preserve raw parameters while editing known block settings in a package.
    let mut edited = back.model;
    edited.root.blocks[0]
        .params
        .insert("VariableName".into(), "[0 8;1 9]".into());
    edited.root.blocks[0]
        .params
        .insert("OutputAfterFinalValue".into(), "Extrapolation".into());
    let again = read_slx_bytes(
        &write_slx_bytes(&edited, Some(&back.preserved)).unwrap(),
        "from_workspace",
    )
    .unwrap();
    assert!(again.report.unsupported_blocks.is_empty());
    assert_eq!(
        again.model.root.blocks[0].params,
        edited.root.blocks[0].params
    );
}
