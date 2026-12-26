//! Preserve authored FixedStep expressions evaluated during path-based import (#359).
use sim_core::edit::{apply, Command};
use sim_core::model::SolverKind;
use sim_integration::{e2e::simulate_model, load_fixture};
use sim_slx::opc::{read_package, write_package};
use sim_slx::{read_slx, read_slx_bytes, write_slx_bytes};

const CONFIG: &str = "simulink/configSet0.xml";
const JSON_CONFIG: &str = "simulink/configSet0.json";
const MODEL: &str = "simulink/blockdiagram.xml";

fn fixture(json: bool) -> Vec<u8> {
    let mut model = load_fixture("first_order_lag");
    model.config.solver = SolverKind::Ode1;
    model.config.fixed_step = Some(0.125);
    model.config.stop_time = 1.0;
    let mut pkg = read_package(&write_slx_bytes(&model, None).unwrap()).unwrap();
    let xml = String::from_utf8(pkg.part(CONFIG).unwrap().data.clone()).unwrap();
    assert!(xml.contains("<P Name=\"FixedStep\">0.125</P>"), "{xml}");
    if json {
        pkg.parts
            .retain(|p| p.name != CONFIG && p.name != "simulink/configSetInfo.xml");
        pkg.set_part(JSON_CONFIG,br#"{"_object_class":"Simulink.ConfigSet","_properties":{"Components":{"_elements":[{"_object_class":"Simulink.SolverCC","_properties":{"StartTime":0,"StopTime":1,"SolverName":"ode1","FixedStep":"Ts","Keep":123456789012345678901234567890}}]}}}"#.to_vec());
    } else {
        pkg.set_part(
            CONFIG,
            xml.replace(
                "<P Name=\"FixedStep\">0.125</P>",
                "<P Name=\"FixedStep\">Ts</P><P Name=\"Keep\">unchanged</P>",
            )
            .into_bytes(),
        );
    }
    let bd = String::from_utf8(pkg.part(MODEL).unwrap().data.clone()).unwrap();
    let edited = bd.replace("</Model>", "<P Name=\"PreLoadFcn\">setup</P></Model>");
    assert_ne!(edited, bd);
    pkg.set_part(MODEL, edited.into_bytes());
    write_package(&pkg).unwrap()
}

fn config_bytes(bytes: &[u8], json: bool) -> Vec<u8> {
    read_package(bytes)
        .unwrap()
        .part(if json { JSON_CONFIG } else { CONFIG })
        .unwrap()
        .data
        .clone()
}

fn assert_euler(model: &sim_core::model::Model, h: f64, n: i32) {
    assert_eq!(model.config.fixed_step, Some(h));
    // Use one output interval to isolate the fixed solver subdivisions from the
    // importer's independently inferred (non-persisted) output grid.
    let mut run = model.clone();
    run.config.output_step = run.config.stop_time;
    let output = simulate_model(&run).unwrap();
    assert_eq!(output.time.first(), Some(&0.0));
    assert_eq!(output.time.last(), Some(&(h * f64::from(n))));
    let actual = *output.channels[0].values.last().unwrap();
    let expected = 1.0 - (1.0 - h).powi(n);
    assert!(
        (actual - expected).abs() < 1e-12,
        "actual={actual} expected={expected}"
    );
}

fn check(json: bool, edit: &str) {
    let d = tempfile::tempdir().unwrap();
    let source = d.path().join("original.slx");
    let script = d.path().join("setup.m");
    let bytes = fixture(json);
    std::fs::write(&source, &bytes).unwrap();
    std::fs::write(&script, "Ts = 0.125;\n").unwrap();
    let imported = read_slx(&source).unwrap();
    assert!(
        imported.report.warnings.is_empty(),
        "{:?}",
        imported.report.warnings
    );
    assert_euler(&imported.model, 0.125, 8);
    assert_eq!(
        read_slx_bytes(&bytes, "original")
            .unwrap()
            .model
            .config
            .fixed_step,
        None
    );
    let mut m = imported.model.clone();
    let mut cfg = m.config.clone();
    match edit {
        "none" => {}
        "stop" => cfg.stop_time = 0.5,
        "solver" => cfg.solver = SolverKind::Ode2,
        "step" => cfg.fixed_step = Some(0.5),
        _ => unreachable!(),
    }
    apply(&mut m, Command::SetConfig { config: cfg }).unwrap();
    let out = write_slx_bytes(&m, Some(&imported.preserved)).unwrap();
    let raw = config_bytes(&out, json);
    let raw_txt = String::from_utf8(raw.clone()).unwrap();
    let original = config_bytes(&bytes, json);
    if edit == "none" {
        assert_eq!(raw, original, "no-op config changed: {raw_txt}");
        assert_eq!(out, bytes, "authored no-op archive changed");
    }
    assert!(raw_txt.contains(if json {
        "123456789012345678901234567890"
    } else {
        "unchanged"
    }));
    let expected_step = match (json, edit == "step") {
        (true, true) => r#""FixedStep":"0.5""#,
        (true, false) => r#""FixedStep":"Ts""#,
        (false, true) => "<P Name=\"FixedStep\">0.5</P>",
        (false, false) => "<P Name=\"FixedStep\">Ts</P>",
    };
    assert!(
        raw_txt.contains(expected_step),
        "{edit} changed expression: {raw_txt}"
    );
    assert_eq!(std::fs::read(&script).unwrap(), b"Ts = 0.125;\n");
    // A later script edit is observed when the saved model reopens if the authored
    // expression was retained. An explicit numeric override must instead stay fixed.
    std::fs::write(&script, "Ts = 0.25;\n").unwrap();
    let target = d.path().join("saved.slx");
    std::fs::write(&target, &out).unwrap();
    let back = read_slx(&target).unwrap();
    if edit == "solver" {
        assert_eq!(back.model.config.solver, SolverKind::Ode2);
        assert_eq!(back.model.config.fixed_step, Some(0.25));
        let mut run = back.model.clone();
        run.config.output_step = run.config.stop_time;
        let output = simulate_model(&run).unwrap();
        let expected = 1.0_f64 - (1.0_f64 - 0.25 + 0.25 * 0.25 / 2.0).powi(4);
        assert_eq!(output.time.last(), Some(&1.0));
        assert!((output.channels[0].values.last().unwrap() - expected).abs() < 1e-12);
    } else {
        let (h, n) = match edit {
            "stop" => (0.25, 2),
            "step" => (0.5, 2),
            _ => (0.25, 4),
        };
        assert_euler(&back.model, h, n);
    }
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
}

#[test]
fn xml_no_edit_preserves_expression_and_observes_later_script_value() {
    check(false, "none");
}
#[test]
fn json_no_edit_preserves_expression_and_observes_later_script_value() {
    check(true, "none");
}
#[test]
fn xml_stop_edit_does_not_replace_expression() {
    check(false, "stop");
}
#[test]
fn json_stop_edit_does_not_replace_expression() {
    check(true, "stop");
}
#[test]
fn xml_fixed_solver_edit_does_not_replace_expression() {
    check(false, "solver");
}
#[test]
fn json_fixed_solver_edit_does_not_replace_expression() {
    check(true, "solver");
}
#[test]
fn xml_explicit_step_edit_replaces_expression_and_keeps_numeric_override() {
    check(false, "step");
}
#[test]
fn json_explicit_step_edit_replaces_expression_and_keeps_numeric_override() {
    check(true, "step");
}
