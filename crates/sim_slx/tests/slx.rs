//! SLX layer tests. Fixtures here are synthetic; they are NOT files saved by Simulink.
use sim_core::json::load_from_path;
use sim_slx::opc::*;
use sim_slx::xml::*;
use sim_slx::*;
use std::collections::BTreeSet;
use std::io::Write;

fn fx(name: &str) -> sim_core::model::Model {
    load_from_path(&std::path::PathBuf::from(format!(
        "{}/../../tests/fixtures/models/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    )))
    .unwrap()
}

fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (n, d) in entries {
            w.start_file(*n, o).unwrap();
            w.write_all(d).unwrap();
        }
        w.finish().unwrap();
    }
    buf.into_inner()
}

const CT: &[u8] = br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/a/b.xml" ContentType="application/x-test"/></Types>"#;

#[test]
fn opc_lossless() {
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("_rels/.rels", b"<Relationships/>"),
        ("a/b.xml", b"<b/>"),
        ("c.xml", b"<c/>"),
        ("bin/data.bin", &[0, 1, 2, 255]),
    ]);
    let p = read_package(&z).unwrap();
    assert_eq!(
        p.parts.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(),
        vec![
            "[Content_Types].xml",
            "_rels/.rels",
            "a/b.xml",
            "c.xml",
            "bin/data.bin"
        ]
    );
    assert_eq!(
        p.content_type("a/b.xml").as_deref(),
        Some("application/x-test")
    );
    assert_eq!(p.content_type("c.xml").as_deref(), Some("application/xml"));
    assert_eq!(p.content_type("bin/data.bin"), None);
    assert_eq!(read_package(&write_package(&p).unwrap()).unwrap(), p);
    assert!(read_package(&[]).is_err());
    assert!(
        matches!(read_package(&make_zip(&[("x.xml", b"<x/>")])), Err(SlxError::Package(m)) if m.contains("Content_Types"))
    );
}

#[test]
fn xml_lossless() {
    let x = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<ModelInformation Version=\"1.0\">\n  <Model Name=\"m\">\n    <P Name=\"Gain\">3 &amp; 4</P>\n    <!-- c -->\n    <![CDATA[x<y]]>\n    <Empty/>\n    <N>増幅</N>\n  </Model>\n</ModelInformation>\n";
    let d = parse_xml("t", x.as_bytes()).unwrap();
    assert_eq!(String::from_utf8(write_xml(&d)).unwrap(), x);
    let model = d.root().unwrap().children_named("Model").next().unwrap();
    let p = model.children_named("P").next().unwrap();
    assert_eq!(
        (p.attr("Name").as_deref(), p.text().as_str()),
        (Some("Gain"), "3 & 4")
    );
    let mut a = parse_xml("t", b"<A b=\"1\" a=\"2\"/>").unwrap();
    a.root_mut().unwrap().set_attr("a", "x&y");
    assert_eq!(
        String::from_utf8(write_xml(&a)).unwrap(),
        "<A b=\"1\" a=\"x&amp;y\"/>"
    );
    let mut t = parse_xml("t", b"<P>v</P>").unwrap();
    t.root_mut().unwrap().set_text("1<2");
    assert_eq!(String::from_utf8(write_xml(&t)).unwrap(), "<P>1&lt;2</P>");
    assert_eq!(unescape("&#65;&#x42;&lt;"), "AB<");
    assert!(parse_xml("t", b"<A><B></A>").is_err());
    assert!(parse_xml("t", b"<A>").is_err());
    assert!(parse_xml("t", b"").unwrap().root().is_none());
}

#[test]
fn attribute_whitespace_survives_a_round_trip() {
    // Attribute-value normalization would turn a literal \n, \r or \t into a space.
    let mut doc = XmlDocument::default();
    let mut e = XmlElement::new("P");
    let value = "a\nb\tc\rd";
    e.set_attr("Name", value);
    doc.nodes.push(XmlNode::Element(e));
    let bytes = write_xml(&doc);
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(text.contains("&#10;"), "{text}");
    assert!(text.contains("&#13;"), "{text}");
    assert!(text.contains("&#9;"), "{text}");
    let back = parse_xml("p.xml", &bytes).unwrap();
    assert_eq!(back.root().unwrap().attr("Name").as_deref(), Some(value));
}

