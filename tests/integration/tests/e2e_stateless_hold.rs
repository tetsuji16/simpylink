//! #330: explicit discrete sampling and output hold for stateless blocks.
use sim_codegen_py::{generate, CodegenOptions};
use sim_core::diag::codes::{E_ALGEBRAIC_LOOP, E_UNSUPPORTED_FEATURE};
use sim_core::geom::Point;
use sim_core::ids::{BlockId, LineId};
use sim_core::library::new_block;
use sim_core::model::{Block, Line, Model, PortRef, SolverKind, System};
use sim_integration::e2e::{assert_close, simulate_model};
use sim_runner::{discover_python, RunnerConfig};

fn block(sid: u32, kind: &str, name: &str) -> Block {
    let mut b = new_block(&System::default(), kind, BlockId(sid), Point::new(0.0, 0.0))
        .unwrap_or_else(|e| panic!("{kind}: {e}"));
    b.name = name.into();
    b
}

fn line(id: u32, src: u32, dst: u32, dst_port: u32) -> Line {
    Line {
        id: LineId(id),
        src: PortRef {
            block: BlockId(src),
            port: 1,
        },
        points: vec![],
        dst: Some(PortRef {
            block: BlockId(dst),
            port: dst_port,
        }),
        branches: vec![],
        name: String::new(),
    }
}

fn ramp_model(sample_time: &str, stop: f64, output_step: f64) -> Model {
    let mut m = Model::new("ramp_sqrt_hold");
    m.config.stop_time = stop;
    m.config.output_step = output_step;
    let mut ramp = block(1, "Ramp", "Ramp");
    ramp.params.insert("slope".into(), "1".into());
    ramp.params.insert("start".into(), "0".into());
    ramp.params.insert("InitialOutput".into(), "0".into());
    let mut sqrt = block(2, "Sqrt", "Sqrt");
    sqrt.params.insert("Operator".into(), "sqrt".into());
    sqrt.params.insert("SampleTime".into(), sample_time.into());
    m.root.blocks = vec![ramp, sqrt, block(3, "Scope", "Scope")];
    m.root.lines = vec![line(1, 1, 2, 1), line(2, 2, 3, 1)];
    m
}

