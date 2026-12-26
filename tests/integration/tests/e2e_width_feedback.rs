//! The inferred widths must satisfy every local equation before Python generation (#356).
use sim_core::diag::codes::E_DIMENSION;
use sim_core::geom::Point;
use sim_core::ids::{BlockId, LineId};
use sim_core::library::new_block;
use sim_core::model::{Branch, Line, Model, PortRef, TapPoint};
use sim_integration::e2e::{assert_close, simulate_model};

fn p(sid: u32, port: u32) -> PortRef {
    PortRef {
        block: BlockId(sid),
        port,
    }
}
fn line(id: u32, src: u32, dst: u32, port: u32) -> Line {
    Line {
        id: LineId(id),
        src: p(src, 1),
        points: vec![],
        dst: Some(p(dst, port)),
        branches: vec![],
        name: String::new(),
    }
}
fn build(cycle_mux: bool) -> Model {
    let mut m = Model::new("feedback_width");
    m.config.stop_time = 1.0;
    m.config.output_step = 0.5;
    m.config.rel_tol = 1e-9;
    m.config.abs_tol = 1e-12;
    for (sid, kind, params) in [
        (
            1,
            "Constant",
            vec![("Value", if cycle_mux { "1" } else { "[1 2 3]" })],
        ),
        (
            2,
            if cycle_mux { "Mux" } else { "Sum" },
            vec![("Inputs", if cycle_mux { "2" } else { "++" })],
        ),
        (3, "Integrator", vec![("InitialCondition", "0")]),
        (4, "Scope", vec![]),
    ] {
        let mut b = new_block(
            &m.root,
            kind,
            BlockId(sid),
            Point::new(f64::from(sid) * 100.0, 20.0),
        )
        .unwrap();
        for (k, v) in params {
            b.params.insert(k.into(), v.into());
        }
        m.root.blocks.push(b);
    }
    m.root.lines = vec![line(1, 1, 2, 1), line(2, 2, 3, 1), line(3, 3, 2, 2)];
    m.root.lines[2].branches.push(Branch {
        tap: TapPoint { segment: 0, t: 0.5 },
        points: vec![],
        dst: Some(p(4, 1)),
        branches: vec![],
    });
    m.next_sid = 5;
    m.next_line_id = 4;
    m
}
// Same topology, opposite SID order for the Gauss-Seidel passes. The physical
// vector/channel order is unchanged because input port numbers are unchanged.
fn reverse_sids(mut m: Model) -> Model {
    let after = m.next_sid;
    let map = |p: &mut PortRef| p.block = BlockId(after - p.block.0);
    fn branches(bs: &mut [Branch], map: &impl Fn(&mut PortRef)) {
        for b in bs {
            if let Some(dst) = &mut b.dst {
                map(dst);
            }
            branches(&mut b.branches, map);
        }
    }
    for b in &mut m.root.blocks {
        b.sid = BlockId(after - b.sid.0);
    }
    for l in &mut m.root.lines {
        map(&mut l.src);
        if let Some(dst) = &mut l.dst {
            map(dst);
        }
        branches(&mut l.branches, &map);
    }
    m.root.blocks.sort_by_key(|b| b.sid);
    m
}
#[test]
fn impossible_growing_mux_feedback_is_compile_error() {
    for m in [build(true), reverse_sids(build(true))] {
        let failure =
            sim_ir::compile(&m).expect_err("w_mux=1+w_state, w_state=w_mux has no finite solution");
        assert!(
            failure.diagnostics.iter().any(|d| {
                d.code == E_DIMENSION
                    && d.message.contains("consistent width")
                    && d.message.contains("output 1")
                    && d.message.contains("final inputs require")
                    && d.location.block.is_some_and(|sid| {
                        m.root
                            .block(sid)
                            .is_some_and(|b| b.block_type == "Mux" || b.block_type == "Integrator")
                    })
            }),
            "{:?}",
            failure.diagnostics
        );
        // Common runtime entry also returns the compiler's diagnostic, not a
        // later NumPy shape failure.
        let err = simulate_model(&m).unwrap_err();
        assert!(
            err.contains(E_DIMENSION) && !err.contains("ValueError"),
            "{err}"
        );
    }
}
#[test]
fn stable_vector_sum_feedback_keeps_analytic_dimensions_and_values() {
    for m in [build(false), reverse_sids(build(false))] {
        let c = sim_ir::compile(&m).unwrap();
        assert_eq!(c.ir.num_cont_states, 3);
        assert!(c.ir.signals.iter().all(|s| s.width == 3));
        let r = simulate_model(&m).unwrap();
        assert_eq!(r.channels.len(), 3);
        assert_eq!(r.time, vec![0.0, 0.5, 1.0]);
        for (i, c) in r.channels.iter().enumerate() {
            assert_eq!(c.element, Some(i as u32 + 1));
            let want: Vec<_> = r
                .time
                .iter()
                .map(|t| ((i + 1) as f64) * (t.exp() - 1.0))
                .collect();
            assert_close(&c.values, &want, 2e-8);
        }
    }
}

