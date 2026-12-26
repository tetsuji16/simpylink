use sim_slx::{opc::read_package, read_slx_bytes, write_slx_bytes};
use std::io::Write;

const PART: &str = "simulink/systems/system_root.xml";
const CT: &[u8] = br#"<Types><Default Extension="xml" ContentType="application/xml"/></Types>"#;
const UNTOUCHED: &str = r#"<Line><P Name="Src">2#out:1</P><P Name="Name">other</P><P Name="DataLogging">on</P><!-- branch metadata --><Branch><P Name="Dst">4#in:1</P><P Name="CustomBranchNote">保持</P></Branch><Branch><P Name="Dst">5#in:1</P></Branch></Line>"#;
const EDITED: &str = r#"<Line><P Name="Src">1#out:1</P><P Name="Dst">3#in:1</P><P Name="Name">before</P><P Name="DataLogging">on</P></Line>"#;
fn fixture() -> Vec<u8> {
    let system = format!(
        r#"<System><Block BlockType="Constant" Name="A" SID="1"/><Block BlockType="Constant" Name="B" SID="2"/><Block BlockType="Scope" Name="One" SID="3"/><Block BlockType="Scope" Name="Two" SID="4"/><Block BlockType="Scope" Name="Three" SID="5"/>{EDITED}{UNTOUCHED}</System>"#
    );
    package(&[(PART, system.as_bytes())])
}

fn package(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        for &(name, bytes) in std::iter::once(&("[Content_Types].xml", CT)).chain(parts) {
            zip.start_file(name, opts).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }
    buf.into_inner()
}

#[test]
fn rename_preserves_other_line_and_branch_metadata() {
    let source = fixture();
    let imported = read_slx_bytes(&source, "author").unwrap();
    assert_eq!(imported.model.root.lines.len(), 2);
    let mut edited = imported.model.clone();
    let mut renamed = edited.root.lines[0].clone();
    renamed.name = "renamed".into();
    sim_core::edit::apply(
        &mut edited,
        sim_core::edit::Command::ReplaceLine {
            path: sim_core::path::SystemPath::root(),
            line: renamed,
        },
    )
    .unwrap();
    let saved = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
    let reloaded = read_slx_bytes(&saved, "author").unwrap();
    assert_eq!(reloaded.model.root.lines, edited.root.lines);
    let package = read_package(&saved).unwrap();
    let xml = std::str::from_utf8(&package.part(PART).unwrap().data).unwrap();
    assert!(
        xml.contains(UNTOUCHED),
        "untouched line metadata lost: {xml}"
    );
    assert!(
        xml.contains(&EDITED.replace("before", "renamed")),
        "renamed line metadata lost: {xml}"
    );
}

fn xml_part(bytes: &[u8], path: &str) -> String {
    String::from_utf8(
        read_package(bytes)
            .unwrap()
            .part(path)
            .unwrap()
            .data
            .clone(),
    )
    .unwrap()
}

