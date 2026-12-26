use sim_core::{
    ids::{BlockId, LineId},
    library::fill_default_params,
    model::{Model, PortRef, SolverKind},
};
use sim_integration::{e2e::simulate_model, load_fixture};

fn model(kind: &str, params: &[(&str, &str)], solver: SolverKind) -> Model {
    let mut m = load_fixture("zoh_integrator");
    m.root.blocks[0].block_type = "Constant".into();
    m.root.blocks[0].name = "Constant".into();
    m.root.blocks[0].params.clear();
    m.root.blocks[0].params.insert("Value".into(), "5".into());
    fill_default_params(&mut m.root.blocks[0]);
    m.root.blocks[1]
        .params
        .insert("SampleTime".into(), "1".into());
    let mut state = m.root.blocks[1].clone();
    state.sid = BlockId(5);
    state.name = kind.into();
    state.block_type = kind.into();
    state.params.clear();
    for (k, v) in params {
        state.params.insert((*k).into(), (*v).into());
    }
    fill_default_params(&mut state);
    m.root.blocks.push(state);
    let mut wire = m.root.lines[1].clone();
    wire.id = LineId(5);
    wire.dst = Some(PortRef {
        block: BlockId(5),
        port: 1,
    });
    m.root.lines[1].src.block = BlockId(5);
    m.root.lines[3].src.block = BlockId(5);
    m.root.lines.push(wire);
    m.next_sid = 6;
    m.next_line_id = 6;
    m.config.solver = solver;
    m.config.fixed_step = solver.is_fixed_step().then_some(0.5);
    m.config.output_step = 0.5;
    m
}

#[test]
fn valid_discrete_family_hold_outputs_and_solver_stages() {
    type Case = (
        &'static str,
        &'static [(&'static str, &'static str)],
        [f64; 5],
        [f64; 5],
    );
    let cases: [Case; 5] = [
        (
            "UnitDelay",
            &[("InitialCondition", "-3"), ("SampleTime", "1")],
            [-3., -3., 5., 5., 5.],
            [0., -1.5, -3., -0.5, 2.],
        ),
        (
            "DiscreteIntegrator",
            &[
                ("InitialCondition", "-3"),
                ("SampleTime", "1"),
                ("gainval", "1"),
            ],
            [-3., -3., 2., 2., 7.],
            [0., -1.5, -3., -2., -1.],
        ),
        (
            "Delay",
            &[
                ("InitialCondition", "-3"),
                ("SampleTime", "1"),
                ("DelayLength", "2"),
            ],
            [-3., -3., -3., -3., 5.],
            [0., -1.5, -3., -4.5, -6.],
        ),
        (
            "DiscreteTransferFcn",
            &[
                ("Numerator", "[1]"),
                ("Denominator", "[1 0]"),
                ("InitialStates", "-3"),
                ("SampleTime", "1"),
            ],
            [-3., -3., 5., 5., 5.],
            [0., -1.5, -3., -0.5, 2.],
        ),
        (
            "DiscreteTransferFcn",
            &[
                ("Numerator", "[1 1]"),
                ("Denominator", "[1 0]"),
                ("InitialStates", "-3"),
                ("SampleTime", "1"),
            ],
            [2., 2., 10., 10., 10.],
            [0., 1., 2., 7., 12.],
        ),
    ];
    let mut failed = Vec::new();
    for (kind, params, y, x) in cases {
        for solver in [SolverKind::Auto, SolverKind::Ode4] {
            let m = model(kind, params, solver);
            match simulate_model(&m) {
                Ok(r) => {
                    assert_eq!(r.time, vec![0., 0.5, 1., 1.5, 2.]);
                    let got_y = &r.channels[1].values;
                    let got_x = &r.channels[0].values;
                    let ok = got_y.len() == y.len()
                        && got_x.len() == x.len()
                        && got_y.iter().zip(y).all(|(a, b)| (a - b).abs() < 1e-8)
                        && got_x.iter().zip(x).all(|(a, b)| (a - b).abs() < 1e-8);
                    println!("{kind} {solver:?}: output={got_y:?}, integral={got_x:?}; expected {y:?}, {x:?}");
                    if !ok {
                        failed.push(format!("{kind} {solver:?}"));
                    }
                }
                Err(e) => failed.push(format!("{kind} {solver:?}: compile/run {e}")),
            }
        }
    }
    assert!(failed.is_empty(), "mismatches: {failed:?}");
}

