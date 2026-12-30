//! Preserve callback-evaluated FixedStep expressions on preserved SLX export (#359).
use sim_core::edit::{apply, Command};
use sim_core::model::SolverKind;
use sim_integration::{e2e::simulate_model, load_fixture};
use sim_slx::opc::{read_package, write_package};
use sim_slx::{read_slx, read_slx_bytes, write_slx_bytes};

const CONFIG_XML: &str = "simulink/configSet0.xml";
const CONFIG_JSON: &str = "simulink/configSet0.json";
const BLOCK_DIAGRAM: &str = "simulink/blockdiagram.xml";
const CONFIG_INFO_XML: &str = "simulink/configSetInfo.xml";

/// Builds a model whose FixedStep is authored as `Ts` and resolved by `setup.m`.
fn package_with_expression(json: bool) -> Vec<u8> {
    let mut model = load_fixture("first_order_lag");
    model.config.solver = SolverKind::Ode1;
    model.config.fixed_step = Some(0.125);
    model.config.stop_time = 1.0;
    let mut package = read_package(&write_slx_bytes(&model, None).unwrap()).unwrap();
    let xml = String::from_utf8(package.part(CONFIG_XML).unwrap().data.clone()).unwrap();
    assert!(xml.contains("<P Name=\"FixedStep\">0.125</P>"), "{xml}");
    if json {
        package
            .parts
            .retain(|p| p.name != CONFIG_XML && p.name != CONFIG_INFO_XML);
        package.set_part(
            CONFIG_JSON,
            br#"{"_object_class":"Simulink.ConfigSet","_properties":{"Components":{"_elements":[{"_object_class":"Simulink.SolverCC","_properties":{"StartTime":0,"StopTime":1,"SolverName":"ode1","FixedStep":"Ts","Keep":123456789012345678901234567890}}]}}}"#
                .to_vec(),
        );
    } else {
        package.set_part(
            CONFIG_XML,
            xml.replace(
                "<P Name=\"FixedStep\">0.125</P>",
                "<P Name=\"FixedStep\">Ts</P><P Name=\"Keep\">unchanged</P>",
            )
            .into_bytes(),
        );
    }
    let model_xml = String::from_utf8(package.part(BLOCK_DIAGRAM).unwrap().data.clone()).unwrap();
    let with_callback = model_xml.replace("</Model>", "<P Name=\"PreLoadFcn\">setup</P></Model>");
    assert_ne!(with_callback, model_xml);
    package.set_part(BLOCK_DIAGRAM, with_callback.into_bytes());
    write_package(&package).unwrap()
}

fn config_part(bytes: &[u8], json: bool) -> Vec<u8> {
    read_package(bytes)
        .unwrap()
        .part(if json { CONFIG_JSON } else { CONFIG_XML })
        .unwrap()
        .data
        .clone()
}

fn assert_euler_output(model: &sim_core::model::Model, expected_step: f64, steps: i32) {
    assert_eq!(model.config.fixed_step, Some(expected_step));
    // One output interval isolates solver subdivisions from the importer's grid.
    let mut run = model.clone();
    run.config.output_step = run.config.stop_time;
    let output = simulate_model(&run).unwrap();
    assert_eq!(output.time.first(), Some(&0.0));
    assert_eq!(
        output.time.last(),
        Some(&(expected_step * f64::from(steps)))
    );
    let actual = *output.channels[0].values.last().unwrap();
    let expected = 1.0 - (1.0 - expected_step).powi(steps);
    assert!(
        (actual - expected).abs() < 1e-12,
        "actual={actual} expected={expected}"
    );
}