#[test]
fn unknown_entity_is_an_error_instead_of_an_empty_string() {
    match parse_xml("p.xml", br#"<P Name="&foo;"/>"#) {
        Err(SlxError::Xml { part, message }) => {
            assert_eq!(part, "p.xml");
            assert_eq!(message, "unknown entity '&foo;'");
        }
        other => panic!("expected an XML error, got {other:?}"),
    }
    match parse_xml("p.xml", b"<P>&foo;</P>") {
        Err(SlxError::Xml { message, .. }) => assert_eq!(message, "unknown entity '&foo;'"),
        other => panic!("expected an XML error, got {other:?}"),
    }
    // The entities XML defines still decode.
    let back = parse_xml("p.xml", br#"<P Name="a &amp; b &#10; c"/>"#).unwrap();
    assert_eq!(
        back.root().unwrap().attr("Name").as_deref(),
        Some("a & b \n c")
    );
}

fn connections(m: &sim_core::model::Model) -> BTreeSet<(u32, u32, u32, u32)> {
    fn rec(s: &sim_core::model::System, out: &mut BTreeSet<(u32, u32, u32, u32)>) {
        for l in &s.lines {
            for d in l.destinations() {
                out.insert((l.src.block.0, l.src.port, d.block.0, d.port));
            }
        }
        for b in &s.blocks {
            if let Some(c) = &b.system {
                rec(c, out);
            }
        }
    }
    let mut out = BTreeSet::new();
    rec(&m.root, &mut out);
    out
}

#[test]
fn roundtrip_fixtures() {
    for name in [
        "step_gain_scope",
        "first_order_lag",
        "pi_loop",
        "math_blocks",
        "subsystem_gain",
        "accumulator",
        "pulse_ramp",
    ] {
        let m = fx(name);
        let bytes = write_slx_bytes(&m, None).unwrap();
        let back = read_slx_bytes(&bytes, name).unwrap();
        assert!(
            back.report.unsupported_blocks.is_empty(),
            "{name}: {:?}",
            back.report
        );
        assert_eq!(connections(&back.model), connections(&m), "{name}");
        let strip = |s: &sim_core::model::System| {
            s.blocks
                .iter()
                .map(|b| {
                    (
                        b.sid,
                        b.block_type.clone(),
                        b.name.clone(),
                        b.position,
                        b.params.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(strip(&back.model.root), strip(&m.root), "{name}");
        assert_eq!(back.model.config.stop_time, m.config.stop_time);
        // second round trip through the preserved package
        let again = read_slx_bytes(
            &write_slx_bytes(&back.model, Some(&back.preserved)).unwrap(),
            name,
        )
        .unwrap();
        assert_eq!(connections(&again.model), connections(&m));
    }
}

#[test]
fn split_system_layout_and_unsupported() {
    let root = br#"<?xml version="1.0" encoding="utf-8"?>
<System>
  <Block BlockType="Constant" Name="Constant" SID="1"><P Name="Position">[20, 20, 50, 50]</P><P Name="Value">2</P></Block>
  <Block BlockType="Gain" Name="Gain" SID="2"><P Name="Position">[100, 20, 130, 50]</P><P Name="Gain">3</P></Block>
  <Block BlockType="Mystery" Name="Mystery" SID="3"><P Name="Position">[180, 20, 185, 60]</P></Block>
  <Block BlockType="Scope" Name="Scope" SID="4"><P Name="Position">[240, 20, 270, 52]</P></Block>
  <Line><P Name="Src">1#out:1</P><P Name="Dst">2#in:1</P></Line>
  <Line><P Name="Src">2#out:1</P><Branch><P Name="Dst">4#in:1</P></Branch><Branch><P Name="Dst">3#in:1</P></Branch></Line>
</System>"#;
    let cfg = br#"<ConfigSet><Object><P Name="StopTime">5.0</P><P Name="Solver">ode23</P></Object></ConfigSet>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
        ("simulink/configSet0.xml", cfg),
        ("metadata/thumbnail.png", &[1, 2, 3]),
    ]);
    let imp = read_slx_bytes(&z, "synthetic").unwrap();
    assert_eq!(imp.model.root.blocks.len(), 4);
    assert_eq!(imp.model.config.stop_time, 5.0);
    assert_eq!(imp.model.config.solver, sim_core::model::SolverKind::Ode23);
    assert_eq!(
        imp.report.unsupported_blocks,
        vec![("synthetic/Mystery".to_string(), "Mystery".to_string())]
    );
    assert_eq!(imp.model.root.blocks[1].params["Gain"], "3");
    assert_eq!(imp.model.root.blocks[1].params["SampleTime"], "-1");
    let out = write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap();
    let pkg = read_package(&out).unwrap();
    assert!(
        pkg.part("metadata/thumbnail.png").is_some()
            && pkg.part("simulink/configSet0.xml").is_some()
    );
    assert_eq!(
        connections(&read_slx_bytes(&out, "s").unwrap().model),
        connections(&imp.model)
    );
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.slx");
    std::fs::write(&p, b"x").unwrap();
    assert!(write_slx(&imp.model, None, &p).is_err());
}

#[test]
fn composite_sids_do_not_collide_and_are_restored() {
    let root = br#"<System><Block BlockType="Constant" Name="C" SID="25"><P Name="Value">2</P></Block><Block BlockType="SubSystem" Name="S" SID="36"><System Ref="system_36"/></Block><Line><P Name="Src">25#out:1</P><P Name="Dst">36#in:1</P></Line></System>"#;
    let child = br#"<System><Block BlockType="Inport" Name="In1" SID="36::1"/><Block BlockType="Gain" Name="G" SID="36::25"><P Name="Gain">3</P></Block><Block BlockType="Outport" Name="Out1" SID="36::2"/><Line><P Name="Src">36::1#out:1</P><P Name="Dst">36::25#in:1</P></Line></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
        ("simulink/systems/system_36.xml", child),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert_eq!(imp.model.root.blocks[0].sid.0, 25);
    assert_eq!(imp.model.root.blocks[1].sid.0, 36);
    let child = imp.model.root.blocks[1].system.as_ref().unwrap();
    assert_eq!(
        child.blocks.iter().map(|b| b.sid.0).collect::<Vec<_>>(),
        vec![37, 38, 39]
    );
    assert_eq!(child.lines[0].src.block.0, 37);
    assert_eq!(child.lines[0].dst.unwrap().block.0, 38);
    assert_eq!(imp.preserved.sid_map[&sim_core::ids::BlockId(38)], "36::25");
    let output = write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap();
    assert_eq!(read_slx_bytes(&output, "m").unwrap().model, imp.model);
    let outpkg = read_package(&output).unwrap();
    let xml = String::from_utf8_lossy(&outpkg.part("simulink/systems/system_36.xml").unwrap().data);
    assert!(xml.contains("SID=\"36::25\""));
    assert!(xml.contains("36::1#out:1"));
}

#[test]
fn block_rotation_and_mirror_map_to_orientations() {
    use sim_core::model::Orientation::{Down, Left, Right, Up};

    let cases = [
        ("0", "off", Right),
        ("0", "on", Left),
        ("90", "off", Down),
        ("90", "on", Up),
        ("180", "off", Left),
        ("180", "on", Right),
        ("270", "off", Up),
        ("270", "on", Down),
    ];
    let blocks = cases
        .iter()
        .enumerate()
        .map(|(index, (rotation, mirror, _))| {
            format!(
                "<Block BlockType=\"Gain\" Name=\"G{index}\" SID=\"{}\"><P Name=\"BlockRotation\">{rotation}</P><P Name=\"BlockMirror\">{mirror}</P></Block>",
                index + 1
            )
        })
        .collect::<String>();
    let root = format!("<System>{blocks}</System>");
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root.as_bytes()),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    for (block, (_, _, expected)) in imp.model.root.blocks.iter().zip(cases) {
        assert_eq!(block.orientation, expected);
    }
    assert!(imp.report.info.iter().any(|line| {
        line == "2 blocks rotated by 180 degrees were mapped to a flip; port order may differ"
    }));
}

#[test]
fn legacy_missing_and_invalid_block_orientation_values_are_handled() {
    let make_import = |block: &str| {
        let root = format!("<System>{block}</System>");
        let z = make_zip(&[
            ("[Content_Types].xml", CT),
            ("simulink/systems/system_root.xml", root.as_bytes()),
        ]);
        read_slx_bytes(&z, "m").unwrap()
    };

    let legacy = make_import(
        "<Block BlockType=\"Gain\" Name=\"G\" SID=\"1\"><P Name=\"Orientation\">up</P></Block>",
    );
    assert_eq!(
        legacy.model.root.blocks[0].orientation,
        sim_core::model::Orientation::Up
    );
    let missing = make_import("<Block BlockType=\"Gain\" Name=\"G\" SID=\"1\"/>");
    assert_eq!(
        missing.model.root.blocks[0].orientation,
        sim_core::model::Orientation::Right
    );

    for value in ["45", "not-a-number"] {
        let invalid = make_import(&format!(
            "<Block BlockType=\"Gain\" Name=\"G\" SID=\"1\"><P Name=\"BlockRotation\">{value}</P></Block>"
        ));
        assert_eq!(
            invalid.model.root.blocks[0].orientation,
            sim_core::model::Orientation::Right
        );
        assert_eq!(invalid.report.warnings.len(), 1);
    }
}

#[test]
fn new_and_preserved_exports_roundtrip_block_orientations() {
    use sim_core::model::Orientation::{Down, Left, Right, Up};

    let root = br#"<System><Block BlockType="Gain" Name="G" SID="1"><P Name="Position">[0, 0, 30, 30]</P><P Name="Orientation">right</P></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let mut imp = read_slx_bytes(&z, "m").unwrap();
    assert_eq!(
        write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap(),
        write_package(&imp.preserved.package).unwrap()
    );
    let new_orientations = [Right, Left, Down, Up];
    imp.model.root.blocks = new_orientations
        .into_iter()
        .enumerate()
        .map(|(index, orientation)| {
            let mut block = imp.model.root.blocks[0].clone();
            block.sid = sim_core::ids::BlockId(index as u32 + 1);
            block.name = format!("G{index}");
            block.orientation = orientation;
            block
        })
        .collect();
    let generated = write_slx_bytes(&imp.model, None).unwrap();
    let generated_model = read_slx_bytes(&generated, "m").unwrap().model;
    assert_eq!(
        generated_model
            .root
            .blocks
            .iter()
            .map(|block| block.orientation)
            .collect::<Vec<_>>(),
        new_orientations
    );
    let generated_package = read_package(&generated).unwrap();
    // New packages keep the root system in system_root.xml (#177).
    let generated_root = parse_xml(
        "simulink/systems/system_root.xml",
        &generated_package
            .part("simulink/systems/system_root.xml")
            .unwrap()
            .data,
    )
    .unwrap();
    let generated_system = generated_root.root().unwrap();
    let encoded: Vec<_> = generated_system
        .children_named("Block")
        .map(|block| {
            let params = block
                .children_named("P")
                .filter_map(|p| Some((p.attr("Name")?, p.text())))
                .collect::<std::collections::BTreeMap<_, _>>();
            (
                params.get("BlockRotation").cloned(),
                params.get("BlockMirror").cloned(),
                params.contains_key("Orientation"),
            )
        })
        .collect();
    assert_eq!(
        encoded,
        vec![
            (None, None, false),
            (None, Some("on".into()), false),
            (Some("90".into()), None, false),
            (Some("270".into()), None, false),
        ]
    );

    imp.model.root.blocks[0].orientation = Up;
    let preserved = write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap();
    let preserved_model = read_slx_bytes(&preserved, "m").unwrap().model;
    assert_eq!(preserved_model.root.blocks[0].orientation, Up);
    let package = read_package(&preserved).unwrap();
    let xml = String::from_utf8_lossy(
        &package
            .part("simulink/systems/system_root.xml")
            .unwrap()
            .data,
    );
    assert!(xml.contains("<P Name=\"BlockRotation\">270</P>"));
    assert!(!xml.contains("Name=\"Orientation\""));
}

#[test]
fn unchanged_import_export_keeps_every_original_part() {
    let root = br#"<System><Block BlockType="Gain" Name="G" SID="1"><P Name="Position">[10, 10, 40, 40]</P><P Name="Gain">3</P><P Name="ZOrder">2</P></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
        (
            "simulink/systems/_rels/system_root.xml.rels",
            b"<Relationships/>",
        ),
        ("simulink/stateflow/machine.xml", b"<Machine/>"),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    let expected = write_package(&imp.preserved.package).unwrap();
    assert_eq!(
        write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap(),
        expected
    );
}

#[test]
fn duplicate_direct_properties_keep_effective_edit_on_reopen() {
    let system = r#"<System><Block BlockType="Gain" Name="G" SID="1"><P Name="Position">[0, 0, 30, 30]</P><P Name="Gain">1</P><P Name="Commented">off</P><P Name="Position">[10, 10, 40, 40]</P><P Name="Gain">3</P><P Name="Commented">on</P><P Name="Unknown">keep</P></Block></System>"#;
    let legacy =
        format!("<ModelInformation><Model Name=\"dup\">{system}</Model></ModelInformation>");
    for (path, source) in [
        ("simulink/systems/system_root.xml", system),
        ("simulink/blockdiagram.xml", legacy.as_str()),
    ] {
        let z = make_zip(&[
            ("[Content_Types].xml", CT),
            (path, source.as_bytes()),
            ("simulink/stateflow/extra.xml", b"<Stateflow/>"),
        ]);
        let mut imp = read_slx_bytes(&z, "dup").unwrap();
        assert_eq!(
            write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap(),
            write_package(&imp.preserved.package).unwrap()
        );
        let block = &mut imp.model.root.blocks[0];
        assert_eq!(block.params["Gain"], "3");
        assert_eq!(block.params["Commented"], "on");
        block.params.insert("Gain".into(), "9".into());
        block.params.remove("Commented");
        block.position = sim_core::geom::Rect::new(50.0, 50.0, 80.0, 80.0);
        let exported = write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap();
        let reread = read_slx_bytes(&exported, "dup").unwrap();
        assert_eq!(reread.model.root.blocks[0], imp.model.root.blocks[0]);
        let xml = part_xml(&exported, path);
        assert!(xml.contains("<P Name=\"Gain\">1</P>"), "{xml}");
        assert!(
            xml.contains("<P Name=\"Position\">[0, 0, 30, 30]</P>"),
            "{xml}"
        );
        assert_eq!(
            xml.matches("<P Name=\"Commented\">off</P>").count(),
            2,
            "{xml}"
        );
        assert!(xml.contains("<P Name=\"Unknown\">keep</P>"), "{xml}");
        assert_eq!(
            read_package(&exported)
                .unwrap()
                .part("simulink/stateflow/extra.xml")
                .unwrap()
                .data,
            b"<Stateflow/>"
        );
    }
}

#[test]
fn changed_parameter_patches_only_its_original_value() {
    let root = br#"<System><Block BlockType="Gain" Name="G" SID="1"><P Name="Position">[10, 10, 40, 40]</P><P Name="ZOrder">2</P><P Name="Gain">3</P><P Name="GraphicalSettings">keep</P></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
        ("simulink/stateflow/machine.xml", b"<Machine/>"),
    ]);
    let mut imp = read_slx_bytes(&z, "m").unwrap();
    imp.model.root.blocks[0]
        .params
        .insert("Gain".into(), "5".into());
    let out = read_package(&write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap()).unwrap();
    let patched =
        String::from_utf8_lossy(&out.part("simulink/systems/system_root.xml").unwrap().data);
    assert!(patched.contains("<P Name=\"Gain\">5</P>"));
    assert!(patched.contains("<P Name=\"GraphicalSettings\">keep</P>"));
    assert_eq!(
        out.part("simulink/stateflow/machine.xml").unwrap().data,
        b"<Machine/>"
    );
    assert_eq!(
        read_slx_bytes(&write_package(&out).unwrap(), "m")
            .unwrap()
            .model,
        imp.model
    );
}

#[test]
fn missing_changed_parameter_is_inserted_after_position() {
    let root = br#"<System><Block BlockType="Gain" Name="G" SID="1"><P Name="Position">[10, 10, 40, 40]</P><P Name="ZOrder">2</P></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let mut imp = read_slx_bytes(&z, "m").unwrap();
    imp.model.root.blocks[0]
        .params
        .insert("Gain".into(), "5".into());
    let out = read_package(&write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap()).unwrap();
    let patched =
        String::from_utf8_lossy(&out.part("simulink/systems/system_root.xml").unwrap().data);
    let position = patched.find("Name=\"Position\"").unwrap();
    let gain = patched.find("Name=\"Gain\"").unwrap();
    let z_order = patched.find("Name=\"ZOrder\"").unwrap();
    assert!(position < gain && gain < z_order);
}

#[test]
fn preserved_export_adds_and_deletes_only_requested_blocks() {
    let root = br#"<System><Block BlockType="Gain" Name="G" SID="1"><P Name="Position">[10, 10, 40, 40]</P><P Name="Gain">3</P></Block><Block BlockType="Terminator" Name="T" SID="2"><PortCounts in="1"/></Block><Line><P Name="Src">1#out:1</P><P Name="Dst">2#in:1</P></Line></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let mut imp = read_slx_bytes(&z, "m").unwrap();
    let original = String::from_utf8(root.to_vec()).unwrap();
    let mut added = sim_core::model::Block {
        sid: sim_core::ids::BlockId(3),
        block_type: "Constant".into(),
        name: "C".into(),
        position: sim_core::geom::Rect::new(60.0, 10.0, 90.0, 40.0),
        orientation: sim_core::model::Orientation::Right,
        params: [
            ("Value".into(), "4".into()),
            ("SampleTime".into(), "inf".into()),
        ]
        .into_iter()
        .collect(),
        system: None,
    };
    sim_core::library::fill_default_params(&mut added);
    imp.model.root.insert_block_sorted(added);
    imp.model.next_sid = 4;
    let out = read_package(&write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap()).unwrap();
    let xml = String::from_utf8_lossy(&out.part("simulink/systems/system_root.xml").unwrap().data);
    assert!(xml.contains("BlockType=\"Gain\" Name=\"G\" SID=\"1\""));
    assert!(xml.contains("BlockType=\"Terminator\" Name=\"T\" SID=\"2\""));
    assert!(xml.contains("BlockType=\"Constant\" Name=\"C\" SID=\"3\""));
    assert!(original.contains("SID=\"1\""));
    assert_eq!(
        read_slx_bytes(&write_package(&out).unwrap(), "m")
            .unwrap()
            .model,
        imp.model
    );

    sim_core::edit::apply(
        &mut imp.model,
        sim_core::edit::Command::DeleteItems {
            path: sim_core::path::SystemPath::root(),
            blocks: vec![sim_core::ids::BlockId(2)],
            lines: vec![],
        },
    )
    .unwrap();
    let out = read_package(&write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap()).unwrap();
    let xml = String::from_utf8_lossy(&out.part("simulink/systems/system_root.xml").unwrap().data);
    assert!(xml.contains("SID=\"1\""));
    assert!(!xml.contains("SID=\"2\""));
    assert!(xml.contains("SID=\"3\""));
    assert!(!xml.contains("<P Name=\"Dst\">2#in:1</P>"));
    assert_eq!(
        read_slx_bytes(&write_package(&out).unwrap(), "m")
            .unwrap()
            .model
            .root
            .lines,
        imp.model.root.lines
    );
}