fn delayed_feedback(kind: &str, params: &[(&str, &str)]) -> Model {
    let mut m = Model::new("delayed_feedback");
    m.config.stop_time = 1.0;
    m.config.output_step = 0.5;
    m.config.rel_tol = 1e-9;
    m.config.abs_tol = 1e-12;
    for (sid, kind, params) in [
        (1, "Constant", vec![("Value", "2")]),
        (2, "Sum", vec![("Inputs", "+-")]),
        (3, kind, params.to_vec()),
        (4, "Mux", vec![("Inputs", "2")]),
        (5, "Scope", vec![]),
    ] {
        let mut b = new_block(
            &m.root,
            kind,
            BlockId(sid),
            Point::new(f64::from(sid) * 100.0, 20.0),
        )
        .unwrap();
        for (k, v) in params {
            b.params.insert(k.into(), v.into());
        }
        m.root.blocks.push(b);
    }
    m.root.lines = vec![
        line(1, 1, 2, 1),
        line(2, 2, 3, 1),
        line(3, 3, 2, 2),
        line(4, 4, 5, 1),
    ];
    for (index, port) in [(0, 1), (2, 2)] {
        m.root.lines[index].branches.push(Branch {
            tap: TapPoint { segment: 0, t: 0.5 },
            points: vec![],
            dst: Some(p(4, port)),
            branches: vec![],
        });
    }
    m.next_sid = 6;
    m.next_line_id = 5;
    m
}

fn check_delayed_feedback(kind: &str, params: &[(&str, &str)]) {
    let base = delayed_feedback(kind, params);
    for m in [base.clone(), reverse_sids(base)] {
        let c = sim_ir::compile(&m).unwrap();
        let mux = c.ir.blocks.iter().find(|b| b.block_type == "Mux").unwrap();
        assert_eq!(
            mux.width, 2,
            "{kind} finite scalar loop must feed a two-element Mux"
        );
        assert_eq!(mux.kind, sim_ir::IrBlockKind::Mux { widths: vec![1, 1] });
        let r = simulate_model(&m).unwrap();
        assert_eq!(r.time, vec![0.0, 0.5, 1.0]);
        assert_eq!(
            r.channels
                .iter()
                .map(|c| (c.name.as_str(), c.element))
                .collect::<Vec<_>>(),
            vec![("Scope/1(1)", Some(1)), ("Scope/1(2)", Some(2))]
        );
        assert_close(&r.channels[0].values, &[2., 2., 2.], 1e-12);
        assert_close(&r.channels[1].values, &[0., 2., 0.], 1e-12);
    }
}
#[test]
fn consistent_unseeded_delay_feedback_resolves_mux_width() {
    check_delayed_feedback(
        "Delay",
        &[
            ("DelayLength", "1"),
            ("InitialCondition", "0"),
            ("SampleTime", "0.5"),
        ],
    );
}
#[test]
fn consistent_unseeded_dtf_feedback_resolves_mux_width() {
    check_delayed_feedback(
        "DiscreteTransferFcn",
        &[
            ("Numerator", "[1]"),
            ("Denominator", "[1 0]"),
            ("SampleTime", "0.5"),
        ],
    );
}