fn check_case(json: bool, edit: &str) {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("original.slx");
    let script = dir.path().join("setup.m");
    let original = package_with_expression(json);
    std::fs::write(&source, &original).unwrap();
    std::fs::write(&script, "Ts = 0.125;\n").unwrap();

    let imported = read_slx(&source).unwrap();
    assert!(
        imported.report.warnings.is_empty(),
        "{:?}",
        imported.report.warnings
    );
    assert_eq!(imported.model.config.solver, SolverKind::Ode1);
    assert_eq!(imported.model.config.fixed_step, Some(0.125));

    let mut edited = imported.model.clone();
    let mut config = edited.config.clone();
    match edit {
        "none" => {}
        "stop" => config.stop_time = 0.5,
        "solver" => config.solver = SolverKind::Ode2,
        "step" => config.fixed_step = Some(0.5),
        other => panic!("unknown edit {other}"),
    }
    if edit != "none" {
        apply(&mut edited, Command::SetConfig { config }).unwrap();
    }

    let saved = write_slx_bytes(&edited, Some(&imported.preserved)).unwrap();
    let raw = config_part(&saved, json);
    let raw_text = String::from_utf8(raw.clone()).unwrap();
    if edit == "none" {
        assert_eq!(raw, config_part(&original, json), "no-op config changed");
        assert_eq!(saved, original, "no-op archive changed");
    }
    let marker = if json {
        "123456789012345678901234567890"
    } else {
        "unchanged"
    };
    assert!(raw_text.contains(marker), "metadata lost: {raw_text}");
    let expected_expression = match (json, edit == "step") {
        (true, true) => r#""FixedStep":"0.5""#,
        (true, false) => r#""FixedStep":"Ts""#,
        (false, true) => "<P Name=\"FixedStep\">0.5</P>",
        (false, false) => "<P Name=\"FixedStep\">Ts</P>",
    };
    assert!(
        raw_text.contains(expected_expression),
        "{edit} produced {raw_text}"
    );
    assert_eq!(std::fs::read(&script).unwrap(), b"Ts = 0.125;\n");

    // Reopening observes a later script change only when the expression survived.
    std::fs::write(&script, "Ts = 0.25;\n").unwrap();
    let target = dir.path().join("saved.slx");
    std::fs::write(&target, &saved).unwrap();
    let reopened = read_slx(&target).unwrap();
    match edit {
        "solver" => {
            assert_eq!(reopened.model.config.solver, SolverKind::Ode2);
            assert_eq!(reopened.model.config.fixed_step, Some(0.25));
            let mut run = reopened.model.clone();
            run.config.output_step = run.config.stop_time;
            let output = simulate_model(&run).unwrap();
            let expected = 1.0_f64 - (1.0_f64 - 0.25 + 0.25 * 0.25 / 2.0).powi(4);
            assert_eq!(output.time.last(), Some(&1.0));
            assert!((*output.channels[0].values.last().unwrap() - expected).abs() < 1e-12);
        }
        "stop" => assert_euler_output(&reopened.model, 0.25, 2),
        "step" => assert_euler_output(&reopened.model, 0.5, 2),
        _ => assert_euler_output(&reopened.model, 0.25, 4),
    }
    assert_eq!(std::fs::read(&source).unwrap(), original);
}

#[test]
fn xml_untouched_export_keeps_expression() {
    check_case(false, "none");
}

#[test]
fn json_untouched_export_keeps_expression() {
    check_case(true, "none");
}

#[test]
fn xml_other_field_edit_keeps_expression() {
    check_case(false, "stop");
}

#[test]
fn json_other_field_edit_keeps_expression() {
    check_case(true, "stop");
}

#[test]
fn xml_fixed_method_switch_keeps_expression() {
    check_case(false, "solver");
}

#[test]
fn json_fixed_method_switch_keeps_expression() {
    check_case(true, "solver");
}

#[test]
fn xml_explicit_step_edit_replaces_expression() {
    check_case(false, "step");
}

#[test]
fn json_explicit_step_edit_replaces_expression() {
    check_case(true, "step");
}

#[test]
fn literal_numeric_and_auto_steps_are_not_rewritten_without_edits() {
    for solver in [SolverKind::Ode1, SolverKind::Ode45] {
        for step in [Some(0.125), None] {
            let mut model = load_fixture("first_order_lag");
            model.config.solver = solver;
            model.config.fixed_step = step;
            let bytes = write_slx_bytes(&model, None).unwrap();
            let imported = read_slx_bytes(&bytes, "literal").unwrap();
            let unchanged = write_slx_bytes(&imported.model, Some(&imported.preserved)).unwrap();
            assert_eq!(unchanged, bytes);
            let expected = if solver.is_fixed_step() { step } else { None };
            assert_eq!(imported.model.config.fixed_step, expected);
        }
    }
}