#[test]
fn direct_model_deletion_with_unpruned_represented_endpoint_is_refused() {
    let root = br#"<System><Block BlockType="Gain" Name="G" SID="1"/><Block BlockType="Terminator" Name="T" SID="2"/><Line><P Name="Src">1#out:1</P><P Name="Dst">2#in:1</P></Line></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let mut imp = read_slx_bytes(&z, "m").unwrap();
    // Bypassing the core edit command leaves a represented dangling block SID.
    imp.model.root.blocks.retain(|b| b.sid.0 != 2);
    assert_eq!(imp.model.root.lines, imp.preserved.baseline.root.lines);
    let err = write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap_err();
    assert!(
        matches!(err, sim_slx::error::SlxError::Unsupported(_)),
        "{err}"
    );
}

#[test]
fn changed_lines_are_rebuilt_and_non_split_systems_are_patched() {
    let root = br#"<System><Block BlockType="Gain" Name="G" SID="1"><P Name="Position">[0, 0, 30, 30]</P><P Name="Gain">3</P></Block><Block BlockType="Scope" Name="S" SID="2"><P Name="NumInputPorts">1</P></Block><Block BlockType="Terminator" Name="T" SID="3"><PortCounts in="1"/></Block><Line><P Name="Src">1#out:1</P><P Name="ZOrder">7</P><Branch><P Name="Points">[0, 20]</P><P Name="Dst">2#in:1</P></Branch><Branch><P Name="Dst">3#in:1</P></Branch></Line></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let mut imp = read_slx_bytes(&z, "split").unwrap();
    imp.model.root.blocks.retain(|b| b.sid.0 != 3);
    imp.model.next_sid = 3;
    imp.model.root.lines[0]
        .branches
        .retain(|b| b.dst.is_some_and(|d| d.block.0 != 3));
    let out = read_package(&write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap()).unwrap();
    let xml = String::from_utf8_lossy(&out.part("simulink/systems/system_root.xml").unwrap().data);
    assert!(!xml.contains("ZOrder"));
    // Rebuilt lines keep their bend points since #176.
    assert!(xml.contains("<P Name=\"Points\">[0, 20]</P>"));
    assert!(xml.contains("2#in:1"));
    assert!(!xml.contains("3#in:1"));
    assert_eq!(
        read_slx_bytes(&write_package(&out).unwrap(), "split")
            .unwrap()
            .model,
        imp.model
    );

    let bd = br#"<ModelInformation><Model Name="old"><System><Block BlockType="Gain" Name="G" SID="1"><P Name="Position">[0, 0, 30, 30]</P><P Name="Gain">3</P></Block></System></Model></ModelInformation>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/blockdiagram.xml", bd),
    ]);
    let mut imp = read_slx_bytes(&z, "old").unwrap();
    imp.model.root.blocks[0]
        .params
        .insert("Gain".into(), "5".into());
    let out = write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap();
    assert_eq!(read_slx_bytes(&out, "old").unwrap().model, imp.model);
}

#[test]
fn missing_original_sid_returns_error_without_panicking() {
    let root = br#"<System><Block BlockType="Gain" Name="G" SID="1"><P Name="Gain">3</P></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let mut imp = read_slx_bytes(&z, "m").unwrap();
    imp.model.root.blocks[0]
        .params
        .insert("Gain".into(), "5".into());
    imp.preserved
        .package
        .set_part("simulink/systems/system_root.xml", b"<System/>".to_vec());
    assert!(
        matches!(write_slx_bytes(&imp.model, Some(&imp.preserved)), Err(SlxError::Unsupported(message)) if message.contains("block SID 1 not found"))
    );
}

#[test]
fn r2026b_json_solver_settings_and_infinity_fallback() {
    let root = br#"<System><Block BlockType="Constant" Name="C" SID="1"/></System>"#;
    let info = br#"{"ConfigSetInfo":[{"Active":true,"PartName":"/simulink/configSet0.json"}]}"#;
    let cfg = br#"{"_object_class":"Simulink.ConfigSet","_properties":{"Components":{"_elements":[{"_object_class":"Simulink.SolverCC","_properties":{"StopTime":"5","SolverName":"ode23","MaxStep":"1e-3"}}]}}}"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
        ("simulink/configSetInfo.json", info),
        ("simulink/configSet0.json", cfg),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert_eq!(imp.model.config.stop_time, 5.0);
    assert_eq!(imp.model.config.solver, sim_core::model::SolverKind::Ode23);
    assert_eq!(imp.model.config.max_step, Some(1e-3));
    assert!(imp.report.warnings.is_empty());

    let inf = br#"{"_properties":{"Components":{"_elements":[{"_object_class":"Simulink.SolverCC","_properties":{"StopTime":"inf"}}]}}}"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
        ("simulink/configSet0.json", inf),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert_eq!(imp.model.config.stop_time, 10.0);
    assert!(imp
        .report
        .warnings
        .iter()
        .any(|w| w.contains("StopTime inf")));
    assert!(!sim_core::validate::validate_model(&imp.model)
        .iter()
        .any(|d| d.code == "E_INVALID_CONFIG"));
}

#[test]
fn a_broken_required_part_is_an_xml_error() {
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/blockdiagram.xml", b"<a><b></a>"),
    ]);
    match read_slx_bytes(&z, "m") {
        Err(SlxError::Xml { part, .. }) => assert_eq!(part, "simulink/blockdiagram.xml"),
        other => panic!("expected an XML error, got {other:?}"),
    }
    // The root system part of a split model is required as well.
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        (
            "simulink/systems/system_root.xml",
            b"<System><Block></System>",
        ),
    ]);
    match read_slx_bytes(&z, "m") {
        Err(SlxError::Xml { part, .. }) => assert_eq!(part, "simulink/systems/system_root.xml"),
        other => panic!("expected an XML error, got {other:?}"),
    }
}

#[test]
fn deep_required_xml_fails_safely_and_optional_bytes_are_preserved() {
    let deep = format!("{}{}", "<A>".repeat(257), "</A>".repeat(257));
    let root = br#"<System/>"#;
    let optional = "simulink/metadata/extra.xml";
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
        (optional, deep.as_bytes()),
    ]);
    let imp = read_slx_bytes(&z, "optional").unwrap();
    assert!(imp
        .report
        .warnings
        .iter()
        .any(|w| w.contains(optional) && w.contains("depth limit 256")));
    let out = read_package(&write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap()).unwrap();
    assert_eq!(out.part(optional).unwrap().data, deep.as_bytes());
    let bad_root = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", deep.as_bytes()),
    ]);
    assert!(
        matches!(read_slx_bytes(&bad_root,"required"), Err(SlxError::Xml {part, message}) if part == "simulink/systems/system_root.xml" && message.contains("depth limit 256"))
    );
}

#[test]
fn a_broken_optional_part_becomes_a_warning() {
    let root = br#"<System><Block BlockType="Gain" Name="G" SID="1"><P Name="Gain">2</P></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
        ("metadata/coreProperties.xml", b"<a><b></a>"),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert_eq!(imp.model.root.blocks.len(), 1);
    let hits: Vec<&String> = imp
        .report
        .warnings
        .iter()
        .filter(|w| w.contains("metadata/coreProperties.xml"))
        .collect();
    assert_eq!(hits.len(), 1, "{:?}", imp.report.warnings);
    assert!(hits[0].contains("could not be parsed"), "{hits:?}");
    assert!(hits[0].contains("ignored"), "{hits:?}");
}

#[test]
fn a_broken_unread_simulink_xml_part_becomes_a_warning() {
    let root = br#"<System><Block BlockType="Gain" Name="G" SID="1"><P Name="Gain">2</P></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
        ("simulink/unused/extra.xml", b"<a><b></a>"),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert_eq!(imp.model.root.blocks.len(), 1);
    let hits: Vec<&String> = imp
        .report
        .warnings
        .iter()
        .filter(|w| w.contains("simulink/unused/extra.xml"))
        .collect();
    assert_eq!(hits.len(), 1, "{:?}", imp.report.warnings);
    assert!(hits[0].contains("could not be parsed"), "{hits:?}");
    assert!(hits[0].contains("ignored"), "{hits:?}");
}

#[test]
fn a_position_that_is_not_a_number_is_reported_and_defaulted() {
    let root = br#"<System><Block BlockType="Gain" Name="G" SID="1"><P Name="Position">[10, x, 30, 40]</P><P Name="Gain">2</P></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert_eq!(imp.model.root.blocks.len(), 1);
    assert_eq!(
        imp.model.root.blocks[0].position,
        sim_core::geom::Rect::new(0.0, 0.0, 30.0, 30.0)
    );
    let hits: Vec<&String> = imp
        .report
        .warnings
        .iter()
        .filter(|w| w.contains("has a value that is not a number"))
        .collect();
    assert_eq!(hits.len(), 1, "{:?}", imp.report.warnings);
    assert!(hits[0].contains("Position"), "{hits:?}");
    assert!(hits[0].contains("'x'"), "{hits:?}");
    assert!(hits[0].contains("default position"), "{hits:?}");
}

#[test]
fn block_library_root_is_reported_as_unsupported() {
    let bd = br#"<ModelInformation><Library><System/></Library></ModelInformation>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/blockdiagram.xml", bd),
    ]);
    assert!(
        matches!(read_slx_bytes(&z, "lib"), Err(SlxError::Unsupported(message)) if message.contains("block library"))
    );
}

