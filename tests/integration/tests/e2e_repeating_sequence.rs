//! #325: independent periodic scalar waveform and integration oracles.
use sim_core::model::{Model, SolverKind};
use sim_integration::{
    e2e::{assert_close, simulate_model},
    load_fixture,
};

fn model(times: &str, values: &str) -> Model {
    let mut m = load_fixture("pulse_ramp");
    m.root.blocks.retain(|b| [1, 2, 5].contains(&b.sid.0));
    m.root
        .lines
        .retain(|l| l.src.block.0 != 3 && l.src.block.0 != 4);
    let b = &mut m.root.blocks[0];
    b.block_type = "RepeatingSequence".into();
    b.name = "Repeating Sequence".into();
    b.params.clear();
    b.params.insert("rep_seq_t".into(), times.into());
    b.params.insert("rep_seq_y".into(), values.into());
    m.root
        .blocks
        .iter_mut()
        .find(|b| b.sid.0 == 5)
        .unwrap()
        .params
        .insert("NumInputPorts".into(), "2".into());
    m.config.stop_time = 1.5;
    m.config.output_step = 0.125;
    m
}
#[test]
fn actual_waveform_and_integral_adaptive_and_rk4() {
    for solver in [SolverKind::Auto, SolverKind::Ode4] {
        let mut m = model("[0 .25 .75]", "[1 3 -1]");
        m.config.solver = solver;
        if solver == SolverKind::Ode4 {
            m.config.fixed_step = Some(0.125);
        }
        let r = simulate_model(&m).unwrap();
        assert_eq!(
            r.time,
            (0..=12).map(|i| f64::from(i) / 8.0).collect::<Vec<_>>()
        );
        assert_close(
            &r.channels[0].values,
            &[1., 2., 3., 2., 1., 0., 1., 2., 3., 2., 1., 0., 1.],
            0.0,
        );
        assert_close(
            &[r.channels[1].values[6], r.channels[1].values[12]],
            &[1.0, 2.0],
            1e-9,
        );
    }
}
#[test]
fn decimal_wrap_not_on_output_grid_and_workspace_column_vectors() {
    let mut m = model("knots", "values");
    m.variables.insert("knots".into(), "[0; .1; .3]".into());
    m.variables.insert("values".into(), "[0; 2; 0]".into());
    m.config.stop_time = 0.6;
    m.config.output_step = 0.2;
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0., 0.2, 0.4, 0.6]);
    assert_close(&r.channels[0].values, &[0., 1., 2., 0.], 1e-12);
    assert_close(&[r.channels[1].values[3]], &[0.6], 1e-9);
    let ir = sim_ir::compile(&m).unwrap().ir;
    assert_eq!(ir.breakpoints, vec![0.1, 0.3, 0.4, 0.6]);
}
#[test]
fn exact_reset_and_solver_left_limit_and_adjacent_floats() {
    let m = model("[0 .25 .75]", "[1 3 -1]");
    let code =
        sim_codegen_py::generate(&sim_ir::compile(&m).unwrap().ir, &Default::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(&code.file_name);
    std::fs::write(&script, &code.source).unwrap();
    let env = sim_runner::discover_python(&Default::default()).unwrap();
    let out = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-c")
        .arg(
            r#"
import math, runpy, sys
m=runpy.run_path(sys.argv[1])
f=m['compute_outputs']
value=lambda t,s: f(t,[0.],[],s)['repeating_sequence_1']
assert value(.75,.5)==-1.
assert value(.75,.75)==1.
before=math.nextafter(.75,-math.inf)
after=math.nextafter(.75,math.inf)
assert -1.0 < value(before,before) < -0.999999999999
assert 1.0 < value(after,after) < 1.000000000001
"#,
        )
        .arg(script)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
#[test]
fn invalid_shape_origin_nonfinite_count_and_unrepresentable_are_diagnosed() {
    for (t, y) in [
        ("[0]", "[1]"),
        ("[0 .25]", "[1 2 3]"),
        ("[0 0]", "[1 2]"),
        ("[1 2]", "[1 2]"),
        ("[0 2; 3 4]", "[1 2 3 4]"),
        ("[0 Inf]", "[1 2]"),
        ("[0 1]", "[1 NaN]"),
        ("[0 1e-20 1]", "[1 2 3]"),
        ("[0 1e-6]", "[0 1]"),
    ] {
        let m = model(t, y);
        assert!(sim_ir::compile(&m).is_err(), "{t} / {y}");
    }
    let mut m = model("[0 2]", "[0 2]");
    m.config.start_time = 0.125;
    assert!(sim_ir::compile(&m).is_err());
}
#[test]
fn default_values_and_extreme_affine_interpolation() {
    let mut m = model("[0 2]", "[0 2]");
    m.config.stop_time = 4.;
    m.config.output_step = 1.;
    assert_close(
        &simulate_model(&m).unwrap().channels[0].values,
        &[0., 1., 0., 1., 0.],
        0.,
    );
    let mut m = model("[0 1]", "[-1e308 1e308]");
    m.root.blocks.retain(|b| b.sid.0 != 2);
    m.root.lines.retain(|l| l.id.0 == 1);
    m.root.lines[0].branches.clear();
    m.root.blocks[1]
        .params
        .insert("NumInputPorts".into(), "1".into());
    m.config.stop_time = 1.;
    m.config.output_step = 0.5;
    assert_close(
        &simulate_model(&m).unwrap().channels[0].values,
        &[-1e308, 0., -1e308],
        0.,
    );
}

#[test]
fn canonical_narrow_grid_uses_exact_decimal_interpolation() {
    // Three distinct binary64 floats represent unequal decimal distances:
    // [0.3, 0.30000000000000004, 0.3000000000000001]. The middle
    // output is 4/10, not the 1/2 implied by float spacing.
    let mut m = model("[0 .3 .3000000000000001]", "[0 0 10]");
    m.root.blocks.retain(|b| b.sid.0 != 2);
    m.root.lines.retain(|l| l.id.0 == 1);
    m.root.lines[0].branches.clear();
    m.root.blocks[1]
        .params
        .insert("NumInputPorts".into(), "1".into());
    m.config.stop_time = 0.3000000000000001;
    m.config.output_step = 0.30000000000000004;
    let result = simulate_model(&m).unwrap();
    assert_eq!(
        result.time,
        vec![0.0, 0.30000000000000004, 0.3000000000000001]
    );
    assert_close(&result.channels[0].values, &[0.0, 4.0, 0.0], 0.0);
}

#[test]
fn shared_exact_endpoint_map_with_transport_delay_at_period_reset() {
    let mut m = model("[0 .25 .75]", "[1 3 -1]");
    let delay = m.root.blocks.iter_mut().find(|b| b.sid.0 == 2).unwrap();
    delay.block_type = "TransportDelay".into();
    delay.name = "Delay".into();
    delay.params.clear();
    delay.params.insert("DelayTime".into(), "0.125".into());
    delay.params.insert("InitialOutput".into(), "-7".into());
    let result = simulate_model(&m).unwrap();
    assert_close(
        &result.channels[0].values,
        &[1., 2., 3., 2., 1., 0., 1., 2., 3., 2., 1., 0., 1.],
        0.,
    );
    assert_close(
        &result.channels[1].values,
        &[-7., 1., 2., 3., 2., 1., 0., 1., 2., 3., 2., 1., 0.],
        0.,
    );
}

#[test]
fn imported_nested_mask_reports_unsupported_rather_than_default_waveform() {
    use sim_slx::opc::{read_package, write_package};
    let m = model("[0 .25 .75]", "[1 3 -1]");
    let bytes = sim_slx::write_slx_bytes(&m, None).unwrap();
    let mut imported = sim_slx::read_slx_bytes(&bytes, "source").unwrap();
    assert_eq!(imported.model.config.stop_time, 1.5);
    // SLX import infers its output grid; compare the waveform on the explicitly
    // requested oracle grid, not on an assumed native grid roundtrip.
    imported.model.config.output_step = 0.125;
    let result = simulate_model(&imported.model).unwrap();
    assert_close(
        &result.channels[0].values,
        &[1., 2., 3., 2., 1., 0., 1., 2., 3., 2., 1., 0., 1.],
        0.,
    );
    let mut package = read_package(&bytes).unwrap();
    let part = package
        .parts
        .iter_mut()
        .find(|p| p.name.ends_with("system_root.xml"))
        .unwrap();
    let text = String::from_utf8(part.data.clone()).unwrap();
    let nested = text.replace("[0 .25 .75]</P>", "[0 .25 .75]<Cell>unknown</Cell></P>");
    assert_ne!(nested, text);
    part.data = nested.into_bytes();
    let imported = sim_slx::read_slx_bytes(&write_package(&package).unwrap(), "source").unwrap();
    let error = sim_ir::compile(&imported.model).expect_err("unsupported nested parameter");
    assert!(error
        .diagnostics
        .iter()
        .any(|d| d.code == "E_UNSUPPORTED_FEATURE" && d.message.contains("masked XML")));
}

#[test]
fn direct_slx_instance_owner_edit_changes_reopened_generated_waveform() {
    use sim_slx::opc::{read_package, write_package};
    let m = model("[0 .25 .75]", "[1 3 -1]");
    let bytes = sim_slx::write_slx_bytes(&m, None).unwrap();
    let mut package = read_package(&bytes).unwrap();
    let part = package
        .parts
        .iter_mut()
        .find(|p| p.name.ends_with("system_root.xml"))
        .unwrap();
    let text = String::from_utf8(part.data.clone()).unwrap();
    let direct = text
        .replace("BlockType=\"Reference\"", "BlockType=\"RepeatingSequence\"")
        .replace(
            "<InstanceData>",
            "<P Name=\"rep_seq_y\">[20 30 40]</P><InstanceData>",
        );
    assert_ne!(direct, text);
    part.data = direct.into_bytes();
    let mut imported =
        sim_slx::read_slx_bytes(&write_package(&package).unwrap(), "source").unwrap();
    let source = imported
        .model
        .root
        .blocks
        .iter_mut()
        .find(|b| b.block_type == "RepeatingSequence")
        .unwrap();
    assert_eq!(source.params["rep_seq_y"], "[1 3 -1]");
    source.params.insert("rep_seq_y".into(), "[2 6 -2]".into());
    let saved = sim_slx::write_slx_bytes(&imported.model, Some(&imported.preserved)).unwrap();
    let mut reopened = sim_slx::read_slx_bytes(&saved, "source").unwrap();
    reopened.model.config.output_step = 0.125;
    let result = simulate_model(&reopened.model).unwrap();
    assert_close(
        &result.channels[0].values,
        &[2., 4., 6., 4., 2., 0., 2., 4., 6., 4., 2., 0., 2.],
        0.,
    );
}