#[test]
fn ramp_sqrt_explicit_discrete_holds_between_hits_without_discrete_states() {
    let m = ramp_model("0.5", 0.5, 0.25);
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0.0, 0.25, 0.5]);
    assert_eq!(r.channels.len(), 1);
    assert_close(&r.channels[0].values, &[0.0, 0.0, 0.5_f64.sqrt()], 1e-12);
    let ir = sim_ir::compile(&m).unwrap().ir;
    let sqrt = ir.blocks.iter().find(|b| b.sid == BlockId(2)).unwrap();
    assert!(sqrt.held_output.is_some());
    assert!(sqrt.disc_state.is_none());
    assert!(sqrt.rate_index.is_some());
    assert_eq!(ir.num_disc_states, 0);
    assert_eq!(ir.num_held_outputs, 1);
    assert_eq!(ir.discrete_rates, vec![(0.5, 0.0)]);

    let code = generate(&ir, &CodegenOptions::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(&code.file_name);
    std::fs::write(&script, &code.source).unwrap();
    let env = discover_python(&RunnerConfig::default()).unwrap();
    let out = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-c")
        .arg(
            r#"
import numpy as np, runpy, sys
m=runpy.run_path(sys.argv[1])
assert m['NUM_DISC_STATES']==0
assert m['NUM_DISC_STORAGE']==1 and len(m['D0'])==1
x=np.array(m['X0'],dtype=float)
d=np.array(m['D0'],dtype=float)
assert m['compute_outputs'](0.25,x,d,0.25)['sqrt_2']==0.0
hits=m['major_time_points'](0.5)[0][2]
assert 0 in hits
y=m['compute_outputs'](0.5,x,d,0.5)
assert abs(y['sqrt_2']-0.5**0.5)<1e-12
updated=m['update_discrete_states'](0.5,x,d,y,hits)
assert abs(updated[0]-0.5**0.5)<1e-12
assert np.array_equal(d,np.array(m['D0']))
assert abs(m['compute_outputs'](0.75,x,updated,0.75)['sqrt_2']-0.5**0.5)<1e-12
assert np.array_equal(m['update_discrete_states'](0.75,x,updated,y,()),updated)
"#,
        )
        .arg(&script)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn nonzero_offset_requires_initial_hit_for_stateless_output() {
    let mut m = ramp_model("[0.5, 0.25]", 1.0, 0.25);
    let mut gain = block(2, "Gain", "Nonzero Gain");
    gain.params.insert("Gain".into(), "2".into());
    gain.params
        .insert("SampleTime".into(), "[0.5, 0.25]".into());
    m.root.blocks[0] = block(1, "Constant", "Constant");
    m.root.blocks[0].params.insert("Value".into(), "3".into());
    m.root.blocks[1] = gain;
    // If compilation accepts this unsupported initialization, execute the actual
    // generated Python and expose the invented value rather than a synthetic oracle.
    let failure = match sim_ir::compile(&m) {
        Err(failure) => failure,
        Ok(_) => {
            let r = simulate_model(&m).unwrap();
            panic!(
                "accepted pre-hit Gain with waveform {:?}",
                r.channels[0].values
            );
        }
    };
    assert!(failure.diagnostics.iter().any(|d| {
        d.code == E_UNSUPPORTED_FEATURE
            && d.message.contains("initial sample hit")
            && d.location.block == Some(BlockId(2))
    }));

    m.config.start_time = 0.25;
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0.25, 0.5, 0.75, 1.0]);
    assert_close(&r.channels[0].values, &[6.0, 6.0, 6.0, 6.0], 1e-12);

    let mut m = ramp_model("[0.5, 0.25]", 0.75, 0.25);
    m.config.start_time = 0.25;
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0.25, 0.5, 0.75]);
    assert_close(&r.channels[0].values, &[0.5, 0.5, 0.75_f64.sqrt()], 1e-12);
}

#[test]
fn independent_multiple_explicit_sample_rates_hold_separately() {
    let mut m = Model::new("two_rates");
    m.config.stop_time = 1.0;
    m.config.output_step = 0.25;
    let mut ramp_a = block(1, "Ramp", "RampA");
    ramp_a.params.insert("slope".into(), "1".into());
    let mut ramp_b = block(2, "Ramp", "RampB");
    ramp_b.params.insert("slope".into(), "1".into());
    let mut slow = block(3, "Sqrt", "Slow Sqrt");
    slow.params.insert("Operator".into(), "sqrt".into());
    slow.params.insert("SampleTime".into(), "0.5".into());
    let mut fast = block(4, "Sqrt", "Fast Sqrt");
    fast.params.insert("Operator".into(), "sqrt".into());
    fast.params.insert("SampleTime".into(), "0.25".into());
    let scope_a = block(5, "Scope", "ScopeA");
    let scope_b = block(6, "Scope", "ScopeB");
    m.root.blocks = vec![ramp_a, ramp_b, slow, fast, scope_a, scope_b];
    m.root.lines = vec![
        line(1, 1, 3, 1),
        line(2, 2, 4, 1),
        line(3, 3, 5, 1),
        line(4, 4, 6, 1),
    ];
    let ir = sim_ir::compile(&m).unwrap().ir;
    assert_eq!(ir.discrete_rates, vec![(0.25, 0.0), (0.5, 0.0)]);
    assert_eq!(ir.num_disc_states, 0);
    assert_eq!(ir.num_held_outputs, 2);
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0.0, 0.25, 0.5, 0.75, 1.0]);
    let s = 0.5_f64.sqrt();
    assert_close(&r.channels[0].values, &[0.0, 0.0, s, s, 1.0], 1e-12);
    assert_close(
        &r.channels[1].values,
        &[0.0, 0.5, s, 0.75_f64.sqrt(), 1.0],
        1e-12,
    );
}