#[test]
fn edited_reference_mask_round_trips_without_touching_shadowed_properties() {
    let root = r#"<System><Block BlockType="Reference" Name="PID" SID="4"><P Name="SourceBlock">slpidlib/PID Controller</P><P Name="P">90</P><InstanceData><P Name="P">2</P><Other/></InstanceData></Block><Block BlockType="Reference" Name="Ramp" SID="7"><P Name="SourceBlock">simulink/Sources/Ramp</P><P Name="start">1</P><InstanceData><P Name="slope">3</P></InstanceData></Block></System>"#;
    let path = "simulink/systems/system_root.xml";
    let input = make_zip(&[
        ("[Content_Types].xml", CT),
        (path, root.as_bytes()),
        ("opaque/preserved.bin", b"untouched"),
    ]);
    let mut imported = read_slx_bytes(&input, "m").unwrap();
    let untouched = write_slx_bytes(&imported.model, Some(&imported.preserved)).unwrap();
    assert_eq!(
        read_package(&untouched).unwrap(),
        read_package(&input).unwrap()
    );
    let pid = &mut imported.model.root.blocks[0];
    assert_eq!(pid.params["P"], "2");
    pid.params.insert("P".into(), "8".into());
    let ramp = &mut imported.model.root.blocks[1];
    ramp.params.insert("start".into(), "5".into());
    ramp.params.insert("slope".into(), "9".into());
    ramp.params.insert("InitialOutput".into(), "12".into());
    let output = write_slx_bytes(&imported.model, Some(&imported.preserved)).unwrap();
    let expected = root
        .replace(r#"<P Name="P">2"#, r#"<P Name="P">8"#)
        .replace(r#"<P Name="start">1"#, r#"<P Name="start">5"#)
        .replace(
            r#"<P Name="slope">3</P>"#,
            r#"<P Name="slope">9</P><P Name="InitialOutput">12</P>"#,
        );
    let pkg = read_package(&output).unwrap();
    assert_eq!(pkg.part(path).unwrap().data, expected.as_bytes());
    let original = read_package(&input).unwrap();
    for part in &original.parts {
        if part.name != path {
            assert_eq!(pkg.part(&part.name).unwrap().data, part.data);
        }
    }
    assert_eq!(read_slx_bytes(&output, "m").unwrap().model, imported.model);
}

#[test]
fn reference_pid_controller_uses_instance_data() {
    let root = br#"<System><Block BlockType="Reference" Name="PID" SID="2"><PortCounts in="1" out="1"/><P Name="LibrarySourceBlock">simulink/Continuous/PID Controller</P><P Name="SourceBlock">slpidlib/PID Controller</P><InstanceData><P Name="P">2</P><P Name="I">3</P><P Name="D">0</P><P Name="N">100</P><P Name="Controller">PID</P><P Name="Form">Parallel</P></InstanceData></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    let pid = &imp.model.root.blocks[0];
    assert_eq!(pid.block_type, "PIDController");
    assert_eq!(pid.params["P"], "2");
    assert_eq!(pid.params["I"], "3");
    assert!(imp.report.unsupported_blocks.is_empty());
    let rerun = read_slx_bytes(&write_slx_bytes(&imp.model, None).unwrap(), "m").unwrap();
    assert_eq!(rerun.model.root.blocks[0].block_type, "PIDController");
}

#[test]
fn scoped_visibility_and_atomic_subsystem_are_imported() {
    let root = br#"<System><Block BlockType="GotoTagVisibility" Name="Visibility" SID="1"><P Name="GotoTag">speed</P></Block><Block BlockType="SubSystem" Name="Atomic" SID="2"><P Name="TreatAsAtomicUnit">on</P><System/></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert!(imp.report.unsupported_blocks.is_empty());
    assert_eq!(
        imp.model.root.blocks[0]
            .params
            .get("GotoTag")
            .map(String::as_str),
        Some("speed")
    );
    assert_eq!(
        imp.model.root.blocks[1]
            .params
            .get("TreatAsAtomicUnit")
            .map(String::as_str),
        Some("on")
    );
    let output = write_slx_bytes(&imp.model, None).unwrap();
    let roundtrip = read_slx_bytes(&output, "m").unwrap();
    assert_eq!(
        roundtrip.model.root.blocks[0]
            .params
            .get("GotoTag")
            .map(String::as_str),
        Some("speed")
    );
    assert_eq!(
        roundtrip.model.root.blocks[1]
            .params
            .get("TreatAsAtomicUnit")
            .map(String::as_str),
        Some("on")
    );
}

#[test]
fn opaque_port_counts_preserve_lines_and_aggregate_physical_connections() {
    let root = br#"<System>
<Block BlockType="Constant" Name="C" SID="1"/><Block BlockType="UnknownOpaqueBlock" Name="T" SID="2"><PortCounts in="1"/></Block>
<Block BlockType="Constant" Name="C1" SID="3"/><Block BlockType="MysteryRouting" Name="D" SID="4"><PortCounts in="1" out="2"/></Block><Block BlockType="Scope" Name="S" SID="5"><P Name="NumInputPorts">2</P></Block>
<Block BlockType="SimscapeBlock" Name="P1" SID="6"/><Block BlockType="SimscapeBlock" Name="P2" SID="7"/>
<Line><P Name="Src">1#out:1</P><P Name="Dst">2#in:1</P></Line><Line><P Name="Src">3#out:1</P><P Name="Dst">4#in:1</P></Line>
<Line><P Name="Src">4#out:1</P><P Name="Dst">5#in:1</P></Line><Line><P Name="Src">4#out:2</P><P Name="Dst">5#in:2</P></Line>
<Line><P Name="Src">6#lconn:1</P><P Name="Dst">7#rconn:1</P></Line><Line><P Name="Src">6#lconn:1</P><P Name="Dst">7#rconn:1</P></Line><Line><P Name="Src">6#lconn:1</P><P Name="Dst">7#rconn:1</P></Line>
</System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert_eq!(imp.model.root.lines.len(), 4);
    assert_eq!(
        imp.model.root.blocks[1]
            .params
            .get("__opaque_inputs")
            .map(String::as_str),
        Some("1")
    );
    assert_eq!(
        imp.model.root.blocks[3]
            .params
            .get("__opaque_outputs")
            .map(String::as_str),
        Some("2")
    );
    let diagnostics = sim_core::validate::validate_model(&imp.model);
    assert!(
        !diagnostics.iter().any(|d| d.code == "E_PORT_OUT_OF_RANGE"),
        "{diagnostics:?}"
    );
    // Physical connections are written back unchanged, so they are Preserved (#178).
    assert!(imp
        .report
        .preserved
        .iter()
        .any(|d| d
            .contains("3 physical connections are kept unless lines in this system are edited")));
    let out = write_slx_bytes(&imp.model, None).unwrap();
    let package = read_package(&out).unwrap();
    let xml = String::from_utf8_lossy(
        package
            .part("simulink/systems/system_root.xml")
            .map(|p| p.data.as_slice())
            .unwrap_or_default(),
    );
    assert!(!xml.contains("__opaque"));
    assert!(xml.contains("<PortCounts in=\"1\" out=\"2\"/>"));

    let invalid = br#"<System><Block BlockType="Unlisted" Name="X" SID="1"><PortCounts in="abc"/></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", invalid),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert!(!imp.model.root.blocks[0]
        .params
        .contains_key("__opaque_inputs"));
    assert_eq!(imp.report.warnings.len(), 1);
}

/// XML entities in a parameter value are decoded on import (#170).
#[test]
fn relational_operator_entities_are_decoded() {
    let root = br#"<System><Block BlockType="RelationalOperator" Name="R" SID="1"><P Name="Position">[10, 10, 40, 42]</P><P Name="Operator">&gt;</P></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert_eq!(
        imp.model.root.blocks[0]
            .params
            .get("Operator")
            .map(String::as_str),
        Some(">")
    );
}

// ---- #158: variables from PreLoadFcn / InitFcn scripts

fn slx_with_init(init: &str) -> Vec<u8> {
    let root = br#"<System>
  <Block BlockType="Constant" Name="Constant" SID="1"><P Name="Position">[20, 20, 50, 50]</P><P Name="Value">2</P></Block>
  <Block BlockType="Gain" Name="Gain" SID="2"><P Name="Position">[100, 20, 130, 50]</P><P Name="Gain">Kp</P></Block>
  <Block BlockType="Scope" Name="Scope" SID="3"><P Name="Position">[240, 20, 270, 52]</P></Block>
  <Line><P Name="Src">1#out:1</P><P Name="Dst">2#in:1</P></Line>
  <Line><P Name="Src">2#out:1</P><P Name="Dst">3#in:1</P></Line>
</System>"#;
    let bd = format!(
        r#"<ModelInformation><Model Name="m"><P Name="InitFcn">{init}</P></Model></ModelInformation>"#
    );
    make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/blockdiagram.xml", bd.as_bytes()),
        ("simulink/systems/system_root.xml", root),
    ])
}

#[test]
fn init_fcn_script_variables_are_imported() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("m.slx");
    std::fs::write(&p, slx_with_init("init_params;")).unwrap();
    std::fs::write(d.path().join("init_params.m"), "Kp = 3;\n").unwrap();
    let imp = read_slx(&p).unwrap();
    assert_eq!(
        imp.model.variables,
        std::collections::BTreeMap::from([("Kp".to_string(), "3".to_string())])
    );
    assert!(
        imp.report
            .info
            .contains(&"imported 1 variables from init_params.m (0 lines skipped)".to_string()),
        "{:?}",
        imp.report
    );
    // The Gain parameter `Kp` now validates against the imported variable.
    let d = sim_core::validate::validate_model(&imp.model);
    assert!(!sim_core::diag::has_errors(&d), "{d:?}");
}

#[test]
fn init_script_array_reads_are_evaluated_without_executing_index_assignment() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("m.slx");
    std::fs::write(&p, slx_with_init("init_params;")).unwrap();
    std::fs::write(
        d.path().join("init_params.m"),
        "Kp = z(2,1); z = [11 12;21 22]; z(1) = 100;\n",
    )
    .unwrap();
    let imp = read_slx(&p).unwrap();
    assert_eq!(imp.model.variables.len(), 2);
    let ws = sim_core::workspace::Workspace::from_definitions(&imp.model.variables).unwrap();
    assert_eq!(ws.get("Kp"), Some(&sim_core::expr::Value::Scalar(21.0)));
    assert_eq!(
        sim_core::expr::parse_value_in("z(1)", &ws),
        Ok(sim_core::expr::Value::Scalar(11.0))
    );
    let diagnostics = sim_core::validate::validate_model(&imp.model);
    assert!(!sim_core::diag::has_errors(&diagnostics), "{diagnostics:?}");
}

#[test]
fn init_callback_ignores_block_comments_without_affecting_control_flow() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("m.slx");
    std::fs::write(&p, slx_with_init("init_params;")).unwrap();
    std::fs::write(
        d.path().join("init_params.m"),
        "Kp = 3;\nif x > 0\n  %{\nend\nKp = 99;\n  %{\nKp = 88;\n  %}\n%}\nKp = 77;\nend\n%{ inline comment\nKi = 2;\n%{\nKp = 66;\n%}\n",
    )
    .unwrap();
    let imp = read_slx(&p).unwrap();
    assert_eq!(
        imp.model.variables,
        std::collections::BTreeMap::from([
            ("Kp".to_string(), "3".to_string()),
            ("Ki".to_string(), "2".to_string()),
        ])
    );
    assert!(!sim_core::diag::has_errors(
        &sim_core::validate::validate_model(&imp.model)
    ));
}

#[test]
fn init_callback_with_utf8_bom_and_crlf_ignores_initial_block_comment() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("m.slx");
    std::fs::write(&p, slx_with_init("init_params;")).unwrap();
    std::fs::write(
        d.path().join("init_params.m"),
        "\u{feff}%{\r\nHidden = 42;\r\n%}\r\nKp = 3;\r\n",
    )
    .unwrap();
    let imp = read_slx(&p).unwrap();
    assert_eq!(
        imp.model.variables,
        std::collections::BTreeMap::from([("Kp".to_string(), "3".to_string())])
    );
}

#[test]
fn callback_that_is_not_a_script_warns() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("m.slx");
    std::fs::write(&p, slx_with_init("disp('hi')")).unwrap();
    let imp = read_slx(&p).unwrap();
    assert!(imp
        .report
        .warnings
        .iter()
        .any(|w| w.contains("callback InitFcn is not a script name")));
}

#[test]
fn missing_script_warns_but_imports() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("m.slx");
    std::fs::write(&p, slx_with_init("run('params/setup')")).unwrap();
    let imp = read_slx(&p).unwrap();
    assert!(imp.model.variables.is_empty());
    assert!(
        imp.report.warnings.iter().any(|w| w
            == "InitFcn script 'params/setup.m' not found next to the model; variables may be undefined"),
        "{:?}",
        imp.report.warnings
    );
}