fn assert_yx(m: &Model, y: &[f64], x: &[f64]) {
    let r = simulate_model(m).unwrap();
    let times: Vec<_> = (0..y.len())
        .map(|i| m.config.start_time + i as f64 * m.config.output_step)
        .collect();
    sim_integration::e2e::assert_close(&r.time, &times, 1e-12);
    println!(
        "{} {:?}: output={:?}, integral={:?}",
        m.name, m.config.solver, r.channels[1].values, r.channels[0].values
    );
    sim_integration::e2e::assert_close(&r.channels[1].values, y, 1e-9);
    sim_integration::e2e::assert_close(&r.channels[0].values, x, 1e-8);
}

#[test]
fn offset_no_hit_keeps_initial_output_and_integral() {
    let mut m = model(
        "UnitDelay",
        &[("InitialCondition", "-3"), ("SampleTime", "[1 .75]")],
        SolverKind::Ode4,
    );
    m.name = "offset_no_hit".into();
    m.root.blocks[1]
        .params
        .insert("SampleTime".into(), "[1 .75]".into());
    m.config.stop_time = 0.5;
    m.config.output_step = 0.25;
    m.config.fixed_step = Some(0.25);
    assert_yx(&m, &[-3., -3., -3.], &[0., -0.75, -1.5]);
}
#[test]
fn offset_and_unrelated_rate_do_not_expose_pending_state() {
    let mut m = model(
        "UnitDelay",
        &[("InitialCondition", "-3"), ("SampleTime", "[1 .25]")],
        SolverKind::Ode4,
    );
    m.name = "offset_and_unrelated_rate".into();
    m.root.blocks[1]
        .params
        .insert("SampleTime".into(), "[1 .25]".into());
    m.config.stop_time = 2.;
    m.config.output_step = 0.25;
    m.config.fixed_step = Some(0.25);
    let mut extra = m.root.blocks[1].clone();
    extra.sid = BlockId(6);
    extra.name = "Unrelated ZOH".into();
    extra.params.insert("SampleTime".into(), "0.25".into());
    m.root.blocks.push(extra);
    let mut wire = m.root.lines[0].clone();
    wire.id = LineId(6);
    wire.dst = Some(PortRef {
        block: BlockId(6),
        port: 1,
    });
    m.root.lines.push(wire);
    m.next_sid = 7;
    m.next_line_id = 7;
    assert_yx(
        &m,
        &[-3., -3., -3., -3., -3., 5., 5., 5., 5.],
        &[0., -0.75, -1.5, -2.25, -3., -3.75, -2.5, -1.25, 0.],
    );
}
#[test]
fn same_rate_cascade_reads_pre_update_snapshot_and_holds_it() {
    let mut m = model(
        "UnitDelay",
        &[("InitialCondition", "-3"), ("SampleTime", "1")],
        SolverKind::Auto,
    );
    m.name = "same_rate_cascade".into();
    let mut second = m.root.blocks[4].clone();
    second.sid = BlockId(6);
    second.name = "Second UnitDelay".into();
    second.params.insert("InitialCondition".into(), "-7".into());
    m.root.blocks.push(second);
    let mut wire = m.root.lines[1].clone();
    wire.id = LineId(6);
    wire.dst = Some(PortRef {
        block: BlockId(6),
        port: 1,
    });
    m.root.lines.push(wire);
    m.root.lines[1].src.block = BlockId(6);
    m.root.lines[3].src.block = BlockId(6);
    m.next_sid = 7;
    m.next_line_id = 7;
    assert_yx(&m, &[-7., -7., -3., -3., 5.], &[0., -3.5, -7., -8.5, -10.]);
}