#[test]
fn vector_sqrt_holds_elementwise_and_returns_detached_copies() {
    let mut m = Model::new("vector_sqrt_hold");
    m.config.stop_time = 0.5;
    m.config.output_step = 0.25;
    let ramp_a = block(1, "Ramp", "RampA");
    let mut ramp_b = block(2, "Ramp", "RampB");
    ramp_b.params.insert("slope".into(), "2".into());
    let mux = block(3, "Mux", "Mux");
    let mut sqrt = block(4, "Sqrt", "Sqrt");
    sqrt.params.insert("Operator".into(), "sqrt".into());
    sqrt.params.insert("SampleTime".into(), "0.5".into());
    let scope = block(5, "Scope", "Scope");
    m.root.blocks = vec![ramp_a, ramp_b, mux, sqrt, scope];
    m.root.lines = vec![
        line(1, 1, 3, 1),
        line(2, 2, 3, 2),
        line(3, 3, 4, 1),
        line(4, 4, 5, 1),
    ];
    let ir = sim_ir::compile(&m).unwrap().ir;
    let sqrt_block = ir.blocks.iter().find(|b| b.sid == BlockId(4)).unwrap();
    assert_eq!(sqrt_block.width, 2);
    assert_eq!(sqrt_block.held_output.as_ref().unwrap().len(), 2);
    assert!(sqrt_block.disc_state.is_none());
    assert_eq!(ir.num_disc_states, 0);
    assert_eq!(ir.num_held_outputs, 2);
    let var = ir
        .signals
        .iter()
        .find(|s| s.id == sqrt_block.outputs[0])
        .unwrap()
        .var_name
        .clone();
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0.0, 0.25, 0.5]);
    assert_eq!(r.channels.len(), 2);
    assert_close(&r.channels[0].values, &[0.0, 0.0, 0.5_f64.sqrt()], 1e-12);
    assert_close(&r.channels[1].values, &[0.0, 0.0, 1.0], 1e-12);

    let code = generate(&ir, &CodegenOptions::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(&code.file_name);
    std::fs::write(&script, &code.source).unwrap();
    let check = format!(
        r#"
import numpy as np, runpy, sys
m=runpy.run_path(sys.argv[1])
assert m['NUM_DISC_STATES']==0
assert m['NUM_DISC_STORAGE']==2 and len(m['D0'])==2
x=np.array(m['X0'],dtype=float)
d=np.array(m['D0'],dtype=float)
before=d.copy()
y=m['compute_outputs'](0.0,x,d,0.0)
assert np.array_equal(y['{var}'],[0.,0.])
y['{var}'][0]=999.
assert np.array_equal(d,before)
hits=m['major_time_points'](0.5)[0][2]
y=m['compute_outputs'](0.5,x,d,0.5)
want=np.sqrt(np.array([0.5,1.0]))
assert np.allclose(y['{var}'],want)
updated=m['update_discrete_states'](0.5,x,d,y,hits)
assert np.allclose(updated,want)
y['{var}'][0]=888.
assert np.array_equal(d,before)
z=m['compute_outputs'](0.75,x,updated,0.75)
assert np.allclose(z['{var}'],want)
z['{var}'][1]=777.
z2=m['compute_outputs'](0.75,x,updated,0.75)
assert np.allclose(z2['{var}'],want)
"#,
        var = var
    );
    let env = discover_python(&RunnerConfig::default()).unwrap();
    let out = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-c")
        .arg(check)
        .arg(&script)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn inherited_discrete_rate_reads_held_driver_and_continuous_rate_stays_live() {
    let mut m = ramp_model("0.5", 1.0, 0.25);
    let mut gain = block(4, "Gain", "Gain");
    gain.params.insert("Gain".into(), "2".into());
    gain.params.insert("SampleTime".into(), "-1".into());
    let scope = block(5, "Scope", "ScopeGain");
    m.root.blocks.push(gain);
    m.root.blocks.push(scope);
    m.root.lines.push(line(3, 2, 4, 1));
    m.root.lines.push(line(4, 4, 5, 1));
    let ir = sim_ir::compile(&m).unwrap().ir;
    let gain_block = ir.blocks.iter().find(|b| b.sid == BlockId(4)).unwrap();
    assert!(gain_block.held_output.is_none());
    assert_eq!(
        gain_block.sample_time,
        sim_ir::SampleTime::Discrete {
            period: 0.5,
            offset: 0.0
        }
    );
    let r = simulate_model(&m).unwrap();
    let s = 0.5_f64.sqrt();
    assert_close(&r.channels[0].values, &[0.0, 0.0, s, s, 1.0], 1e-12);
    assert_close(
        &r.channels[1].values,
        &[0.0, 0.0, 2.0 * s, 2.0 * s, 2.0],
        1e-12,
    );

    let mut continuous = ramp_model("0", 1.0, 0.25);
    continuous.name = "ramp_sqrt_continuous".into();
    let r = simulate_model(&continuous).unwrap();
    assert_close(
        &r.channels[0].values,
        &[0.0, 0.5, 0.5_f64.sqrt(), 0.75_f64.sqrt(), 1.0],
        1e-12,
    );
}

#[test]
fn discrete_gain_in_feedback_loop_integrates_held_output_in_both_solvers() {
    fn feedback(solver: SolverKind) -> Model {
        let mut m = Model::new("discrete_feedback_gain");
        m.config.stop_time = 1.0;
        m.config.output_step = 0.25;
        m.config.solver = solver;
        if solver == SolverKind::Ode4 {
            m.config.fixed_step = Some(0.25);
        }
        let mut integrator = block(1, "Integrator", "Integrator");
        integrator
            .params
            .insert("InitialCondition".into(), "1".into());
        let mut gain = block(2, "Gain", "Gain");
        gain.params.insert("Gain".into(), "1".into());
        gain.params.insert("SampleTime".into(), "0.5".into());
        m.root.blocks = vec![integrator, gain, block(3, "Scope", "Scope")];
        m.root.lines = vec![line(1, 1, 2, 1), line(2, 2, 1, 1), line(3, 1, 3, 1)];
        m
    }
    for solver in [SolverKind::Auto, SolverKind::Ode4] {
        let m = feedback(solver);
        let ir = sim_ir::compile(&m).unwrap().ir;
        let gain = ir.blocks.iter().find(|b| b.sid == BlockId(2)).unwrap();
        assert!(gain.held_output.is_some());
        assert_eq!(ir.num_disc_states, 0);
        let r = simulate_model(&m).unwrap();
        assert_eq!(r.time, vec![0.0, 0.25, 0.5, 0.75, 1.0]);
        assert_close(&r.channels[0].values, &[1.0, 1.25, 1.5, 1.875, 2.25], 1e-6);
    }
}

#[test]
fn discrete_stateless_direct_feedthrough_loop_is_still_rejected() {
    let mut m = Model::new("discrete_dtf_loop");
    m.config.stop_time = 1.0;
    m.config.output_step = 0.5;
    let constant = block(1, "Constant", "Constant");
    let mut sum = block(2, "Sum", "Sum");
    sum.params.insert("Inputs".into(), "++".into());
    let mut gain = block(3, "Gain", "Gain");
    gain.params.insert("Gain".into(), "1".into());
    gain.params.insert("SampleTime".into(), "0.5".into());
    m.root.blocks = vec![constant, sum, gain, block(4, "Scope", "Scope")];
    m.root.lines = vec![
        line(1, 1, 2, 1),
        line(2, 2, 3, 1),
        line(3, 3, 2, 2),
        line(4, 3, 4, 1),
    ];
    let failure = sim_ir::compile(&m).unwrap_err();
    assert!(
        failure.diagnostics.iter().any(|d| {
            d.code == E_ALGEBRAIC_LOOP
                && d.message.contains("Sum(2)")
                && d.message.contains("Gain(3)")
        }),
        "{:?}",
        failure.diagnostics
    );
}

#[test]
fn explicit_constant_sample_time_on_other_stateless_direct_feedthrough_is_rejected() {
    let mut m = ramp_model("inf", 0.5, 0.25);
    m.root.blocks[1].block_type = "Gain".into();
    m.root.blocks[1].name = "Gain".into();
    m.root.blocks[1].params.clear();
    m.root.blocks[1].params.insert("Gain".into(), "2".into());
    m.root.blocks[1]
        .params
        .insert("SampleTime".into(), "inf".into());
    let failure = sim_ir::compile(&m).unwrap_err();
    assert!(
        failure
            .diagnostics
            .iter()
            .any(|d| d.code == E_UNSUPPORTED_FEATURE
                && d.message.contains("SampleTime")
                && d.location.block == Some(BlockId(2))),
        "{:?}",
        failure.diagnostics
    );
}

#[test]
fn step_explicit_discrete_samples_source_changes_on_hits() {
    let mut m = Model::new("step_hold");
    m.config.stop_time = 1.0;
    m.config.output_step = 0.25;
    let mut step = block(1, "Step", "Step");
    step.params.insert("Time".into(), "0.25".into());
    step.params.insert("Before".into(), "0".into());
    step.params.insert("After".into(), "1".into());
    step.params.insert("SampleTime".into(), "0.5".into());
    m.root.blocks = vec![step, block(2, "Scope", "Scope")];
    m.root.lines = vec![line(1, 1, 2, 1)];
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0.0, 0.25, 0.5, 0.75, 1.0]);
    assert_close(&r.channels[0].values, &[0.0, 0.0, 1.0, 1.0, 1.0], 1e-12);
}