#[test]
fn callback_script_names() {
    assert_eq!(
        sim_slx::map::callback_script("init;").as_deref(),
        Some("init.m")
    );
    assert_eq!(
        sim_slx::map::callback_script(" Code_ABS ").as_deref(),
        Some("Code_ABS.m")
    );
    assert_eq!(
        sim_slx::map::callback_script("run('a/b.m')").as_deref(),
        Some("a/b.m")
    );
    assert_eq!(
        sim_slx::map::callback_script("run( 'x' );").as_deref(),
        Some("x.m")
    );
    assert_eq!(sim_slx::map::callback_script("disp('hi')"), None);
    assert_eq!(sim_slx::map::callback_script("a = 1;"), None);
}

// ---- #160: fixed-step solver settings

fn solver_slx(json: bool, solver: &str, step: &str) -> Vec<u8> {
    let root: &[u8] = br#"<System><Block BlockType="Constant" Name="C" SID="1"/></System>"#;
    if json {
        let cfg = format!(
            r#"{{"_properties":{{"Components":{{"_elements":[{{"_object_class":"Simulink.SolverCC","_properties":{{"SolverName":"{solver}","FixedStep":"{step}"}}}}]}}}}}}"#
        );
        make_zip(&[
            ("[Content_Types].xml", CT),
            ("simulink/systems/system_root.xml", root),
            ("simulink/configSet0.json", cfg.as_bytes()),
        ])
    } else {
        let cfg = format!(
            r#"<ConfigSet><Object ClassName="Simulink.SolverCC"><P Name="SolverName">{solver}</P><P Name="FixedStep">{step}</P></Object></ConfigSet>"#
        );
        make_zip(&[
            ("[Content_Types].xml", CT),
            ("simulink/systems/system_root.xml", root),
            ("simulink/configSet0.xml", cfg.as_bytes()),
        ])
    }
}

#[test]
fn fixed_step_solver_settings_are_imported() {
    use sim_core::model::SolverKind;
    for json in [false, true] {
        let imp = read_slx_bytes(&solver_slx(json, "ode4", "0.01"), "m").unwrap();
        assert_eq!(
            (imp.model.config.solver, imp.model.config.fixed_step),
            (SolverKind::Ode4, Some(0.01)),
            "json {json}"
        );
        assert!(imp.report.warnings.is_empty(), "{:?}", imp.report.warnings);

        let imp = read_slx_bytes(&solver_slx(json, "FixedStepAuto", "auto"), "m").unwrap();
        assert_eq!(
            (imp.model.config.solver, imp.model.config.fixed_step),
            (SolverKind::Ode3, None)
        );
        assert_eq!(
            imp.report
                .info
                .iter()
                .filter(|i| *i == "FixedStepAuto mapped to ode3")
                .count(),
            1
        );

        let imp = read_slx_bytes(&solver_slx(json, "ode8", "1e-3"), "m").unwrap();
        assert_eq!(
            (imp.model.config.solver, imp.model.config.fixed_step),
            (SolverKind::Ode5, Some(0.001))
        );
        assert_eq!(
            imp.report.warnings,
            vec!["solver 'ode8' is not supported; using ode5".to_string()]
        );

        let imp = read_slx_bytes(&solver_slx(json, "ode1", "Ts"), "m").unwrap();
        assert_eq!(imp.model.config.fixed_step, None);
        assert!(imp
            .report
            .warnings
            .contains(&"FixedStep 'Ts' is not a number; using auto".to_string()));
    }
}

#[test]
fn fixed_step_variable_is_evaluated_after_script_import() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("m.slx");
    let root: &[u8] = br#"<System><Block BlockType="Constant" Name="C" SID="1"/></System>"#;
    let cfg = br#"<ConfigSet><Object ClassName="Simulink.SolverCC"><P Name="SolverName">ode1</P><P Name="FixedStep">Ts</P></Object></ConfigSet>"#;
    let bd = br#"<ModelInformation><Model Name="m"><P Name="PreLoadFcn">setup</P></Model></ModelInformation>"#;
    std::fs::write(
        &p,
        make_zip(&[
            ("[Content_Types].xml", CT),
            ("simulink/blockdiagram.xml", bd),
            ("simulink/systems/system_root.xml", root),
            ("simulink/configSet0.xml", cfg),
        ]),
    )
    .unwrap();
    std::fs::write(d.path().join("setup.m"), "Ts = 0.02;").unwrap();
    let imp = read_slx(&p).unwrap();
    assert_eq!(imp.model.config.fixed_step, Some(0.02));
    assert!(imp.report.warnings.is_empty(), "{:?}", imp.report.warnings);
}

#[test]
fn changed_solver_settings_are_written_back() {
    use sim_core::model::SolverKind;
    let imp = read_slx_bytes(&solver_slx(false, "ode4", "0.01"), "m").unwrap();
    // Unchanged: the config part is byte-identical.
    let out = write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap();
    let before = imp
        .preserved
        .package
        .part("simulink/configSet0.xml")
        .unwrap();
    assert_eq!(
        read_package(&out)
            .unwrap()
            .part("simulink/configSet0.xml")
            .unwrap()
            .data,
        before.data
    );
    let mut m = imp.model.clone();
    m.config.solver = SolverKind::Ode2;
    m.config.fixed_step = Some(0.5);
    let out = write_slx_bytes(&m, Some(&imp.preserved)).unwrap();
    let back = read_slx_bytes(&out, "m").unwrap();
    assert_eq!(
        (back.model.config.solver, back.model.config.fixed_step),
        (SolverKind::Ode2, Some(0.5))
    );
    // New file without a preserved package.
    let out = write_slx_bytes(&m, None).unwrap();
    let back = read_slx_bytes(&out, "m").unwrap();
    assert_eq!(
        (back.model.config.solver, back.model.config.fixed_step),
        (SolverKind::Ode2, Some(0.5))
    );
}

/// #171: Ramp is written as a Reference to simulink/Sources/Ramp with InstanceData.
#[test]
fn ramp_is_a_library_reference() {
    let m = fx("pulse_ramp");
    let bytes = write_slx_bytes(&m, None).unwrap();
    let pkg = read_package(&bytes).unwrap();
    let xml = pkg
        .parts
        .iter()
        .find(|p| p.name.ends_with("system_root.xml"))
        .map(|p| String::from_utf8_lossy(&p.data).to_string())
        .unwrap();
    assert!(
        xml.contains("<P Name=\"SourceBlock\">simulink/Sources/Ramp</P>"),
        "{xml}"
    );
    assert!(xml.contains("BlockType=\"DiscretePulseGenerator\""));
    let back = read_slx_bytes(&bytes, "pulse_ramp").unwrap().model;
    let ramp = back.root.blocks.iter().find(|b| b.name == "Ramp").unwrap();
    assert_eq!(ramp.block_type, "Ramp");
    assert_eq!(ramp.params.get("slope").map(String::as_str), Some("2"));
}

const POINTS_ROOT: &str = r#"<System><Block BlockType="Constant" Name="C" SID="1"><P Name="Position">[10, 10, 40, 40]</P></Block><Block BlockType="Gain" Name="G" SID="2"><P Name="Position">[100, 40, 130, 70]</P></Block><Block BlockType="Scope" Name="S" SID="3"><P Name="Position">[100, 100, 130, 130]</P></Block><Line><P Name="Src">1#out:1</P><P Name="Points">LINE_POINTS</P><Branch><P Name="Points">[0, 30]</P><P Name="Dst">2#in:1</P></Branch><Branch><P Name="Points">[0, 90]</P><P Name="Dst">3#in:1</P></Branch></Line></System>"#;

fn points_zip(line_points: &str) -> Vec<u8> {
    let root = POINTS_ROOT.replace("LINE_POINTS", line_points);
    make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root.as_bytes()),
    ])
}

/// #176: relative Points become absolute bend points, and are written back.
#[test]
fn line_points_are_read_and_written() {
    use sim_core::geom::Point;
    use sim_core::model::TapPoint;
    let imp = read_slx_bytes(&points_zip("[20, 0]"), "m").unwrap();
    let line = &imp.model.root.lines[0];
    assert_eq!(line.points, vec![Point::new(60.0, 25.0)]);
    assert_eq!(line.dst, None);
    let tap = TapPoint { segment: 0, t: 1.0 };
    assert_eq!(line.branches[0].points, vec![Point::new(60.0, 55.0)]);
    assert_eq!(line.branches[0].tap, tap);
    assert_eq!(line.branches[1].points, vec![Point::new(60.0, 115.0)]);
    assert_eq!(line.branches[1].tap, tap);
    let out = write_slx_bytes(&imp.model, None).unwrap();
    assert_eq!(read_slx_bytes(&out, "m").unwrap().model, imp.model);
    let xml = read_package(&out)
        .unwrap()
        .parts
        .iter()
        .find(|p| p.name.ends_with("system_root.xml"))
        .map(|p| String::from_utf8_lossy(&p.data).to_string())
        .unwrap();
    for p in ["[20, 0]", "[0, 30]", "[0, 90]"] {
        assert!(
            xml.contains(&format!("<P Name=\"Points\">{p}</P>")),
            "{p}: {xml}"
        );
    }
}

/// #176: malformed Points are dropped with one warning; the file still opens.
#[test]
fn malformed_line_points_are_routed_automatically() {
    let imp = read_slx_bytes(&points_zip("[1, 2, 3]"), "m").unwrap();
    assert!(imp.model.root.lines[0].points.is_empty());
    let warnings: Vec<_> = imp
        .report
        .warnings
        .iter()
        .filter(|w| w.contains("Points"))
        .collect();
    assert_eq!(warnings.len(), 1, "{:?}", imp.report.warnings);
}

