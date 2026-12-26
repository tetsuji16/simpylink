//! Supported local solver settings survive preserved SLX export (#358).
use sim_core::edit::{apply, Command};
use sim_core::model::SolverKind;
use sim_integration::{e2e::simulate_model, load_fixture};
use sim_slx::opc::{read_package, write_package};
use sim_slx::{read_slx_bytes, write_slx_bytes};

const CONFIG: &str = "simulink/configSet0.xml";

fn original() -> Vec<u8> {
    let mut m = load_fixture("step_gain_scope");
    m.config.solver = SolverKind::Ode45;
    let bytes = write_slx_bytes(&m, None).unwrap();
    let mut package = read_package(&bytes).unwrap();
    let config = String::from_utf8(package.part(CONFIG).unwrap().data.clone()).unwrap();
    let edited = config.replace(
        "<P Name=\"StopTime\">2</P>",
        "<P Name=\"StopTime\">2</P><P Name=\"CustomMetadata\">keep-me</P>",
    );
    assert!(edited.contains("keep-me"), "{config}");
    package.set_part(CONFIG, edited.into_bytes());
    write_package(&package).unwrap()
}

#[test]
fn existing_config_edits_survive_preserved_export_and_reopen() {
    let bytes = original();
    let imported = read_slx_bytes(&bytes, "config").unwrap();
    let mut model = imported.model.clone();
    let mut config = model.config.clone();
    config.start_time = 0.25;
    config.stop_time = 1.75;
    config.rel_tol = 1e-6;
    config.abs_tol = 1e-8;
    config.max_step = Some(0.125);
    apply(
        &mut model,
        Command::SetConfig {
            config: config.clone(),
        },
    )
    .unwrap();
    let actual = simulate_model(&model).unwrap();
    assert_eq!(actual.time.first(), Some(&0.25));
    assert_eq!(actual.time.last(), Some(&1.75));
    let out = write_slx_bytes(&model, Some(&imported.preserved)).unwrap();
    let package = read_package(&out).unwrap();
    let xml = String::from_utf8(package.part(CONFIG).unwrap().data.clone()).unwrap();
    let back = read_slx_bytes(&out, "config").unwrap();
    let result = simulate_model(&back.model).unwrap();
    eprintln!(
        "edited config {:?}; reopened {:?}, runtime {:?}..{:?}, preserved config XML {xml}",
        model.config,
        back.model.config,
        result.time.first(),
        result.time.last()
    );
    assert!(xml.contains("keep-me"));
    assert_eq!(back.model.config.start_time, config.start_time);
    assert_eq!(back.model.config.stop_time, config.stop_time);
    assert_eq!(back.model.config.rel_tol, config.rel_tol);
    assert_eq!(back.model.config.abs_tol, config.abs_tol);
    assert_eq!(back.model.config.max_step, config.max_step);
    assert_eq!(result.time.first(), Some(&0.25));
    assert_eq!(result.time.last(), Some(&1.75));
}
#[test]
fn untouched_export_preserves_original_config_and_model() {
    let bytes = original();
    let imported = read_slx_bytes(&bytes, "config").unwrap();
    let out = write_slx_bytes(&imported.model, Some(&imported.preserved)).unwrap();
    let old = read_package(&bytes).unwrap();
    let new = read_package(&out).unwrap();
    assert_eq!(
        old.part(CONFIG).unwrap().data,
        new.part(CONFIG).unwrap().data
    );
    let back = read_slx_bytes(&out, "config").unwrap();
    assert_eq!(back.model, imported.model);
}
#[test]
fn new_export_has_supported_edited_config_control() {
    let bytes = original();
    let imported = read_slx_bytes(&bytes, "config").unwrap();
    let mut model = imported.model.clone();
    let mut config = model.config.clone();
    config.start_time = 0.25;
    config.stop_time = 1.75;
    config.rel_tol = 1e-6;
    config.abs_tol = 1e-8;
    config.max_step = Some(0.125);
    apply(
        &mut model,
        Command::SetConfig {
            config: config.clone(),
        },
    )
    .unwrap();
    let out = write_slx_bytes(&model, None).unwrap();
    let back = read_slx_bytes(&out, "config").unwrap();
    assert_eq!(back.model.config.start_time, config.start_time);
    assert_eq!(back.model.config.stop_time, config.stop_time);
    assert_eq!(back.model.config.rel_tol, config.rel_tol);
    assert_eq!(back.model.config.abs_tol, config.abs_tol);
    assert_eq!(back.model.config.max_step, config.max_step);
}