#[test]
fn scalar_and_vector_initial_conditions_keep_elementwise_output_and_integral() {
    for (kind, expected2) in [
        ("UnitDelay", [0., 2., 4., 3., 2.]),
        ("DiscreteIntegrator", [0., 2., 4., 5., 6.]),
    ] {
        let mut m = load_fixture("vector_gain_integrator");
        m.root.blocks[0]
            .params
            .insert("Value".into(), "[5 -2]".into());
        let b = &mut m.root.blocks[1];
        b.block_type = kind.into();
        b.name = kind.into();
        b.params.clear();
        b.params.insert("InitialCondition".into(), "[-3 4]".into());
        b.params.insert("SampleTime".into(), "1".into());
        fill_default_params(b);
        m.config.stop_time = 2.;
        m.config.output_step = 0.5;
        let result = simulate_model(&m).unwrap();
        let expected1 = if kind == "UnitDelay" {
            [0., -1.5, -3., -0.5, 2.]
        } else {
            [0., -1.5, -3., -2., -1.]
        };
        sim_integration::e2e::assert_close(&result.channels[0].values, &expected1, 1e-8);
        sim_integration::e2e::assert_close(&result.channels[1].values, &expected2, 1e-8);
        let ir = sim_ir::compile(&m).unwrap().ir;
        assert_eq!(ir.num_disc_states, 2);
        assert_eq!(ir.num_held_outputs, 2);
        let state = ir.blocks.iter().find(|b| b.block_type == kind).unwrap();
        assert_eq!(state.disc_state.as_ref().unwrap().len(), 2);
        assert_eq!(state.held_output.as_ref().unwrap().len(), 2);
        assert!(
            state.disc_state.as_ref().unwrap().end <= state.held_output.as_ref().unwrap().start
        );
        m.root.blocks[1]
            .params
            .insert("InitialCondition".into(), "-3".into());
        let result = simulate_model(&m).unwrap();
        let expected2 = if kind == "UnitDelay" {
            [0., -1.5, -3., -4., -5.]
        } else {
            [0., -1.5, -3., -5.5, -8.]
        };
        sim_integration::e2e::assert_close(&result.channels[1].values, &expected2, 1e-8);
    }
}
#[test]
fn direct_dtf_initial_hit_is_exact_and_pre_hit_direct_term_is_rejected() {
    let mut m = model(
        "DiscreteTransferFcn",
        &[
            ("Numerator", "[1 1]"),
            ("Denominator", "[1 0]"),
            ("InitialStates", "-3"),
            ("SampleTime", "[1 .75]"),
        ],
        SolverKind::Auto,
    );
    m.root.blocks[1]
        .params
        .insert("SampleTime".into(), "[1 .75]".into());
    assert!(sim_ir::compile(&m)
        .unwrap_err()
        .diagnostics
        .iter()
        .any(|d| d.code == "E_UNSUPPORTED_FEATURE" && d.message.contains("initial sample hit")));
    m.root.blocks[4]
        .params
        .insert("Numerator".into(), "[1]".into());
    m.config.stop_time = 0.5;
    m.config.output_step = 0.25;
    assert_yx(&m, &[-3., -3., -3.], &[0., -0.75, -1.5]);
    m.root.blocks[4]
        .params
        .insert("Numerator".into(), "[1 1]".into());
    m.root.blocks[4]
        .params
        .insert("SampleTime".into(), "[.2 .1]".into());
    m.root.blocks[1]
        .params
        .insert("SampleTime".into(), "[.2 .1]".into());
    m.config.start_time = 0.3;
    m.config.stop_time = 0.5;
    m.config.output_step = 0.1;
    assert_yx(&m, &[2., 2., 10.], &[0., 0.2, 0.4]);
}
#[test]
fn generated_direct_api_distinguishes_hit_pending_held_and_repeated_run() {
    let m = model(
        "UnitDelay",
        &[("InitialCondition", "-3"), ("SampleTime", "1")],
        SolverKind::Auto,
    );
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
import numpy as np, runpy, sys
m=runpy.run_path(sys.argv[1])
x=np.array(m['X0'],dtype=float)
d=np.array(m['D0'],dtype=float)
y=m['compute_outputs'](0.,x,d,0.)
assert y['unit_delay_5']==-3.
hits=m['major_time_points'](0.)[0][2]
updated=m['update_discrete_states'](0.,x,d,y,hits)
assert np.array_equal(d,np.array(m['D0']))
assert m['compute_outputs'](.5,x,updated,.5)['unit_delay_5']==-3.
assert m['compute_derivatives'](.5,x,updated,0.)[0]==-3.
assert m['compute_outputs'](1.,x,updated,1.)['unit_delay_5']==5.
assert np.array_equal(m['update_discrete_states'](.5,x,updated,y,()),updated)
a=m['simulate']()
b=m['simulate']()
assert np.array_equal(a[0],b[0]) and np.array_equal(a[1],b[1])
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
fn zero_crossing_between_discrete_hits_observes_held_signal() {
    // Clock selects UnitDelay after .75, still before its next sample at 1.
    // Integral: 0 until .75, then -3 for .25 s, then +5 for one second.
    let mut m = load_fixture("switch_clock_integrator");
    m.root.blocks[0].params.insert("Value".into(), "5".into());
    m.root.blocks[3]
        .params
        .insert("Threshold".into(), "0.75".into());
    let mut sampler = m.root.blocks[0].clone();
    sampler.sid = BlockId(7);
    sampler.block_type = "ZeroOrderHold".into();
    sampler.name = "Sampler".into();
    sampler.params.clear();
    sampler.params.insert("SampleTime".into(), "1".into());
    let mut delay = sampler.clone();
    delay.sid = BlockId(8);
    delay.block_type = "UnitDelay".into();
    delay.name = "UnitDelay".into();
    delay.params.insert("InitialCondition".into(), "-3".into());
    m.root.blocks.extend([sampler, delay]);
    let mut into_sampler = m.root.lines[0].clone();
    into_sampler.id = LineId(6);
    into_sampler.dst = Some(PortRef {
        block: BlockId(7),
        port: 1,
    });
    let mut into_delay = into_sampler.clone();
    into_delay.id = LineId(7);
    into_delay.src.block = BlockId(7);
    into_delay.dst = Some(PortRef {
        block: BlockId(8),
        port: 1,
    });
    m.root.lines[0].src.block = BlockId(8);
    m.root.lines.extend([into_sampler, into_delay]);
    m.next_sid = 9;
    m.next_line_id = 8;
    let ir = sim_ir::compile(&m).unwrap().ir;
    assert!(!ir.zero_crossings.is_empty());
    let r = simulate_model(&m).unwrap();
    assert_eq!(r.time, vec![0., 0.5, 1., 1.5, 2.]);
    sim_integration::e2e::assert_close(&r.channels[0].values, &[0., 0., -0.75, 1.75, 4.25], 1e-6);
}

#[test]
fn returned_vector_at_hit_and_nonhit_cannot_mutate_discrete_storage() {
    let mut m = load_fixture("vector_gain_integrator");
    m.root.blocks[0]
        .params
        .insert("Value".into(), "[5 -2]".into());
    let b = &mut m.root.blocks[1];
    b.block_type = "UnitDelay".into();
    b.name = "UnitDelay".into();
    b.params.clear();
    b.params.insert("InitialCondition".into(), "[-3 4]".into());
    b.params.insert("SampleTime".into(), "1".into());
    m.config.stop_time = 2.;
    m.config.output_step = 0.5;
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
import numpy as np, runpy, sys
m=runpy.run_path(sys.argv[1])
x=np.array(m['X0'],dtype=float)
d=np.array(m['D0'],dtype=float)
assert m['NUM_DISC_STATES']==2
assert m['NUM_DISC_STORAGE']==4 and len(d)==4
before=d.copy()
y=m['compute_outputs'](0.,x,d,0.)
assert np.array_equal(y['unit_delay_2'],[-3.,4.])
y['unit_delay_2'][0]=999.
assert np.array_equal(d,before)
fresh=m['compute_outputs'](0.,x,d,0.)
assert np.array_equal(fresh['unit_delay_2'],[-3.,4.])
hits=m['major_time_points'](0.)[0][2]
updated=m['update_discrete_states'](0.,x,d,fresh,hits)
before=updated.copy()
y=m['compute_outputs'](.5,x,updated,.5)
assert np.array_equal(y['unit_delay_2'],[-3.,4.])
y['unit_delay_2'][1]=888.
assert np.array_equal(updated,before)
again=m['compute_outputs'](.5,x,updated,.5)
assert np.array_equal(again['unit_delay_2'],[-3.,4.])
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