#[test]
fn slx_round_trip_preserves_explicit_discrete_timing_for_math_block() {
    let mut m = Model::new("ramp_math_hold");
    m.config.stop_time = 0.5;
    m.config.output_step = 0.25;
    let mut math = block(2, "Math", "Math");
    math.params.insert("Operator".into(), "square".into());
    math.params.insert("SampleTime".into(), "0.5".into());
    m.root.blocks = vec![block(1, "Ramp", "Ramp"), math, block(3, "Scope", "Scope")];
    m.root.lines = vec![line(1, 1, 2, 1), line(2, 2, 3, 1)];
    let expected = {
        let r = simulate_model(&m).unwrap();
        r.channels[0].values.clone()
    };
    assert_close(&expected, &[0.0, 0.0, 0.25], 1e-12);
    let bytes = sim_slx::write_slx_bytes(&m, None).unwrap();
    let imported = sim_slx::read_slx_bytes(&bytes, "ramp_math_hold").unwrap();
    for preserved in [Some(&imported.preserved), None] {
        let bytes = sim_slx::write_slx_bytes(&imported.model, preserved).unwrap();
        let mut reopened = sim_slx::read_slx_bytes(&bytes, "ramp_math_hold")
            .unwrap()
            .model;
        assert_eq!(
            reopened
                .root
                .block(BlockId(2))
                .unwrap()
                .params
                .get("SampleTime")
                .map(String::as_str),
            Some("0.5")
        );
        reopened.config.stop_time = 0.5;
        reopened.config.output_step = 0.25;
        let r = simulate_model(&reopened).unwrap();
        assert_eq!(r.time, vec![0.0, 0.25, 0.5]);
        assert_close(&r.channels[0].values, &expected, 1e-12);
    }
}