#[test]
fn clear_effective_name_and_add_new_name_preserving_original_nodes() {
    let source = xml_part(&fixture(), PART)
        .replace(
            r#"<P Name="Name">before</P>"#,
            r#"<P Name="Name">shadowed</P><P Name="Name">before</P>"#,
        )
        .replace(r#"<P Name="Name">other</P>"#, "");
    let imported = read_slx_bytes(&package(&[(PART, source.as_bytes())]), "author").unwrap();
    assert_eq!(imported.model.root.lines[0].name, "before");
    assert!(imported.model.root.lines[1].name.is_empty());
    let mut edited = imported.model.clone();
    edited.root.lines[0].name.clear();
    edited.root.lines[1].name = "signal & 引用".into();
    let saved = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
    let reloaded = read_slx_bytes(&saved, "author").unwrap();
    assert_eq!(reloaded.model.root.lines, edited.root.lines);
    let xml = xml_part(&saved, PART);
    assert!(
        xml.contains(r#"<P Name="Name">shadowed</P><P Name="Name"></P>"#),
        "{xml}"
    );
    assert_eq!(xml.matches(r#"<P Name="DataLogging">on</P>"#).count(), 2);
    assert!(xml.contains(r#"<P Name="CustomBranchNote">保持</P>"#));
    assert!(xml.contains("signal &amp; 引用"));
    assert_eq!(
        xml_part(
            &write_slx_bytes(&reloaded.model, Some(&reloaded.preserved)).unwrap(),
            PART
        ),
        xml
    );
}

#[test]
fn split_child_and_inline_child_renames_keep_local_xml_line_identity() {
    let child = xml_part(&fixture(), PART);
    let root = r#"<System><Block BlockType="SubSystem" Name="Sub" SID="50"><System Ref="system_50"/></Block></System>"#;
    let path = "simulink/systems/system_50.xml";
    for (bytes, check_path) in [
        (package(&[(PART,root.as_bytes()),(path,child.as_bytes())]),path),
        (package(&[("simulink/blockdiagram.xml",format!(r#"<ModelInformation><Model Name="author"><System><Block BlockType="SubSystem" Name="Sub" SID="50">{child}</Block></System></Model></ModelInformation>"#).as_bytes())]),"simulink/blockdiagram.xml"),
    ] {
        let imported=read_slx_bytes(&bytes,"author").unwrap();
        let mut edited=imported.model.clone();
        let nested=edited.root.blocks[0].system.as_mut().unwrap();
        nested.lines[1].name="changed".into();
        let saved=write_slx_bytes(&edited,Some(&imported.preserved)).unwrap();
        let back=read_slx_bytes(&saved,"author").unwrap();
        assert_eq!(back.model.root.blocks[0].system,edited.root.blocks[0].system);
        let xml=xml_part(&saved,check_path);
        assert!(xml.contains(EDITED),"{xml}");
        assert!(xml.contains(&UNTOUCHED.replace("other","changed")),"{xml}");
    }
}

fn structural_change_case(mode: u8) {
    use sim_core::{
        edit::{apply, Command},
        ids::{BlockId, LineId},
        model::{Line, PortRef},
        path::SystemPath,
    };
    let source = fixture();
    let imported = read_slx_bytes(&source, "author").unwrap();
    let mut edited = imported.model.clone();
    let path = SystemPath::root();
    match mode {
        0 => {
            let line = edited.root.lines[0].id;
            apply(
                &mut edited,
                Command::DeleteItems {
                    path,
                    blocks: vec![],
                    lines: vec![line],
                },
            )
            .unwrap();
        }
        1 => {
            let mut line = edited.root.lines[0].clone();
            line.dst = None;
            apply(&mut edited, Command::ReplaceLine { path, line }).unwrap();
        }
        _ => {
            let mut addition = edited.root.lines[0].clone();
            addition.id = LineId(edited.next_line_id);
            let mut new_block = edited.root.blocks[0].clone();
            new_block.sid = BlockId(edited.next_sid);
            new_block.name = "New source".into();
            addition.src = PortRef {
                block: new_block.sid,
                port: 1,
            };
            addition.dst = None;
            addition.name = "new".into();
            apply(
                &mut edited,
                Command::AddBlock {
                    path: path.clone(),
                    block: new_block,
                },
            )
            .unwrap();
            apply(
                &mut edited,
                Command::AddLine {
                    path,
                    line: addition,
                },
            )
            .unwrap();
        }
    }
    let saved = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
    let back = read_slx_bytes(&saved, "author").unwrap();
    let logical = |lines: &[Line]| {
        lines
            .iter()
            .map(|l| {
                (
                    l.src,
                    l.name.clone(),
                    l.destinations(),
                    l.points.clone(),
                    l.branches.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        logical(&back.model.root.lines),
        logical(&edited.root.lines),
        "mode {mode}"
    );
    let xml = xml_part(&saved, PART);
    assert!(xml.contains(UNTOUCHED), "mode {mode}: {xml}");
}

#[test]
fn deleting_line_via_core_command_keeps_other_raw_line() {
    structural_change_case(0);
}
#[test]
fn disconnecting_line_via_core_command_keeps_other_raw_line() {
    structural_change_case(1);
}
#[test]
fn adding_line_via_core_command_keeps_other_raw_line() {
    structural_change_case(2);
}

#[test]
fn ordinal_gaps_do_not_shift_the_target_of_a_rename() {
    // The ordinary physical route is not represented as a signal in the model.
    // Its position in the original XML still counts toward the line ordinal.
    const PHYSICAL: &str = r#"<Line><P Name="Src">6#lconn:1</P><P Name="Dst">7#rconn:1</P><P Name="CustomNote">physical</P></Line>"#;
    let system = xml_part(&fixture(), PART).replace(
        EDITED,
        &format!(r#"<Block BlockType="SimscapeBlock" Name="P1" SID="6"/><Block BlockType="SimscapeBlock" Name="P2" SID="7"/>{EDITED}{PHYSICAL}"#),
    );
    let imported = read_slx_bytes(&package(&[(PART, system.as_bytes())]), "author").unwrap();
    assert_eq!(imported.model.root.lines.len(), 2);
    let mut edited = imported.model.clone();
    edited.root.lines[1].name = "renamed".into();
    let saved = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
    let back = read_slx_bytes(&saved, "author").unwrap();
    assert_eq!(back.model.root.lines, edited.root.lines);
    let xml = xml_part(&saved, PART);
    assert!(xml.contains(PHYSICAL), "{xml}");
    assert!(xml.contains(EDITED), "{xml}");
    assert!(
        xml.contains(&UNTOUCHED.replace("other", "renamed")),
        "{xml}"
    );
}

#[test]
fn simultaneous_source_move_and_rename_keep_absolute_bends() {
    let source = xml_part(&fixture(),PART)
        .replace(r#"<Block BlockType="Constant" Name="A" SID="1"/>"#,
                 r#"<Block BlockType="Constant" Name="A" SID="1"><P Name="Position">[0, 0, 30, 30]</P></Block>"#)
        .replace(r#"<P Name="Src">1#out:1</P>"#,
                 r#"<P Name="Src">1#out:1</P><P Name="Points">[20, 0; 0, 10]</P>"#);
    let imported = read_slx_bytes(&package(&[(PART, source.as_bytes())]), "author").unwrap();
    assert_eq!(imported.model.root.lines[0].points.len(), 2);
    let mut edited = imported.model.clone();
    edited.root.blocks[0].position.left += 50.0;
    edited.root.blocks[0].position.right += 50.0;
    edited.root.lines[0].name = "moved".into();
    let saved = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
    let reloaded = read_slx_bytes(&saved, "author").unwrap();
    assert_eq!(
        reloaded.model.root.lines[0].points,
        edited.root.lines[0].points
    );
    assert_eq!(reloaded.model.root.lines[0].name, "moved");
    assert_eq!(reloaded.model.root.lines[1], edited.root.lines[1]);
    assert!(xml_part(&saved, PART).contains(UNTOUCHED));
}

#[test]
fn deleting_source_block_keeps_independent_route_but_not_its_deleted_endpoint() {
    use sim_core::{
        edit::{apply, Command},
        ids::BlockId,
        path::SystemPath,
    };
    for hidden in [false, true] {
        let mut source = xml_part(&fixture(), PART);
        if hidden {
            // A legitimate unrepresented control connection belongs to a
            // block that will be removed. It must not survive as a dangling SID.
            source = source
                .replace(
                    "</System>",
                    r#"<Block BlockType="SubSystem" Name="Control" SID="6"/></System>"#,
                )
                .replace(
                    UNTOUCHED,
                    &UNTOUCHED.replace(
                        "</Line>",
                        r#"<Branch><P Name="Dst">6#enable:1</P></Branch></Line>"#,
                    ),
                );
        }
        let imported = read_slx_bytes(&package(&[(PART, source.as_bytes())]), "author").unwrap();
        let mut edited = imported.model.clone();
        let blocks = if hidden {
            vec![BlockId(1), BlockId(6)]
        } else {
            vec![BlockId(1)]
        };
        apply(
            &mut edited,
            Command::DeleteItems {
                path: SystemPath::root(),
                blocks,
                lines: vec![],
            },
        )
        .unwrap();
        assert_eq!(edited.root.lines.len(), 1);
        let saved = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
        let xml = xml_part(&saved, PART);
        assert!(!xml.contains("1#out:1"), "{xml}");
        let reloaded = read_slx_bytes(&saved, "author").unwrap();
        assert_eq!(reloaded.model.root.lines[0].src, edited.root.lines[0].src);
        assert_eq!(
            reloaded.model.root.lines[0].destinations(),
            edited.root.lines[0].destinations()
        );
        if hidden {
            assert!(!xml.contains("6#enable:1"), "{xml}");
        } else {
            assert!(xml.contains(UNTOUCHED), "{xml}");
        }
    }
}

#[test]
fn adding_block_does_not_claim_an_unrepresented_old_control_endpoint() {
    use sim_core::{
        edit::{apply, Command},
        ids::BlockId,
        model::System,
        path::SystemPath,
    };
    let source = xml_part(&fixture(), PART).replace(
        UNTOUCHED,
        &UNTOUCHED.replace(
            "</Line>",
            r#"<Branch><P Name="Dst">6#enable:1</P></Branch></Line>"#,
        ),
    );
    let imported = read_slx_bytes(&package(&[(PART, source.as_bytes())]), "author").unwrap();
    assert_eq!(imported.model.next_sid, 6);
    assert_eq!(imported.model.root.lines[1].destinations().len(), 2);
    let mut edited = imported.model.clone();
    let mut block = edited.root.blocks[0].clone();
    block.sid = BlockId(edited.next_sid);
    block.name = "New subsystem".into();
    block.block_type = "SubSystem".into();
    block.params.clear();
    block.system = Some(System::default());
    let path = SystemPath::root();
    apply(
        &mut edited,
        Command::AddBlock {
            path: path.clone(),
            block,
        },
    )
    .unwrap();
    let mut line = edited.root.lines[0].clone();
    line.name = "renamed".into();
    apply(&mut edited, Command::ReplaceLine { path, line }).unwrap();
    let saved = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
    let back = read_slx_bytes(&saved, "author").unwrap();
    assert_eq!(
        back.model.root.lines[1].destinations(),
        edited.root.lines[1].destinations()
    );
    let xml = xml_part(&saved, PART);
    assert!(xml.contains(&EDITED.replace("before", "renamed")), "{xml}");
    assert!(!xml.contains("6#enable:1"), "{xml}");
}
