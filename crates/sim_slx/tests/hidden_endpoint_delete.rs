use sim_core::{
    edit::{apply, Command},
    ids::BlockId,
    path::SystemPath,
};
use sim_slx::{opc::read_package, read_slx_bytes, write_slx, write_slx_bytes};
use std::io::Write;

const LEGACY: &str = "simulink/blockdiagram.xml";
const ROOT: &str = "simulink/systems/system_root.xml";
const CHILD: &str = "simulink/systems/system_3.xml";
const ENABLE: &str = r#"<System><Block BlockType="EnablePort" Name="Enable" SID="4"/></System>"#;
const ENABLED: &str = r#"<Block BlockType="SubSystem" Name="Enabled subsystem" SID="3"><System Ref="system_3"/></Block>"#;
const INDEPENDENT: &str = r#"<Line><P Name="Src">5#out:1</P><P Name="Dst">6#in:1</P><P Name="DataLogging">on</P><!-- independent route --></Line>"#;
const VISIBLE: &str =
    r#"<Branch><P Name="Dst">2#in:1</P><P Name="CustomNote">visible</P></Branch>"#;
const HIDDEN: &str =
    r#"<Branch><P Name="Dst">3#enable:1</P><P Name="CustomNote">preserve branch</P></Branch>"#;
