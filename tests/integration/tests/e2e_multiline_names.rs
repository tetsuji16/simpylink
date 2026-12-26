//! Synthetic SLX models with multiline block display names (#337), not native exports.
use sim_core::edit::{Command, History};
use sim_core::ids::BlockId;
use sim_core::json::{from_json_str, to_json_string};
use sim_core::path::SystemPath;
use sim_integration::e2e::{assert_close, simulate_model};
use sim_slx::opc::{read_package, write_package, OpcPackage};

const CT: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#;
const ROOT_PATH: &str = "simulink/systems/system_root.xml";
const ROOT: &str = r#"<System>
  <Block BlockType="Constant" Name="A B" SID="1"><P Name="Value">2</P></Block>
  <Block BlockType="Gain" Name="A&#10;B" SID="2"><P Name="Gain">3</P></Block>
  <Block BlockType="Scope" Name="AB" SID="3"/>
  <Line><P Name="Src">1#out:1</P><P Name="Dst">2#in:1</P></Line>
  <Line><P Name="Src">2#out:1</P><P Name="Dst">3#in:1</P></Line>
</System>"#;

fn package(part: &str, xml: &str) -> OpcPackage {
    let mut pkg = OpcPackage::default();
    pkg.set_part("[Content_Types].xml", CT.as_bytes().to_vec());
    pkg.set_part(part, xml.as_bytes().to_vec());
    pkg.set_part("unrelated/data.bin", vec![0, 1, 2, 255]);
    pkg
}

fn verify_model(model: &mut sim_core::model::Model, path: &SystemPath) {
    let system = model.system(path).unwrap();
    let names: Vec<_> = system
        .blocks
        .iter()
        .map(|block| block.name.as_str())
        .collect();
    assert!(names.contains(&"A B"));
    assert!(names.contains(&"A\nB"));
    assert!(names.contains(&"AB"));
    // Imported solver/output defaults need not be the original model's grid.
    // Choose a literal oracle grid for this constant signal.
    model.config.start_time = 0.0;
    model.config.stop_time = 1.0;
    model.config.output_step = 0.5;
    let result = simulate_model(model).unwrap();
    assert_close(&result.time, &[0.0, 0.5, 1.0], 1e-12);
    assert_eq!(result.channels.len(), 1);
    assert_close(&result.channels[0].values, &[6.0; 3], 1e-12);
}

#[test]
fn split_and_legacy_display_names_roundtrip_and_execute() {
    let legacy =
        format!("<ModelInformation><Model Name=\"legacy\">{ROOT}</Model></ModelInformation>");
    for (part, xml) in [
        (ROOT_PATH, ROOT),
        ("simulink/blockdiagram.xml", legacy.as_str()),
    ] {
        let pkg = package(part, xml);
        let bytes = write_package(&pkg).unwrap();
        let imp = sim_slx::read_slx_bytes(&bytes, "m").unwrap();
        assert_eq!(
            read_package(&sim_slx::write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap())
                .unwrap(),
            pkg
        );
        let path = SystemPath::root();
        let mut model = from_json_str(&to_json_string(&imp.model)).unwrap();
        assert_eq!(model.root.block(BlockId(2)).unwrap().name, "A\nB");
        verify_model(&mut model, &path);
        // Rename via the existing SID + SystemPath command. Don't modify the
        // preserved import's simulation settings when checking changed parts.
        let mut edited = imp.model.clone();
        let mut history = History::new(10);
        history
            .execute(
                &mut edited,
                Command::RenameBlock {
                    path: path.clone(),
                    block: BlockId(2),
                    name: "Renamed\nGain".into(),
                },
            )
            .unwrap();
        let exported = sim_slx::write_slx_bytes(&edited, Some(&imp.preserved)).unwrap();
        let saved = read_package(&exported).unwrap();
        let changed: Vec<_> = pkg
            .parts
            .iter()
            .filter(|before| saved.part(&before.name) != Some(*before))
            .map(|before| before.name.as_str())
            .collect();
        assert_eq!(
            changed,
            vec![part],
            "only the renamed block's part may change"
        );
        assert_eq!(saved.parts.len(), pkg.parts.len());
        let reopened = sim_slx::read_slx_bytes(&exported, "m").unwrap().model;
        assert_eq!(reopened.root.block(BlockId(1)).unwrap().name, "A B");
        assert_eq!(
            reopened.root.block(BlockId(2)).unwrap().name,
            "Renamed\nGain"
        );
        assert_eq!(reopened.root.block(BlockId(3)).unwrap().name, "AB");
        assert_eq!(reopened.root.lines, imp.model.root.lines);
        history.undo(&mut edited).unwrap();
        assert_eq!(edited.root.block(BlockId(2)).unwrap().name, "A\nB");
        history.redo(&mut edited).unwrap();
        assert_eq!(edited.root.block(BlockId(2)).unwrap().name, "Renamed\nGain");
    }
}

