//! Synthetic XML package and genuine import/export paths, not native Simulink fixtures.
use sim_slx::{opc::read_package, read_slx_bytes, write_slx_bytes};
use std::io::Write;
const PATH: &str = "simulink/systems/system_root.xml";
const ROOT: &str = r#"<System><Block BlockType="Reference" Name="Repeating Sequence" SID="1"><P Name="SourceBlock">simulink/Sources/Repeating Sequence</P><P Name="SourceType">Repeating Sequence</P><P Name="rep_seq_t">[0 20]</P><InstanceData><P Name="rep_seq_t">[0 .25 .75]</P><P Name="rep_seq_y">[1 3 -1]</P><Other/></InstanceData></Block></System>"#;
fn zip(root: &str) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default();
        for (name,bytes) in [
            ("[Content_Types].xml",br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.as_slice()),
            (PATH,root.as_bytes()),
            ("opaque/preserved.bin",b"untouched".as_slice())] {
            w.start_file(name,o).unwrap();w.write_all(bytes).unwrap();
        }
        w.finish().unwrap();
    }
    buf.into_inner()
}
#[test]
fn effective_masked_values_survive_edit_and_reopen_and_fresh_export() {
    let bytes = zip(ROOT);
    let mut m = read_slx_bytes(&bytes, "m").unwrap();
    let unchanged = write_slx_bytes(&m.model, Some(&m.preserved)).unwrap();
    assert_eq!(
        read_package(&unchanged).unwrap(),
        read_package(&bytes).unwrap()
    );
    let b = &mut m.model.root.blocks[0];
    assert_eq!(b.block_type, "RepeatingSequence");
    assert_eq!(b.params["rep_seq_t"], "[0 .25 .75]");
    b.params.insert("rep_seq_t".into(), "[0 .5 1]".into());
    b.params.insert("rep_seq_y".into(), "[3 1 4]".into());
    let edited = write_slx_bytes(&m.model, Some(&m.preserved)).unwrap();
    let pkg = read_package(&edited).unwrap();
    let xml = String::from_utf8_lossy(&pkg.part(PATH).unwrap().data);
    assert!(xml.contains(r#"<P Name="rep_seq_t">[0 20]</P>"#));
    assert!(xml.contains(r#"<P Name="rep_seq_t">[0 .5 1]</P>"#));
    assert!(xml.contains("<Other/>"));
    assert_eq!(pkg.part("opaque/preserved.bin").unwrap().data, b"untouched");
    assert_eq!(read_slx_bytes(&edited, "m").unwrap().model, m.model);
    let fresh = write_slx_bytes(&m.model, None).unwrap();
    let fresh_pkg = read_package(&fresh).unwrap();
    let xml = String::from_utf8_lossy(&fresh_pkg.part(PATH).unwrap().data);
    assert!(xml.contains(r#"BlockType="Reference""#));
    assert!(xml.contains("<InstanceData>"));
    assert_eq!(
        read_slx_bytes(&fresh, "m").unwrap().model.root.blocks[0].params,
        m.model.root.blocks[0].params
    );
}
#[test]
fn unsupported_nested_mask_is_not_flattened_or_reinterpreted() {
    for root in [
        ROOT.replace("[0 .25 .75]", "[0 .25 .75]<Cell>foreign</Cell>"),
        ROOT.replace(
            "Repeating Sequence</P><P Name=\"rep_seq_t\"",
            "Other Sequence</P><P Name=\"rep_seq_t\"",
        ),
    ] {
        let bytes = zip(&root);
        let mut m = read_slx_bytes(&bytes, "m").unwrap();
        assert!(m.model.root.blocks[0]
            .params
            .contains_key("__repeating_unsupported_xml"));
        assert!(write_slx_bytes(&m.model, None).is_err());
        m.model.root.blocks[0].name = "Renamed".into();
        let saved = write_slx_bytes(&m.model, Some(&m.preserved)).unwrap();
        let back = read_slx_bytes(&saved, "m").unwrap();
        assert!(back.model.root.blocks[0]
            .params
            .contains_key("__repeating_unsupported_xml"));
        let pkg = read_package(&saved).unwrap();
        let xml = String::from_utf8_lossy(&pkg.part(PATH).unwrap().data);
        if root.contains("<Cell>") {
            assert!(xml.contains("<Cell>foreign</Cell>"));
        }
        m.model.root.blocks[0]
            .params
            .insert("rep_seq_t".into(), "[0 10]".into());
        assert!(write_slx_bytes(&m.model, Some(&m.preserved)).is_err());
    }
}
#[test]
fn adding_repeating_sequence_to_preserved_document_uses_masked_library() {
    let bytes = zip("<System/>");
    let mut m = read_slx_bytes(&bytes, "m").unwrap();
    let from = read_slx_bytes(&zip(ROOT), "source").unwrap();
    m.model.root.blocks.push(from.model.root.blocks[0].clone());
    let saved = write_slx_bytes(&m.model, Some(&m.preserved)).unwrap();
    let pkg = read_package(&saved).unwrap();
    let xml = String::from_utf8_lossy(&pkg.part(PATH).unwrap().data);
    assert!(xml.contains(r#"BlockType="Reference""#));
    assert!(xml.contains("<InstanceData>"));
    assert_eq!(
        read_slx_bytes(&saved, "m").unwrap().model.root.blocks[0].params,
        m.model.root.blocks[0].params
    );
}

#[test]
fn direct_block_with_instance_data_edits_the_effective_owner() {
    let root = ROOT.replace("BlockType=\"Reference\"", "BlockType=\"RepeatingSequence\"");
    let mut m = read_slx_bytes(&zip(&root), "m").unwrap();
    assert_eq!(m.model.root.blocks[0].params["rep_seq_t"], "[0 .25 .75]");
    m.model.root.blocks[0]
        .params
        .insert("rep_seq_t".into(), "[0 .5 1]".into());
    let saved = write_slx_bytes(&m.model, Some(&m.preserved)).unwrap();
    let pkg = read_package(&saved).unwrap();
    let xml = String::from_utf8_lossy(&pkg.part(PATH).unwrap().data);
    assert!(xml.contains(r#"<P Name="rep_seq_t">[0 20]</P>"#), "{xml}");
    assert_eq!(
        read_slx_bytes(&saved, "m").unwrap().model.root.blocks[0].params["rep_seq_t"],
        "[0 .5 1]"
    );
}

#[test]
fn nested_library_identity_is_not_silently_treated_as_standard_source() {
    let nested_source = ROOT.replace(
        "simulink/Sources/Repeating Sequence</P>",
        "simulink/Sources/Repeating Sequence<Unknown/></P>",
    );
    let nested_type = ROOT.replace(
        r#"Repeating Sequence</P><P Name="rep_seq_t""#,
        r#"Repeating Sequence<Unknown/></P><P Name="rep_seq_t""#,
    );
    let nested_library = ROOT.replace(
        "<InstanceData>",
        r#"<P Name="LibrarySourceBlock">simulink/Sources/Repeating Sequence<Unknown/></P><InstanceData>"#,
    );
    for root in [nested_source, nested_type, nested_library] {
        let mut m = read_slx_bytes(&zip(&root), "m").unwrap();
        assert!(
            m.model.root.blocks[0]
                .params
                .contains_key("__repeating_unsupported_xml"),
            "{root}"
        );
        assert!(write_slx_bytes(&m.model, None).is_err());
        m.model.root.blocks[0].name = "Renamed".into();
        let saved = write_slx_bytes(&m.model, Some(&m.preserved)).unwrap();
        let pkg = read_package(&saved).unwrap();
        let xml = String::from_utf8_lossy(&pkg.part(PATH).unwrap().data);
        assert!(xml.contains("<Unknown/>"), "{xml}");
        assert!(read_slx_bytes(&saved, "m").unwrap().model.root.blocks[0]
            .params
            .contains_key("__repeating_unsupported_xml"));
    }
}