const NESTED: &str = r#"<Branch><P Name="Dst">3#enable:1</P><P Name="CustomNote">preserve branch</P><Branch><P Name="Dst">2#in:1</P><P Name="CustomNote">visible</P></Branch></Branch>"#;
fn root(enable: &str, branches: &str) -> String {
    format!(
        r#"<System><Block BlockType="Constant" Name="Command" SID="1"/><Block BlockType="Scope" Name="Observer" SID="2"/>{enable}<Block BlockType="Constant" Name="Independent source" SID="5"/><Block BlockType="Scope" Name="Independent scope" SID="6"/><Block BlockType="Constant" Name="Unrelated" SID="7"/><Line><P Name="Src">1#out:1</P><P Name="DataLogging">on</P>{branches}</Line>{INDEPENDENT}</System>"#
    )
}
fn package(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("[Content_Types].xml", opts).unwrap();
        zip.write_all(
            br#"<Types><Default Extension="xml" ContentType="application/xml"/></Types>"#,
        )
        .unwrap();
        for &(path, bytes) in parts {
            zip.start_file(path, opts).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }
    out.into_inner()
}
fn fixture(split: bool, branches: &str) -> (Vec<u8>, &'static str) {
    if split {
        let model = root(ENABLED, branches);
        (
            package(&[(ROOT, model.as_bytes()), (CHILD, ENABLE.as_bytes())]),
            ROOT,
        )
    } else {
        let inline = ENABLED.replace(r#"<System Ref="system_3"/>"#, ENABLE);
        let system = root(&inline, branches);
        let model = format!(
            r#"<ModelInformation><Model Name="author">{system}</Model></ModelInformation>"#
        );
        (package(&[(LEGACY, model.as_bytes())]), LEGACY)
    }
}
fn xml(bytes: &[u8], path: &str) -> String {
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
fn delete(model: &mut sim_core::model::Model, sid: u32) {
    apply(
        model,
        Command::DeleteItems {
            path: SystemPath::root(),
            blocks: vec![BlockId(sid)],
            lines: vec![],
        },
    )
    .unwrap();
}
#[test]
fn delete_hidden_enable_target_keeps_legacy_and_split_visible_routes() {
    for split in [false, true] {
        for branches in [format!("{VISIBLE}{HIDDEN}"), NESTED.to_string()] {
            let (bytes, path) = fixture(split, &branches);
            let imported = read_slx_bytes(&bytes, "author").unwrap();
            let saved_before = write_slx_bytes(&imported.model, Some(&imported.preserved)).unwrap();
            assert_eq!(xml(&bytes, path), xml(&saved_before, path));
            assert_eq!(imported.model.root.lines[0].destinations().len(), 1);
            let mut edited = imported.model.clone();
            delete(&mut edited, 3);
            assert_eq!(edited.root.lines, imported.model.root.lines);
            let saved = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
            let raw = xml(&saved, path);
            assert!(!raw.contains("3#enable:1"), "{raw}");
            assert!(!raw.contains("SID=\"3\""), "{raw}");
            assert!(raw.contains(VISIBLE), "{raw}");
            assert!(raw.contains("preserve branch"), "{raw}");
            assert!(raw.contains(INDEPENDENT), "{raw}");
            let reopened = read_slx_bytes(&saved, "author").unwrap();
            assert_eq!(reopened.model.root.lines, edited.root.lines);
            assert!(reopened.model.root.block(BlockId(3)).is_none());
        }
    }
}
#[test]
fn delete_unrelated_block_preserves_raw_enable_route() {
    let branches = format!("{VISIBLE}{HIDDEN}");
    let (bytes, path) = fixture(true, &branches);
    let imported = read_slx_bytes(&bytes, "author").unwrap();
    let mut edited = imported.model.clone();
    delete(&mut edited, 7);
    assert_eq!(edited.root.lines, imported.model.root.lines);
    let saved = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
    assert!(xml(&saved, path).contains(&branches));
    assert!(xml(&saved, path).contains(INDEPENDENT));
    let reopened = read_slx_bytes(&saved, "author").unwrap();
    assert_eq!(reopened.model.root.lines, edited.root.lines);
}
#[test]
fn shadowed_removed_endpoint_refuses_export_without_creating_file() {
    let branches = r#"<Branch><P Name="Dst">3#enable:1</P><P Name="Dst">2#in:1</P></Branch>"#;
    let (bytes, _) = fixture(false, branches);
    let imported = read_slx_bytes(&bytes, "author").unwrap();
    let mut edited = imported.model.clone();
    delete(&mut edited, 3);
    assert_eq!(edited.root.lines, imported.model.root.lines);
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("refused.slx");
    let err = write_slx(&edited, Some(&imported.preserved), &output).unwrap_err();
    assert!(
        matches!(err, sim_slx::error::SlxError::Unsupported(_)),
        "{err}"
    );
    assert!(!output.exists());
}
#[test]
fn delete_unrepresented_physical_source_removes_only_its_line() {
    let physical = r#"<Line><P Name="Src">3#lconn:1</P><P Name="Dst">4#rconn:1</P><P Name="CustomNote">physical wire</P></Line>"#;
    let model = format!(
        r#"<System><Block BlockType="SimscapeBlock" Name="Physical source" SID="3"/><Block BlockType="SimscapeBlock" Name="Physical sink" SID="4"/><Block BlockType="Constant" Name="Independent source" SID="5"/><Block BlockType="Scope" Name="Independent scope" SID="6"/>{physical}{INDEPENDENT}</System>"#
    );
    let bytes = package(&[(ROOT, model.as_bytes())]);
    let imported = read_slx_bytes(&bytes, "author").unwrap();
    assert_eq!(imported.model.root.lines.len(), 1);
    let mut edited = imported.model.clone();
    delete(&mut edited, 3);
    assert_eq!(edited.root.lines, imported.model.root.lines);
    let saved = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
    let raw = xml(&saved, ROOT);
    assert!(!raw.contains("3#lconn:1"), "{raw}");
    assert!(raw.contains(INDEPENDENT), "{raw}");
    assert_eq!(
        read_slx_bytes(&saved, "author").unwrap().model.root.lines,
        edited.root.lines
    );
}

#[test]
fn delete_hidden_target_inside_split_child_uses_child_line_identity() {
    let child_path = "simulink/systems/system_10.xml";
    let child = root(ENABLED, NESTED);
    let outer=br#"<System><Block BlockType="SubSystem" Name="Outer" SID="10"><System Ref="system_10"/></Block></System>"#;
    let bytes = package(&[
        (ROOT, outer),
        (child_path, child.as_bytes()),
        (CHILD, ENABLE.as_bytes()),
    ]);
    let imported = read_slx_bytes(&bytes, "author").unwrap();
    let path = SystemPath(vec![BlockId(10)]);
    let mut edited = imported.model.clone();
    apply(
        &mut edited,
        Command::DeleteItems {
            path: path.clone(),
            blocks: vec![BlockId(3)],
            lines: vec![],
        },
    )
    .unwrap();
    assert_eq!(
        edited.system(&path).unwrap().lines,
        imported.model.system(&path).unwrap().lines
    );
    let saved = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
    let raw = xml(&saved, child_path);
    assert!(!raw.contains("3#enable:1"), "{raw}");
    assert!(raw.contains(VISIBLE), "{raw}");
    assert!(raw.contains(INDEPENDENT), "{raw}");
    assert_eq!(
        read_slx_bytes(&saved, "author")
            .unwrap()
            .model
            .system(&path)
            .unwrap()
            .lines,
        edited.system(&path).unwrap().lines
    );
    assert!(read_package(&saved).unwrap().part(CHILD).is_none());
}

#[test]
fn known_represented_destination_deletion_keeps_independent_raw_line() {
    let branches = format!("{VISIBLE}{HIDDEN}");
    let (bytes, path) = fixture(false, &branches);
    let imported = read_slx_bytes(&bytes, "author").unwrap();
    let mut edited = imported.model.clone();
    delete(&mut edited, 2);
    assert_ne!(edited.root.lines, imported.model.root.lines);
    let saved = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
    let raw = xml(&saved, path);
    assert!(!raw.contains("2#in:1"), "{raw}");
    assert!(raw.contains(INDEPENDENT), "{raw}");
    let back = read_slx_bytes(&saved, "author").unwrap();
    assert_eq!(
        back.model.root.lines[0].destinations(),
        edited.root.lines[0].destinations()
    );
}