#[test]
fn nested_multiline_name_uses_child_sid_and_only_patches_child_part() {
    let root = r#"<System>
      <Block BlockType="Constant" Name="Source" SID="1"><P Name="Value">2</P></Block>
      <Block BlockType="SubSystem" Name="Outer&#10;System" SID="2"><System Ref="system_2"/></Block>
      <Block BlockType="Scope" Name="Scope&#10;Result" SID="3"/>
      <Line><P Name="Src">1#out:1</P><P Name="Dst">2#in:1</P></Line>
      <Line><P Name="Src">2#out:1</P><P Name="Dst">3#in:1</P></Line>
    </System>"#;
    let child = r#"<System>
      <Block BlockType="Inport" Name="A B" SID="2::1"/>
      <Block BlockType="Gain" Name="A&#10;B" SID="2::2"><P Name="Gain">3</P></Block>
      <Block BlockType="Outport" Name="AB" SID="2::3"/>
      <Line><P Name="Src">2::1#out:1</P><P Name="Dst">2::2#in:1</P></Line>
      <Line><P Name="Src">2::2#out:1</P><P Name="Dst">2::3#in:1</P></Line>
    </System>"#;
    let child_part = "simulink/systems/system_2.xml";
    let mut pkg = package(ROOT_PATH, root);
    pkg.set_part(child_part, child.as_bytes().to_vec());
    let imp = sim_slx::read_slx_bytes(&write_package(&pkg).unwrap(), "nested").unwrap();
    let path = SystemPath::root().child(BlockId(2));
    let mut model = imp.model.clone();
    verify_model(&mut model, &path);
    let sid = imp
        .model
        .system(&path)
        .unwrap()
        .block_by_name("A\nB")
        .unwrap()
        .sid;
    assert_ne!(
        sid,
        BlockId(2),
        "child identity must not collide with subsystem"
    );
    let mut edited = imp.model.clone();
    let mut history = History::new(10);
    history
        .execute(
            &mut edited,
            Command::RenameBlock {
                path: path.clone(),
                block: sid,
                name: "Child\nGain".into(),
            },
        )
        .unwrap();
    let bytes = sim_slx::write_slx_bytes(&edited, Some(&imp.preserved)).unwrap();
    let saved = read_package(&bytes).unwrap();
    assert_eq!(saved.parts.len(), pkg.parts.len());
    assert_eq!(saved.part(ROOT_PATH), pkg.part(ROOT_PATH));
    assert_eq!(
        saved.part("unrelated/data.bin"),
        pkg.part("unrelated/data.bin")
    );
    assert_eq!(
        saved.part("[Content_Types].xml"),
        pkg.part("[Content_Types].xml")
    );
    assert_ne!(saved.part(child_part), pkg.part(child_part));
    let reopened = sim_slx::read_slx_bytes(&bytes, "nested").unwrap().model;
    assert_eq!(
        reopened.root.block(BlockId(2)).unwrap().name,
        "Outer\nSystem"
    );
    assert_eq!(
        reopened.system(&path).unwrap().block(sid).unwrap().name,
        "Child\nGain"
    );
}