/// #177: a model that was not imported is written as a full XML package.
#[test]
fn new_packages_have_the_observed_parts_and_roundtrip() {
    for name in ["step_gain_scope", "subsystem_gain", "pi_loop"] {
        let mut m = fx(name);
        m.config.max_step = Some(0.25);
        let out = write_slx_bytes(&m, None).unwrap();
        let pkg = read_package(&out).unwrap();
        let names: Vec<&str> = pkg.parts.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            &names[..7],
            &[
                "[Content_Types].xml",
                "_rels/.rels",
                "metadata/coreProperties.xml",
                "simulink/blockdiagram.xml",
                "simulink/configSetInfo.xml",
                "simulink/configSet0.xml",
                "simulink/systems/system_root.xml",
            ],
            "{name}"
        );
        if name == "subsystem_gain" {
            assert_eq!(names[7], "simulink/systems/system_2.xml");
        }
        let core = String::from_utf8_lossy(&pkg.part("metadata/coreProperties.xml").unwrap().data)
            .to_string();
        assert!(core.contains("<cp:category>model</cp:category>"));
        assert!(!core.contains("cp:version"));
        let back = read_slx_bytes(&out, &m.name).unwrap();
        assert!(back.report.unsupported_blocks.is_empty(), "{name}");
        // Line ids are internal counters and are renumbered on import.
        assert_eq!(connections(&back.model), connections(&m), "{name}");
        let strip = |s: &sim_core::model::System| {
            s.blocks
                .iter()
                .map(|b| {
                    (
                        b.sid,
                        b.block_type.clone(),
                        b.name.clone(),
                        b.params.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(strip(&back.model.root), strip(&m.root), "{name}");
        // SLX has no output step; the reader derives one from the stop time.
        let mut config = back.model.config.clone();
        config.output_step = m.config.output_step;
        assert_eq!(config, m.config, "{name}");
    }
}

/// #177: an empty model is still a valid package.
#[test]
fn empty_model_writes_a_valid_package() {
    let m = sim_core::model::Model::new("empty");
    let out = write_slx_bytes(&m, None).unwrap();
    let back = read_slx_bytes(&out, "empty").unwrap();
    assert!(back.model.root.blocks.is_empty());
    let pkg = read_package(&out).unwrap();
    let root = String::from_utf8_lossy(&pkg.part("simulink/systems/system_root.xml").unwrap().data)
        .to_string();
    assert!(
        root.contains("<P Name=\"SIDHighWatermark\">0</P>"),
        "{root}"
    );
}

/// #178: what export keeps unchanged is listed as Preserved, separately from Dropped.
#[test]
fn import_report_lists_preserved_items() {
    let root = br#"<System><Block BlockType="Unlisted" Name="U" SID="1"><PortCounts in="1" out="1"/></Block><Block BlockType="SubSystem" Name="Masked" SID="2"><Mask><Type>custom</Type></Mask><System/></Block><Block BlockType="Gain" Name="G" SID="3"/><Line><P Name="Src">3#out:1</P><P Name="Dst">1#lconn:1</P></Line><Line><P Name="Src">3#rconn:1</P><P Name="Dst">1#lconn:2</P></Line></System>"#;
    let with_stateflow = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
        ("simulink/stateflow/machine.xml", b"<machine/>"),
    ]);
    let imp = read_slx_bytes(&with_stateflow, "m").unwrap();
    assert_eq!(imp.report.preserved.len(), 4, "{:?}", imp.report.preserved);
    assert!(imp.report.preserved[0].contains("U: block kept as-is (BlockType Unlisted)"));
    assert!(imp
        .report
        .preserved
        .iter()
        .any(|p| p == "m/Masked: mask kept as-is"));
    assert!(imp
        .report
        .preserved
        .iter()
        .any(|p| p == "Stateflow charts are kept as-is (1 parts)"));
    assert!(imp
        .report
        .preserved
        .iter()
        .any(|p| p.contains("2 physical connections")));
    assert!(imp.report.dropped.is_empty(), "{:?}", imp.report.dropped);
    let lines = imp.report.lines();
    let at = |prefix: &str| lines.iter().position(|l| l.starts_with(prefix));
    assert!(at("[Unsupported]") < at("[Preserved]"));

    let without = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let imp = read_slx_bytes(&without, "m").unwrap();
    assert!(!imp.report.preserved.iter().any(|p| p.contains("Stateflow")));
}

#[test]
fn commented_blocks_keep_their_state() {
    let root = br#"<System><Block BlockType="Gain" Name="G" SID="1"><P Name="Gain">2</P><P Name="Commented">on</P></Block><Block BlockType="Unlisted" Name="U" SID="2"><PortCounts in="1" out="1"/><P Name="Commented">through</P></Block><Block BlockType="Gain" Name="K" SID="3"><P Name="Commented">off</P></Block></System>"#;
    let zip = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let imp = read_slx_bytes(&zip, "m").unwrap();
    let get = |name: &str| {
        imp.model
            .root
            .blocks
            .iter()
            .find(|b| b.name == name)
            .unwrap()
            .params
            .get("Commented")
            .cloned()
    };
    assert_eq!(get("G").as_deref(), Some("on"));
    assert_eq!(get("U").as_deref(), Some("through"));
    assert_eq!(get("K"), None);
    let back = read_slx_bytes(&write_slx_bytes(&imp.model, None).unwrap(), "m").unwrap();
    assert_eq!(
        back.model.root.blocks[0]
            .params
            .get("Commented")
            .map(String::as_str),
        Some("on")
    );
    // Un-commenting an imported block writes Commented=off into the original XML.
    let mut m = imp.model.clone();
    m.root.blocks[0].params.remove("Commented");
    let patched = write_slx_bytes(&m, Some(&imp.preserved)).unwrap();
    let back = read_slx_bytes(&patched, "m").unwrap();
    assert_eq!(back.model.root.blocks[0].params.get("Commented"), None);
}

fn part_xml(bytes: &[u8], name: &str) -> String {
    let pkg = read_package(bytes).unwrap();
    let part = pkg
        .part(name)
        .unwrap_or_else(|| panic!("missing part {name}"));
    String::from_utf8_lossy(&part.data).into_owned()
}

fn block_name(model: &sim_core::model::Model, sid: u32) -> Option<&str> {
    model
        .root
        .blocks
        .iter()
        .find(|b| b.sid.0 == sid)
        .map(|b| b.name.as_str())
}

/// #257: multiline and tab block names are decoded, diagnosed by SID, and kept raw
/// on an unchanged export. The three synthetic Gain blocks are distinct names, not
/// aliases produced by whitespace normalization.
#[test]
fn multiline_and_tab_block_names_keep_raw_spelling_on_roundtrip() {
    let root = r#"<System>
  <Block BlockType="Gain" Name="A&#10;B" SID="1"><P Name="Gain">1</P></Block>
  <Block BlockType="Gain" Name="A B" SID="2"><P Name="Gain">1</P></Block>
  <Block BlockType="Gain" Name="AB" SID="3"><P Name="Gain">1</P></Block>
  <Block BlockType="Gain" Name="A&#9;B" SID="4"><P Name="Gain">1</P></Block>
  <Block BlockType="Gain" Name="Plain" SID="5"><P Name="Gain">1</P></Block>
</System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root.as_bytes()),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert_eq!(block_name(&imp.model, 1), Some("A\nB"));
    assert_eq!(block_name(&imp.model, 2), Some("A B"));
    assert_eq!(block_name(&imp.model, 3), Some("AB"));
    assert_eq!(block_name(&imp.model, 4), Some("A\tB"));
    assert_eq!(block_name(&imp.model, 5), Some("Plain"));

    let diagnostics = sim_core::validate::validate_model(&imp.model);
    let invalid: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "E_INVALID_NAME")
        .collect();
    assert_eq!(invalid.len(), 1, "{diagnostics:?}");
    assert_eq!(invalid[0].location.block.map(|b| b.0), Some(4));
    assert_eq!(
        invalid[0].message,
        "name must not contain control characters"
    );
    assert_eq!(invalid[0].location.path, sim_core::path::SystemPath::root());
    assert!(!diagnostics
        .iter()
        .any(|d| d.code == "E_DUPLICATE_BLOCK_NAME"));

    // No edits: every original part is byte-identical, including the raw entities.
    let original = write_package(&imp.preserved.package).unwrap();
    assert_eq!(
        write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap(),
        original
    );
    let raw = part_xml(&original, "simulink/systems/system_root.xml");
    assert!(raw.contains("Name=\"A&#10;B\""), "{raw}");
    assert!(raw.contains("Name=\"A&#9;B\""), "{raw}");
    assert!(raw.contains("Name=\"A B\""), "{raw}");
    assert!(raw.contains("Name=\"AB\""), "{raw}");
    let reread = read_slx_bytes(&original, "m").unwrap();
    assert_eq!(block_name(&reread.model, 1), Some("A\nB"));
    assert_eq!(block_name(&reread.model, 4), Some("A\tB"));

    // A new export re-encodes LF/TAB as character references and keeps the names.
    let exported = write_slx_bytes(&imp.model, None).unwrap();
    let exported_xml = part_xml(&exported, "simulink/systems/system_root.xml");
    assert!(exported_xml.contains("Name=\"A&#10;B\""), "{exported_xml}");
    assert!(exported_xml.contains("Name=\"A&#9;B\""), "{exported_xml}");
    let from_export = read_slx_bytes(&exported, "m").unwrap();
    assert_eq!(block_name(&from_export.model, 1), Some("A\nB"));
    assert_eq!(block_name(&from_export.model, 4), Some("A\tB"));
}

/// #257: numeric references that decode to the same internal name still have
/// distinct SIDs and separate diagnostics; whitespace-normalized names do not collide.
#[test]
fn duplicate_decoded_names_keep_distinct_sids_and_locations() {
    let root = r#"<System>
  <Block BlockType="Gain" Name="Same&#10;Name" SID="10"><P Name="Gain">1</P></Block>
  <Block BlockType="Gain" Name="Same&#x0a;Name" SID="11"><P Name="Gain">1</P></Block>
  <Block BlockType="Gain" Name="Same Name" SID="12"><P Name="Gain">1</P></Block>
</System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root.as_bytes()),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert_eq!(block_name(&imp.model, 10), Some("Same\nName"));
    assert_eq!(block_name(&imp.model, 11), Some("Same\nName"));
    assert_eq!(block_name(&imp.model, 12), Some("Same Name"));

    let diagnostics = sim_core::validate::validate_model(&imp.model);
    assert!(!diagnostics.iter().any(|d| d.code == "E_INVALID_NAME"));
    let duplicate: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "E_DUPLICATE_BLOCK_NAME")
        .collect();
    assert_eq!(duplicate.len(), 1, "{diagnostics:?}");
    assert_eq!(duplicate[0].location.block.map(|b| b.0), Some(11));

    let original = write_package(&imp.preserved.package).unwrap();
    assert_eq!(
        write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap(),
        original
    );
    let raw = part_xml(&original, "simulink/systems/system_root.xml");
    assert!(raw.contains("Name=\"Same&#10;Name\""), "{raw}");
    assert!(raw.contains("Name=\"Same&#x0a;Name\""), "{raw}");
    let reread = read_slx_bytes(&original, "m").unwrap();
    assert_eq!(block_name(&reread.model, 10), Some("Same\nName"));
    assert_eq!(block_name(&reread.model, 11), Some("Same\nName"));
}

/// #257: a nested subsystem keeps the child path and raw name bytes.
#[test]
fn nested_multiline_block_name_reports_child_path_and_preserves_bytes() {
    let root = r#"<System><Block BlockType="SubSystem" Name="Outer" SID="1"><System Ref="system_1"/></Block></System>"#;
    let child = r#"<System><Block BlockType="Inport" Name="In1" SID="1::1"/><Block BlockType="Gain" Name="Nested&#10;Gain" SID="1::2"><P Name="Gain">3</P></Block><Block BlockType="Outport" Name="Out1" SID="1::3"/><Line><P Name="Src">1::1#out:1</P><P Name="Dst">1::2#in:1</P></Line><Line><P Name="Src">1::2#out:1</P><P Name="Dst">1::3#in:1</P></Line></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root.as_bytes()),
        ("simulink/systems/system_1.xml", child.as_bytes()),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    let nested_sid = imp.model.root.blocks[0]
        .system
        .as_ref()
        .unwrap()
        .blocks
        .iter()
        .find(|b| b.name == "Nested\nGain")
        .unwrap()
        .sid;
    let diagnostics = sim_core::validate::validate_model(&imp.model);
    assert!(!diagnostics.iter().any(|d| d.code == "E_INVALID_NAME"));
    // The same child path/SID still identifies a genuinely disallowed name.
    let child_path = sim_core::path::SystemPath::root().child(sim_core::ids::BlockId(1));
    let mut invalid_model = imp.model.clone();
    invalid_model
        .system_mut(&child_path)
        .unwrap()
        .block_mut(nested_sid)
        .unwrap()
        .name = "Nested\tGain".into();
    let diagnostics = sim_core::validate::validate_model(&invalid_model);
    let invalid: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "E_INVALID_NAME")
        .collect();
    assert_eq!(invalid.len(), 1, "{diagnostics:?}");
    assert_eq!(invalid[0].location.block, Some(nested_sid));
    assert_eq!(invalid[0].location.path, child_path);
    assert_eq!(
        invalid[0].message,
        "name must not contain control characters"
    );

    let original = write_package(&imp.preserved.package).unwrap();
    assert_eq!(
        write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap(),
        original
    );
    let raw = part_xml(&original, "simulink/systems/system_1.xml");
    assert!(raw.contains("Name=\"Nested&#10;Gain\""), "{raw}");
    let reread = read_slx_bytes(&original, "m").unwrap();
    assert_eq!(
        reread.model.root.blocks[0]
            .system
            .as_ref()
            .unwrap()
            .blocks
            .iter()
            .find(|b| b.sid == nested_sid)
            .map(|b| b.name.as_str()),
        Some("Nested\nGain")
    );
}

