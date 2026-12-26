//! Differential local solver configuration ownership (#358).
use sim_core::model::{Model, SolverKind};
use sim_slx::opc::{read_package, write_package, OpcPackage};
use sim_slx::{read_slx_bytes, write_slx_bytes, SlxError};

const XML: &str = "simulink/configSet0.xml";
const INFO_XML: &str = "simulink/configSetInfo.xml";
const INFO_JSON: &str = "simulink/configSetInfo.json";
const JSON: &str = "simulink/configSet2.json";

fn base() -> OpcPackage {
    let mut model = Model::new("config");
    model.config.stop_time = 2.0;
    model.config.solver = SolverKind::Ode45;
    read_package(&write_slx_bytes(&model, None).unwrap()).unwrap()
}
fn json_config() -> OpcPackage {
    let mut pkg = base();
    pkg.parts.retain(|p| p.name != INFO_XML);
    pkg.set_part(
        INFO_JSON,
        br#"{"ConfigSetInfo":[{"PartName":"/simulink/configSet2.json","Active":true}]}"#.to_vec(),
    );
    pkg.set_part(JSON,br#"{"_object_class":"Simulink.ConfigSet","_properties":{"Components":{"_elements":[{"_object_class":"Simulink.SolverCC","_properties":{"StartTime":0,"StopTime":2,"SolverName":"ode45","RelTol":0.001,"AbsTol":"1e-6","MaxStep":0.5,"Unknown":123456789012345678901234567890}},{"_object_class":"Vendor.Component","_properties":{"StopTime":99,"Keep":"A & B"}}]}}}"#.to_vec());
    pkg
}
fn assert_no_op_and_reject(pkg: OpcPackage) {
    let bytes = write_package(&pkg).unwrap();
    let imp = read_slx_bytes(&bytes, "config").unwrap();
    let unchanged = write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap();
    assert_eq!(read_package(&unchanged).unwrap(), pkg);
    let mut edited = imp.model.clone();
    edited.config.stop_time = 1.75;
    assert!(
        matches!(write_slx_bytes(&edited,Some(&imp.preserved)),Err(SlxError::Unsupported(m)) if m.contains("solver configuration"))
    );
    assert_eq!(imp.preserved.package, pkg);
}
#[test]
fn json_all_supported_changes_splice_only_known_values() {
    let pkg = json_config();
    let bytes = write_package(&pkg).unwrap();
    let imp = read_slx_bytes(&bytes, "config").unwrap();
    assert_eq!(imp.model.config.max_step, Some(0.5));
    let noop = write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap();
    assert_eq!(read_package(&noop).unwrap(), pkg);
    let mut edited = imp.model.clone();
    edited.config.start_time = 0.25;
    edited.config.stop_time = 1.75;
    edited.config.rel_tol = 0.000002;
    edited.config.abs_tol = 0.00000002;
    edited.config.max_step = None;
    edited.config.solver = SolverKind::Ode23;
    let bytes = write_slx_bytes(&edited, Some(&imp.preserved)).unwrap();
    let back = read_slx_bytes(&bytes, "config").unwrap();
    let mut expected = edited.config.clone();
    expected.output_step = back.model.config.output_step;
    assert_eq!(back.model.config, expected);
    let expected = String::from_utf8(pkg.part(JSON).unwrap().data.clone())
        .unwrap()
        .replace("\"StartTime\":0", "\"StartTime\":0.25")
        .replace("\"StopTime\":2,", "\"StopTime\":1.75,")
        .replace("\"RelTol\":0.001", "\"RelTol\":0.000002")
        .replace("\"AbsTol\":\"1e-6\"", "\"AbsTol\":\"0.00000002\"")
        .replace("\"MaxStep\":0.5", "\"MaxStep\":\"auto\"")
        .replace("\"SolverName\":\"ode45\"", "\"SolverName\":\"ode23\"");
    let saved = read_package(&bytes).unwrap();
    assert_eq!(saved.part(JSON).unwrap().data, expected.as_bytes());
    for p in &pkg.parts {
        if p.name != JSON {
            assert_eq!(saved.part(&p.name).unwrap().data, p.data, "{}", p.name);
        }
    }
}
#[test]
fn xml_active_link_precedes_unreferenced_default_json() {
    let mut pkg = base();
    let mut active = String::from_utf8(pkg.part(XML).unwrap().data.clone()).unwrap();
    active = active.replace("<P Name=\"StopTime\">2</P>", "<P Name=\"StopTime\">1.5</P>");
    pkg.set_part("simulink/configSet1.xml", active.into_bytes());
    pkg.set_part(INFO_XML,br#"<ConfigSetInfo><ConfigSet PartName="/simulink/configSet1.xml" Active="true"/></ConfigSetInfo>"#.to_vec());
    let default_json = json_config().part(JSON).unwrap().data.clone();
    pkg.set_part("simulink/configSet0.json", default_json);
    let imp = read_slx_bytes(&write_package(&pkg).unwrap(), "config").unwrap();
    assert_eq!(imp.model.config.stop_time, 1.5);
    let mut edited = imp.model.clone();
    edited.config.stop_time = 1.25;
    let bytes = write_slx_bytes(&edited, Some(&imp.preserved)).unwrap();
    let back = read_slx_bytes(&bytes, "config").unwrap();
    assert_eq!(back.model.config.stop_time, 1.25);
    let saved = read_package(&bytes).unwrap();
    for p in &pkg.parts {
        if p.name != "simulink/configSet1.xml" {
            assert_eq!(saved.part(&p.name).unwrap().data, p.data, "{}", p.name);
        }
    }
}
#[test]
fn missing_fixed_step_is_inserted_and_auto_updates_in_xml_and_json() {
    for pkg in [base(), json_config()] {
        let bytes = write_package(&pkg).unwrap();
        let imp = read_slx_bytes(&bytes, "config").unwrap();
        let mut edited = imp.model.clone();
        edited.config.solver = SolverKind::Ode4;
        edited.config.fixed_step = Some(0.125);
        let bytes = write_slx_bytes(&edited, Some(&imp.preserved)).unwrap();
        let back = read_slx_bytes(&bytes, "config").unwrap();
        assert_eq!(
            (back.model.config.solver, back.model.config.fixed_step),
            (SolverKind::Ode4, Some(0.125))
        );
        let mut edited = back.model.clone();
        edited.config.fixed_step = None;
        let bytes = write_slx_bytes(&edited, Some(&back.preserved)).unwrap();
        let auto = read_slx_bytes(&bytes, "config").unwrap();
        assert_eq!(
            (auto.model.config.solver, auto.model.config.fixed_step),
            (SolverKind::Ode4, None)
        );
        let mut edited = auto.model.clone();
        edited.config.solver = SolverKind::Ode23;
        let bytes = write_slx_bytes(&edited, Some(&auto.preserved)).unwrap();
        assert_eq!(
            read_slx_bytes(&bytes, "config")
                .unwrap()
                .model
                .config
                .solver,
            SolverKind::Ode23
        );
    }
}
#[test]
fn legacy_unique_xml_solver_alias_can_be_updated() {
    let mut pkg = base();
    pkg.parts.retain(|p| p.name != INFO_XML);
    pkg.set_part(XML,br#"<ConfigSet><Object><P Name="StopTime">2</P><P Name="Solver">ode45</P><P Name="Unknown">keep</P></Object></ConfigSet>"#.to_vec());
    let imp = read_slx_bytes(&write_package(&pkg).unwrap(), "config").unwrap();
    let mut edited = imp.model.clone();
    edited.config.solver = SolverKind::Ode23;
    edited.config.stop_time = 1.5;
    edited.config.max_step = Some(0.1);
    let bytes = write_slx_bytes(&edited, Some(&imp.preserved)).unwrap();
    let back = read_slx_bytes(&bytes, "config").unwrap();
    assert_eq!(back.model.config.stop_time, 1.5);
    assert_eq!(back.model.config.solver, SolverKind::Ode23);
    assert_eq!(back.model.config.max_step, Some(0.1));
    let saved = read_package(&bytes).unwrap();
    let xml = String::from_utf8_lossy(&saved.part(XML).unwrap().data);
    assert!(
        xml.contains("<P Name=\"Solver\">ode23</P>")
            && xml.contains("<P Name=\"Unknown\">keep</P>")
            && !xml.contains("SolverName")
    );
}
#[test]
fn missing_or_ambiguous_declarations_refuse_changed_export_but_preserve_noop() {
    let mut pkg = base();
    pkg.set_part(
        INFO_XML,
        br#"<ConfigSetInfo><ConfigSet PartName="/simulink/no.xml" Active="true"/></ConfigSetInfo>"#
            .to_vec(),
    );
    assert_no_op_and_reject(pkg);
    let mut pkg = base();
    pkg.set_part(INFO_XML,br#"<ConfigSetInfo><ConfigSet PartName="/simulink/configSet0.xml" Active="true"/><ConfigSet PartName="/simulink/configSet1.xml" Active="true"/></ConfigSetInfo>"#.to_vec());
    assert_no_op_and_reject(pkg);
    let mut pkg = json_config();
    pkg.set_part(INFO_XML,br#"<ConfigSetInfo><ConfigSet PartName="/simulink/configSet0.xml" Active="true"/></ConfigSetInfo>"#.to_vec());
    assert_no_op_and_reject(pkg);
    let mut pkg = base();
    pkg.parts.retain(|p| p.name != INFO_XML && p.name != XML);
    assert_no_op_and_reject(pkg);
    let mut pkg = base();
    pkg.parts.retain(|p| p.name != INFO_XML);
    pkg.set_part(
        "simulink/configSet1.xml",
        pkg.part(XML).unwrap().data.clone(),
    );
    assert_no_op_and_reject(pkg);
}
#[test]
fn duplicate_or_nested_solver_owners_refuse_changed_export() {
    for config in [
        r#"<ConfigSet><Object ClassName="Simulink.SolverCC"><P Name="StopTime">2</P></Object><Object ClassName="Simulink.SolverCC"><P Name="StopTime">3</P></Object></ConfigSet>"#,
        r#"<ConfigSet><Object ClassName="Simulink.SolverCC"><P Name="StopTime">2</P><P Name="StopTime">3</P></Object></ConfigSet>"#,
        r#"<ConfigSet><Object ClassName="Simulink.SolverCC"><P Name="StopTime">2</P><Object><P Name="StopTime">3</P></Object></Object></ConfigSet>"#,
        r#"<ConfigSet><Object ClassName="Simulink.SolverCC"><P Name="Solver">ode45</P><P Name="SolverName">ode23</P></Object></ConfigSet>"#,
        r#"<ConfigSet><Object ClassName="Simulink.ConfigSetRef"><P Name="SourceName">Other</P></Object></ConfigSet>"#,
    ] {
        let mut pkg = base();
        pkg.set_part(XML, config.as_bytes().to_vec());
        assert_no_op_and_reject(pkg);
    }
}
#[test]
fn duplicate_json_solver_properties_refuse_changed_export() {
    let mut pkg = json_config();
    let text = String::from_utf8(pkg.part(JSON).unwrap().data.clone())
        .unwrap()
        .replace("\"StopTime\":2,", "\"StopTime\":2,\"StopTime\":3,");
    pkg.set_part(JSON, text.into_bytes());
    assert_no_op_and_reject(pkg);
}

fn partial_active(json: bool) -> OpcPackage {
    let mut pkg = base();
    let inactive=br#"<ConfigSet><Object ClassName="Simulink.SolverCC"><P Name="SolverName">ode4</P><P Name="FixedStep">0.125</P><P Name="RelTol">0.1</P><P Name="AbsTol">0.01</P><P Name="MaxStep">0.5</P><P Name="StopTime">9</P></Object></ConfigSet>"#;
    pkg.set_part(XML, inactive.to_vec());
    let bd = "simulink/blockdiagram.xml";
    let model=String::from_utf8(pkg.part(bd).unwrap().data.clone()).unwrap()
        .replace("</Model>","<P Name=\"SolverName\">ode2</P><P Name=\"FixedStep\">0.25</P><P Name=\"RelTol\">0.2</P><P Name=\"AbsTol\">0.02</P><P Name=\"MaxStep\">0.75</P></Model>");
    assert!(model.contains("ode2"));
    pkg.set_part(bd, model.into_bytes());
    if json {
        pkg.parts.retain(|p| p.name != INFO_XML);
        pkg.set_part(
            INFO_JSON,
            br#"{"ConfigSetInfo":[{"PartName":"/simulink/configSet2.json","Active":true}]}"#
                .to_vec(),
        );
        pkg.set_part(JSON,br#"{"_object_class":"Simulink.ConfigSet","_properties":{"Components":{"_elements":[{"_object_class":"Simulink.SolverCC","_properties":{"StartTime":0,"StopTime":2}}]}}}"#.to_vec());
    } else {
        pkg.set_part(INFO_XML,br#"<ConfigSetInfo><ConfigSet PartName="/simulink/configSet0.xml" Active="false"/><ConfigSet PartName="/simulink/configSet1.xml" Active="true"/></ConfigSetInfo>"#.to_vec());
        pkg.set_part("simulink/configSet1.xml",br#"<ConfigSet><Object ClassName="Simulink.SolverCC"><P Name="StartTime">0</P><P Name="StopTime">2</P></Object></ConfigSet>"#.to_vec());
    }
    pkg
}
fn assert_active_defaults(config: &sim_core::model::SimConfig, stop: f64) {
    let default = sim_core::model::SimConfig::default();
    assert_eq!(config.stop_time, stop);
    assert_eq!(config.solver, default.solver);
    assert_eq!(config.fixed_step, default.fixed_step);
    assert_eq!(config.rel_tol, default.rel_tol);
    assert_eq!(config.abs_tol, default.abs_tol);
    assert_eq!(config.max_step, default.max_step);
}
#[test]
fn partial_active_config_does_not_borrow_inactive_or_unrelated_properties() {
    for json in [false, true] {
        let pkg = partial_active(json);
        let bytes = write_package(&pkg).unwrap();
        let imp = read_slx_bytes(&bytes, "config").unwrap();
        eprintln!("partial active {json}, actual {:?}", imp.model.config);
        assert_active_defaults(&imp.model.config, 2.0);
        let noop = write_slx_bytes(&imp.model, Some(&imp.preserved)).unwrap();
        assert_eq!(read_package(&noop).unwrap(), pkg);
        let mut edited = imp.model.clone();
        edited.config.stop_time = 1.75;
        let out = write_slx_bytes(&edited, Some(&imp.preserved)).unwrap();
        let back = read_slx_bytes(&out, "config").unwrap();
        assert_active_defaults(&back.model.config, 1.75);
        let mut edited = back.model.clone();
        edited.config.solver = SolverKind::Ode4;
        edited.config.fixed_step = Some(0.125);
        let out = write_slx_bytes(&edited, Some(&back.preserved)).unwrap();
        let back = read_slx_bytes(&out, "config").unwrap();
        assert_eq!(
            (back.model.config.solver, back.model.config.fixed_step),
            (SolverKind::Ode4, Some(0.125))
        );
        let saved = read_package(&out).unwrap();
        for part in &pkg.parts {
            if part.name != JSON && part.name != "simulink/configSet1.xml" {
                assert_eq!(saved.part(&part.name).unwrap().data, part.data);
            }
        }
    }
}
#[test]
fn nonpositive_fixed_step_edit_is_not_silently_discarded() {
    for pkg in [base(), json_config()] {
        let imp = read_slx_bytes(&write_package(&pkg).unwrap(), "config").unwrap();
        for invalid in [0.0, -0.125] {
            let mut edited = imp.model.clone();
            edited.config.solver = SolverKind::Ode4;
            edited.config.fixed_step = Some(invalid);
            let outcome = write_slx_bytes(&edited, Some(&imp.preserved));
            if let Ok(bytes) = &outcome {
                eprintln!(
                    "invalid FixedStep {invalid}, reopened {:?}",
                    read_slx_bytes(bytes, "config").unwrap().model.config
                );
            }
            assert!(matches!(outcome,Err(SlxError::Unsupported(m)) if m.contains("FixedStep")));
            assert_eq!(imp.preserved.package, pkg);
        }
    }
}