fn with_active_xml() -> Vec<u8> {
    let mut pkg = read_package(&original()).unwrap();
    let active = pkg.part(CONFIG).unwrap().data.clone();
    let inactive = String::from_utf8(active.clone())
        .unwrap()
        .replace("ode45", "ode23")
        .replace("<P Name=\"StopTime\">2</P>", "<P Name=\"StopTime\">9</P>");
    pkg.set_part(CONFIG, inactive.into_bytes());
    pkg.set_part("simulink/configSet1.xml", active);
    pkg.set_part("simulink/configSetInfo.xml",br#"<ConfigSetInfo><ConfigSet PartName="/simulink/configSet0.xml" Active="false"/><ConfigSet PartName="/simulink/configSet1.xml" Active="true"/></ConfigSetInfo>"#.to_vec());
    write_package(&pkg).unwrap()
}
const ACTIVE_JSON: &str = "simulink/configSet2.json";
fn with_active_json() -> Vec<u8> {
    let mut pkg = read_package(&original()).unwrap();
    pkg.parts.retain(|p| p.name != "simulink/configSetInfo.xml");
    pkg.set_part("simulink/configSetInfo.json",br#"{"ConfigSetInfo":[{"Active":false,"PartName":"/simulink/configSet0.xml"},{"Active":true,"PartName":"/simulink/configSet2.json"}]}"#.to_vec());
    pkg.set_part(ACTIVE_JSON,br#"{"_object_class":"Simulink.ConfigSet","_properties":{"Components":{"_elements":[{"_object_class":"Simulink.SolverCC","_properties":{"StartTime":0,"StopTime":2,"SolverName":"ode45","RelTol":0.001,"AbsTol":"1e-6","MaxStep":"auto","CustomMetadata":123456789012345678901234567890}},{"_object_class":"Vendor.Component","_properties":{"Keep":"unchanged"}}]}}}"#.to_vec());
    write_package(&pkg).unwrap()
}
fn check_active(bytes: Vec<u8>, active: &str) {
    let imported = read_slx_bytes(&bytes, "config").unwrap();
    assert_eq!(imported.model.config.stop_time, 2.0);
    assert_eq!(imported.model.config.solver, SolverKind::Ode45);
    let mut model = imported.model.clone();
    let mut config = model.config.clone();
    config.stop_time = 1.75;
    config.solver = SolverKind::Ode23;
    apply(
        &mut model,
        Command::SetConfig {
            config: config.clone(),
        },
    )
    .unwrap();
    let out = write_slx_bytes(&model, Some(&imported.preserved)).unwrap();
    let old = read_package(&bytes).unwrap();
    let new = read_package(&out).unwrap();
    let back = read_slx_bytes(&out, "config").unwrap();
    eprintln!(
        "active={active}; before inactive equal {}; active changed {}; reopened {:?}",
        old.part(CONFIG).unwrap().data == new.part(CONFIG).unwrap().data,
        old.part(active).unwrap().data != new.part(active).unwrap().data,
        back.model.config
    );
    assert_eq!(back.model.config.stop_time, 1.75);
    assert_eq!(back.model.config.solver, SolverKind::Ode23);
    let result = simulate_model(&back.model).unwrap();
    assert_eq!(result.time.first(), Some(&0.0));
    assert_eq!(result.time.last(), Some(&1.75));
    assert_eq!(
        old.part(CONFIG).unwrap().data,
        new.part(CONFIG).unwrap().data
    );
    if active.ends_with(".json") {
        let expected = String::from_utf8(old.part(active).unwrap().data.clone())
            .unwrap()
            .replace("\"StopTime\":2", "\"StopTime\":1.75")
            .replace("\"SolverName\":\"ode45\"", "\"SolverName\":\"ode23\"");
        assert_eq!(new.part(active).unwrap().data, expected.as_bytes());
    } else {
        assert!(String::from_utf8_lossy(&new.part(active).unwrap().data)
            .contains("CustomMetadata\">keep-me"));
    }
}
#[test]
fn active_nonzero_xml_owner_receives_edits() {
    check_active(with_active_xml(), "simulink/configSet1.xml")
}
#[test]
fn active_json_owner_receives_edits() {
    check_active(with_active_json(), ACTIVE_JSON)
}