/// #257: legacy blockdiagram.xml keeps both its model name and block name raw;
/// the model name used by the importer is the file name argument, while new export
/// encodes model names as attribute values.
#[test]
fn legacy_blockdiagram_multiline_block_and_model_name_roundtrip() {
    let bd = r#"<ModelInformation><Model Name="Old&#10;Model"><System><Block BlockType="Gain" Name="Legacy&#10;Gain" SID="1"><P Name="Gain">2</P></Block></System></Model></ModelInformation>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/blockdiagram.xml", bd.as_bytes()),
    ]);
    let imp = read_slx_bytes(&z, "legacy").unwrap();
    assert_eq!(imp.model.name, "legacy");
    assert_eq!(block_name(&imp.model, 1), Some("Legacy\nGain"));
    let diagnostics = sim_core::validate::validate_model(&imp.model);
    assert!(!diagnostics.iter().any(|d| d.code == "E_INVALID_NAME"));

    let original = write_package(&imp.preserved.package).unwrap();
    assert_eq!(
        write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap(),
        original
    );
    let raw = part_xml(&original, "simulink/blockdiagram.xml");
    assert!(raw.contains("Name=\"Old&#10;Model\""), "{raw}");
    assert!(raw.contains("Name=\"Legacy&#10;Gain\""), "{raw}");

    let mut renamed = imp.model.clone();
    renamed.name = "New\nModel".into();
    let exported = write_slx_bytes(&renamed, None).unwrap();
    let bd_xml = part_xml(&exported, "simulink/blockdiagram.xml");
    assert!(bd_xml.contains("Name=\"New&#10;Model\""), "{bd_xml}");
    let root_xml = part_xml(&exported, "simulink/systems/system_root.xml");
    assert!(root_xml.contains("Name=\"Legacy&#10;Gain\""), "{root_xml}");
    let reread = read_slx_bytes(&exported, &renamed.name).unwrap();
    assert_eq!(reread.model.name, renamed.name);
    assert_eq!(block_name(&reread.model, 1), Some("Legacy\nGain"));
}

/// #257: signal line names are text nodes, reported at the line location, and kept
/// on an unchanged export.
#[test]
fn signal_line_control_chars_are_reported_and_preserved() {
    let root = r#"<System>
  <Block BlockType="Constant" Name="C" SID="1"><P Name="Value">2</P></Block>
  <Block BlockType="Gain" Name="G" SID="2"><P Name="Gain">3</P></Block>
  <Block BlockType="Scope" Name="Scope" SID="3"/>
  <Line><P Name="Name">Signal&#10;Name</P><P Name="Src">1#out:1</P><P Name="Dst">2#in:1</P></Line>
  <Line><P Name="Src">2#out:1</P><P Name="Dst">3#in:1</P></Line>
</System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root.as_bytes()),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert_eq!(imp.model.root.lines[0].name, "Signal\nName");
    assert_eq!(imp.model.root.lines[1].name, "");
    let diagnostics = sim_core::validate::validate_model(&imp.model);
    let invalid: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "E_INVALID_NAME")
        .collect();
    assert_eq!(invalid.len(), 1, "{diagnostics:?}");
    assert_eq!(invalid[0].location.line, Some(sim_core::ids::LineId(1)));
    assert_eq!(invalid[0].location.path, sim_core::path::SystemPath::root());
    assert_eq!(
        invalid[0].message,
        "name must not contain control characters"
    );

    let original = write_package(&imp.preserved.package).unwrap();
    assert_eq!(
        write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap(),
        original
    );
    let raw = part_xml(&original, "simulink/systems/system_root.xml");
    assert!(
        raw.contains("<P Name=\"Name\">Signal&#10;Name</P>"),
        "{raw}"
    );
    let reread = read_slx_bytes(&original, "m").unwrap();
    assert_eq!(reread.model.root.lines[0].name, "Signal\nName");

    let exported = write_slx_bytes(&imp.model, None).unwrap();
    let exported_xml = part_xml(&exported, "simulink/systems/system_root.xml");
    assert!(exported_xml.contains("Signal\nName"), "{exported_xml}");
    let from_export = read_slx_bytes(&exported, "m").unwrap();
    assert_eq!(from_export.model.root.lines[0].name, "Signal\nName");
}

/// #257: empty/missing block names are separate from control characters, including
/// CR and the Unicode line separator rejected by validation.
#[test]
fn empty_and_other_control_names_are_diagnosed_separately() {
    let root = r#"<System>
  <Block BlockType="Gain" SID="1"><P Name="Gain">1</P></Block>
  <Block BlockType="Gain" Name="" SID="2"><P Name="Gain">1</P></Block>
  <Block BlockType="Gain" Name="A&#13;B" SID="3"><P Name="Gain">1</P></Block>
  <Block BlockType="Gain" Name="A&#x2028;B" SID="4"><P Name="Gain">1</P></Block>
  <Block BlockType="Gain" Name="A B" SID="5"><P Name="Gain">1</P></Block>
</System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root.as_bytes()),
    ]);
    let imp = read_slx_bytes(&z, "m").unwrap();
    assert_eq!(block_name(&imp.model, 1), Some(""));
    assert_eq!(block_name(&imp.model, 2), Some(""));
    assert_eq!(block_name(&imp.model, 3), Some("A\rB"));
    assert_eq!(block_name(&imp.model, 4), Some("A\u{2028}B"));
    assert_eq!(block_name(&imp.model, 5), Some("A B"));
    assert_eq!(
        imp.report
            .warnings
            .iter()
            .filter(|w| w.ends_with("block has no Name"))
            .count(),
        2,
        "{:?}",
        imp.report.warnings
    );

    let diagnostics = sim_core::validate::validate_model(&imp.model);
    let mut empty: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "E_INVALID_NAME" && d.message == "name must not be empty")
        .map(|d| d.location.block.map(|b| b.0).unwrap())
        .collect();
    empty.sort_unstable();
    assert_eq!(empty, vec![1, 2], "{diagnostics:?}");
    let mut controls: Vec<_> = diagnostics
        .iter()
        .filter(|d| {
            d.code == "E_INVALID_NAME" && d.message == "name must not contain control characters"
        })
        .map(|d| d.location.block.map(|b| b.0).unwrap())
        .collect();
    controls.sort_unstable();
    assert_eq!(controls, vec![3, 4], "{diagnostics:?}");
    assert!(diagnostics.iter().any(|d| {
        d.code == "E_DUPLICATE_BLOCK_NAME" && d.location.block == Some(sim_core::ids::BlockId(2))
    }));

    let original = write_package(&imp.preserved.package).unwrap();
    assert_eq!(
        write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap(),
        original
    );
    let raw = part_xml(&original, "simulink/systems/system_root.xml");
    assert!(raw.contains("Name=\"A&#13;B\""), "{raw}");
    assert!(raw.contains("Name=\"A&#x2028;B\""), "{raw}");
    let reread = read_slx_bytes(&original, "m").unwrap();
    assert_eq!(block_name(&reread.model, 1), Some(""));
    assert_eq!(block_name(&reread.model, 3), Some("A\rB"));
    assert_eq!(block_name(&reread.model, 4), Some("A\u{2028}B"));
}

#[test]
fn cyclic_system_references_are_rejected_without_crashing() {
    // Keep a potentially stack-overflowing import isolated from the suite.
    if std::env::var_os("SIMPYLINK_SLX_CYCLE_CHILD").is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "cyclic_system_references_are_rejected_without_crashing",
                "--nocapture",
            ])
            .env("SIMPYLINK_SLX_CYCLE_CHILD", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "cycle child failed: {:?}\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let root = br#"<System><Block BlockType="SubSystem" Name="A" SID="1"><System Ref="system_1"/></Block></System>"#;
    let cycle = br#"<System><Block BlockType="SubSystem" Name="B" SID="2"><System Ref="system_1"/></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
        ("simulink/systems/system_1.xml", cycle),
    ]);
    let result = read_slx_bytes(&z, "cycle");
    assert!(
        matches!(result, Err(SlxError::Unsupported(ref message)) if message.contains("cyclic") && message.contains("system_1.xml")),
        "{result:?}"
    );
}

fn reference_package(systems: &[(&str, &str)]) -> Vec<u8> {
    let names: Vec<_> = systems
        .iter()
        .map(|(name, _)| format!("simulink/systems/{name}.xml"))
        .collect();
    let mut entries = vec![("[Content_Types].xml", CT)];
    entries.extend(
        names
            .iter()
            .zip(systems)
            .map(|(name, (_, xml))| (name.as_str(), xml.as_bytes())),
    );
    make_zip(&entries)
}

#[test]
fn indirect_root_and_mutual_reference_cycles_report_the_path() {
    let root = r#"<System><Block BlockType="SubSystem" Name="A" SID="1"><System Ref="system_a"/></Block></System>"#;
    let a = r#"<System><Block BlockType="SubSystem" Name="B" SID="2"><System Ref="system_b"/></Block></System>"#;
    for (target, path) in [
        ("system_root", "system_root.xml"),
        ("system_a", "system_a.xml"),
    ] {
        let b = format!(
            r#"<System><Block BlockType="SubSystem" Name="C" SID="3"><System Ref="{target}"/></Block></System>"#
        );
        let z = reference_package(&[("system_root", root), ("system_a", a), ("system_b", &b)]);
        let Err(SlxError::Unsupported(message)) = read_slx_bytes(&z, "cycle") else {
            panic!("expected cycle diagnostic");
        };
        assert!(message.contains("cyclic system reference"), "{message}");
        assert!(
            message.contains("system_a.xml -> simulink/systems/system_b.xml"),
            "{message}"
        );
        assert!(message.ends_with(path), "{message}");
    }
}

#[test]
fn shared_reference_is_not_a_cycle_and_missing_reference_keeps_warning() {
    let root = r#"<System><Block BlockType="SubSystem" Name="A" SID="1"><System Ref="system_a"/></Block><Block BlockType="SubSystem" Name="B" SID="2"><System Ref="system_a"/></Block><Block BlockType="SubSystem" Name="M" SID="3"><System Ref="system_missing"/></Block></System>"#;
    let z = reference_package(&[("system_root", root), ("system_a", "<System/>")]);
    let imp = read_slx_bytes(&z, "shared").unwrap();
    assert_eq!(imp.model.root.blocks.len(), 3);
    assert!(imp.model.root.blocks.iter().all(|b| b.system.is_some()));
    assert!(imp
        .report
        .warnings
        .iter()
        .any(|w| w.contains("system_missing.xml not found")));
    assert_eq!(
        write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap(),
        write_package(&imp.preserved.package).unwrap()
    );
}

fn chain_package(depth: usize, multiply: bool) -> Vec<u8> {
    let mut systems = Vec::new();
    for k in 0..depth {
        let name = if k == 0 {
            "system_root".to_owned()
        } else {
            format!("system_{k}")
        };
        let xml = if k + 1 == depth {
            "<System/>".to_owned()
        } else {
            let item = |n| {
                format!(
                    r#"<Block BlockType="SubSystem" Name="S{n}" SID="{n}"><System Ref="system_{}"/></Block>"#,
                    k + 1
                )
            };
            format!(
                "<System>{}{}</System>",
                item(k * 2 + 1),
                if multiply {
                    item(k * 2 + 2)
                } else {
                    String::new()
                }
            )
        };
        systems.push((name, xml));
    }
    let refs: Vec<_> = systems
        .iter()
        .map(|(n, x)| (n.as_str(), x.as_str()))
        .collect();
    reference_package(&refs)
}

#[test]
fn bounded_subsystem_depth_and_shared_expansion_are_checked_before_mapping() {
    if std::env::var_os("SIMPYLINK_SLX_DEPTH_CHILD").is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "bounded_subsystem_depth_and_shared_expansion_are_checked_before_mapping",
                "--nocapture",
            ])
            .env("SIMPYLINK_SLX_DEPTH_CHILD", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "depth child failed: {:?}\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    // Depth at the documented bound is valid; one greater is rejected before
    // mapping. A small package whose two references at each level share a
    // child would otherwise grow exponentially into the in-memory tree.
    assert!(read_slx_bytes(&chain_package(64, false), "depth").is_ok());
    let result = read_slx_bytes(&chain_package(65, false), "depth");
    assert!(
        matches!(result, Err(SlxError::Unsupported(ref m)) if m.contains("depth limit 64")),
        "{result:?}"
    );
    let result = read_slx_bytes(&chain_package(18, true), "expanded");
    assert!(
        matches!(result, Err(SlxError::Unsupported(ref m)) if m.contains("expanded system hierarchy")),
        "{result:?}"
    );
}

#[test]
fn legacy_inline_system_part_cycle_is_rejected() {
    let root = br#"<ModelInformation><Model Name="M"><System><Block BlockType="SubSystem" Name="Inline" SID="1"><System><Block BlockType="SubSystem" Name="Ref" SID="2"><System Ref="system_a"/></Block></System></Block></System></Model></ModelInformation>"#;
    let a = br#"<System><Block BlockType="SubSystem" Name="A" SID="3"><System Ref="system_a"/></Block></System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/blockdiagram.xml", root),
        ("simulink/systems/system_a.xml", a),
    ]);
    let Err(SlxError::Unsupported(message)) = read_slx_bytes(&z, "cycle") else {
        panic!("expected cycle diagnostic");
    };
    assert!(message.contains("block SID 3"), "{message}");
    assert!(message.contains("simulink/blockdiagram.xml -> simulink/systems/system_a.xml -> simulink/systems/system_a.xml"), "{message}");
}

#[test]
fn sqrt_retains_explicit_numeric_options_in_new_and_preserved_exports() {
    let root = br#"<System>
<Block BlockType="Sqrt" Name="Sqrt" SID="1">
<P Name="Position">[10,20,40,50]</P>
<P Name="Operator">rSqrt</P>
<P Name="OutputSignalType">complex</P>
<P Name="SampleTime">0.25</P>
<P Name="RSqrtAlgorithmType">Newton-Raphson</P>
<P Name="Iterations">7</P>
<P Name="OutDataTypeStr">single</P>
</Block>
</System>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    let imp = read_slx_bytes(&z, "sqrt_options").unwrap();
    let parameters = &imp.model.root.blocks[0].params;
    for (key, value) in [
        ("Operator", "rSqrt"),
        ("OutputSignalType", "complex"),
        ("SampleTime", "0.25"),
        ("RSqrtAlgorithmType", "Newton-Raphson"),
        ("Iterations", "7"),
        ("OutDataTypeStr", "single"),
    ] {
        assert_eq!(
            parameters.get(key).map(String::as_str),
            Some(value),
            "{key}"
        );
    }
    for preserved in [Some(&imp.preserved), None] {
        let bytes = write_slx_bytes(&imp.model, preserved).unwrap();
        let reread = read_slx_bytes(&bytes, "sqrt_options").unwrap();
        assert_eq!(&reread.model.root.blocks[0].params, parameters);
    }
}

#[test]
fn assertion_slx_refuses_nonlocal_or_ambiguous_global_control() {
    let root=br#"<System><Block BlockType="Assertion" Name="Assert" SID="2"><P Name="Position">[10,20,40,50]</P><P Name="enabled">off</P><P Name="stopWhenAssertionFail">off</P><P Name="SampleTime">[0.5 0.25]</P></Block></System>"#;
    for mode in ["UseLocalSettings", "EnableAll", "DisableAll", "Unknown"] {
        let xml =
            format!("<ConfigSet><Object><P Name=\"AssertControl\">{mode}</P></Object></ConfigSet>");
        let json=format!("{{\"_object_class\":\"Simulink.ConfigSet\",\"_properties\":{{\"Components\":{{\"_elements\":[{{\"_object_class\":\"Simulink.DebuggingCC\",\"_properties\":{{\"AssertControl\":\"{mode}\"}}}}]}}}}}}");
        for (path, config) in [
            ("simulink/configSet0.xml", xml.as_bytes()),
            ("simulink/configSet0.json", json.as_bytes()),
        ] {
            let z = make_zip(&[
                ("[Content_Types].xml", CT),
                ("simulink/systems/system_root.xml", root),
                (path, config),
            ]);
            let imported = read_slx_bytes(&z, "assertion");
            if mode == "UseLocalSettings" {
                let imported = imported.unwrap();
                assert!(imported.report.unsupported_blocks.is_empty());
                let a = &imported.model.root.blocks[0];
                assert_eq!(a.params["enabled"], "off");
                assert_eq!(a.params["stopWhenAssertionFail"], "off");
                assert_eq!(a.params["SampleTime"], "[0.5 0.25]");
                assert_eq!(a.params["AssertionFailFcn"], "");
                for preserved in [Some(&imported.preserved), None] {
                    let saved = write_slx_bytes(&imported.model, preserved).unwrap();
                    let reopened = read_slx_bytes(&saved, "assertion").unwrap();
                    assert_eq!(reopened.model.root.blocks[0].params, a.params);
                }
            } else {
                assert!(
                    matches!(imported, Err(SlxError::Unsupported(msg)) if msg.contains("AssertControl")),
                    "{mode} {path}"
                );
            }
        }
    }
    let local = b"<ConfigSet><P Name=\"AssertControl\">UseLocalSettings</P></ConfigSet>";
    let other = b"<ConfigSet><P Name=\"AssertControl\">DisableAll</P></ConfigSet>";
    let info=br#"<ConfigSetInfo><ConfigSet Active="true" PartName="/simulink/custom-active.xml"/></ConfigSetInfo>"#;
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
        ("simulink/configSet0.xml", local),
        ("simulink/configSetInfo.xml", info),
        ("simulink/custom-active.xml", other),
    ]);
    assert!(
        matches!(read_slx_bytes(&z,"assertion"),Err(SlxError::Unsupported(msg)) if msg.contains("AssertControl"))
    );
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
        ("simulink/configSet0.xml", local),
        ("simulink/configSetInfo.xml", info),
    ]);
    assert!(
        matches!(read_slx_bytes(&z,"assertion"),Err(SlxError::Unsupported(msg)) if msg.contains("AssertControl"))
    );
    // Missing control is the documented local default.
    let z = make_zip(&[
        ("[Content_Types].xml", CT),
        ("simulink/systems/system_root.xml", root),
    ]);
    assert!(read_slx_bytes(&z, "assertion").is_ok());
}

#[test]
fn assertion_slx_refuses_external_config_references_and_duplicate_json_keys() {
    let root=br#"<System><Block BlockType="Assertion" Name="Assert" SID="2"><P Name="Position">[10,20,40,50]</P></Block></System>"#;
    for (name, config) in [
        ("simulink/configSet0.xml",br#"<ConfigSet><Object ClassName="Simulink.ConfigSetRef"><P Name="SourceName">OtherConfig</P></Object></ConfigSet>"#.as_slice()),
        ("simulink/configSet0.json",br#"{"_object_class":"Simulink.ConfigSetRef","_properties":{"SourceName":"OtherConfig"}}"#.as_slice()),
        ("simulink/configSet0.json",br#"{"_object_class":"Simulink.ConfigSet","_properties":{"Components":{"_elements":[{"_object_class":"Simulink.DebuggingCC","_properties":{"AssertControl":"DisableAll","AssertControl":"UseLocalSettings"}}]}}}"#.as_slice()),
        ("simulink/configSet0.json",br#"{"_object_class":"Simulink.ConfigSet","_properties":{"Components":{"_elements":[{"_object_class":"Simulink.DebuggingCC","_properties":{"AssertControl":"DisableAll","Assert\u0043ontrol":"UseLocalSettings"}}]}}}"#.as_slice()),
        ("simulink/configSetInfo.xml",br#"<ConfigSetInfo/>"#.as_slice()),
        ("simulink/configSetInfo.xml",br#"<Unexpected/>"#.as_slice()),
        ("simulink/configSetInfo.json",br#"{"ConfigSetInfo":[]}"#.as_slice()),
        ("simulink/configSetInfo.json",br#"{}"#.as_slice()),
        ("simulink/configSetInfo.xml",br#"<ConfigSetInfo><ConfigSet Active="false" PartName="/simulink/configSet0.xml"/></ConfigSetInfo>"#.as_slice()),
        ("simulink/configSetInfo.json",br#"{"ConfigSetInfo":[{"Active":false,"PartName":"/simulink/configSet0.xml"}]}"#.as_slice()),
        ("simulink/configSet0.xml",br#"<ConfigSet><P Name="AssertControl">UseLocalSettings</P></ConfigSet><ConfigSet><P Name="AssertControl">DisableAll</P></ConfigSet>"#.as_slice()),
        ("simulink/configSet0.xml",br#"<Unexpected/>"#.as_slice()),
        ("simulink/configSet0.xml",br#"<ConfigSet/>"#.as_slice()),
        ("simulink/configSet0.json",br#"{}"#.as_slice()),
        ("simulink/configSet0.json",br#"{"_object_class":"Simulink.ConfigSet","_properties":{}}"#.as_slice()),
        ("simulink/configSet0.json",br#"{"_object_class":"Simulink.ConfigSet","_properties":{"Components":{"_elements":[null]}}}"#.as_slice()),
        ("simulink/configSetInfo.xml",br#"<ConfigSetInfo><ConfigSet Active="true" PartName="/simulink/configSet0.xml"/></ConfigSetInfo><ConfigSetInfo><ConfigSet Active="true" PartName="/simulink/other.xml"/></ConfigSetInfo>"#.as_slice()),
        ("simulink/configSetInfo.xml",br#"<ConfigSetInfo><ConfigSet Active="true" PartName="/simulink/configSet0.xml"/><Unknown/></ConfigSetInfo>"#.as_slice()),
    ] {
        let mut entries=vec![("[Content_Types].xml",CT),("simulink/systems/system_root.xml",root.as_slice()),(name,config)];
        if name.contains("Info") {
            entries.push(("simulink/configSet0.xml",b"<ConfigSet><P Name=\"AssertControl\">UseLocalSettings</P></ConfigSet>"));
        }
        let z=make_zip(&entries);
        assert!(matches!(read_slx_bytes(&z,"assertion"),Err(SlxError::Unsupported(msg)) if msg.contains("AssertControl")),"{name}: {}",String::from_utf8_lossy(config));
    }
}
