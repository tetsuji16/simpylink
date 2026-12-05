//! #165: zero crossings are located by the variable-step solver (solve_ivp events).
use sim_codegen_py::{generate, CodegenOptions};
use sim_core::model::Model;
use sim_integration::e2e::{assert_close, simulate_model};
use sim_integration::load_fixture;

fn source(m: &Model) -> String {
    let ir = sim_ir::compile(m).unwrap().ir;
    generate(&ir, &CodegenOptions::default()).unwrap().source
}

fn set(m: &mut Model, block_type: &str, k: &str, v: &str) {
    for b in m
        .root
        .blocks
        .iter_mut()
        .filter(|b| b.block_type == block_type)
    {
        b.params.insert(k.into(), v.into());
    }
}

#[test]
fn switch_crossing_time_is_located() {
    let m = load_fixture("switch_clock_integrator");
    let src = source(&m);
    assert!(src.contains("NUM_ZERO_CROSSINGS = 1\n"));
    assert!(src.contains("def zero_crossing_signals(t, x, d, t_seg):"));
    assert!(src.contains("y[\"clock_2\"] - SWITCH_4_THRESHOLD,  # Switch (SID 4)"));
    let r = simulate_model(&m).unwrap();
    assert_close(&r.channels[0].values, &[0.0, 0.0, 0.0, 0.266, 0.766], 1e-9);
}

#[test]
fn zero_crossing_off_still_runs() {
    let mut m = load_fixture("switch_clock_integrator");
    m.config.zero_crossing = false;
    assert_eq!(m.required_format_version(), 2);
    let src = source(&m);
    assert!(src.contains("NUM_ZERO_CROSSINGS = 0\n"));
    assert!(!src.contains("def zero_crossing_signals"));
    let r = simulate_model(&m).unwrap();
    assert_close(&r.channels[0].values, &[0.0, 0.0, 0.0, 0.266, 0.766], 1e-2);
}

#[test]
fn saturated_sine_integral_matches_the_reference() {
    // Sine -> Saturation(±0.5) -> Integrator, built from the switch fixture.
    let mut m = load_fixture("switch_clock_integrator");
    m.config.stop_time = 3.0;
    m.config.output_step = 1.0;
    m.config.rel_tol = 1e-8;
    m.config.abs_tol = 1e-10;
    let defaults = |t: &str| -> std::collections::BTreeMap<String, String> {
        sim_core::library::spec(t)
            .unwrap()
            .params
            .iter()
            .map(|p| (p.name.to_string(), p.default.to_string()))
            .collect()
    };
    m.root.blocks.retain(|b| b.sid.0 != 1 && b.sid.0 != 3);
    m.root
        .lines
        .retain(|l| l.id.0 != 1 && l.id.0 != 3 && l.id.0 != 2);
    for b in &mut m.root.blocks {
        match b.block_type.as_str() {
            "Clock" => {
                b.block_type = "Sin".into();
                b.name = "Sine Wave".into();
                b.params = defaults("Sin");
            }
            "Switch" => {
                b.block_type = "Saturate".into();
                b.name = "Saturation".into();
                b.params = defaults("Saturate");
            }
            _ => {}
        }
    }
    m.root.lines.push(sim_core::model::Line {
        id: sim_core::ids::LineId(2),
        src: sim_core::model::PortRef {
            block: sim_core::ids::BlockId(2),
            port: 1,
        },
        points: vec![],
        dst: Some(sim_core::model::PortRef {
            block: sim_core::ids::BlockId(4),
            port: 1,
        }),
        branches: vec![],
        name: String::new(),
    });
    let src = source(&m);
    assert!(src.contains("NUM_ZERO_CROSSINGS = 2\n"), "{src}");
    let r = simulate_model(&m).unwrap();
    let last = *r.channels[0].values.last().unwrap();
    assert!((last - 1.3051392402281659).abs() <= 1e-7, "{last}");
}

#[test]
fn quantity_sitting_on_zero_does_not_loop_forever() {
    let mut m = load_fixture("switch_clock_integrator");
    // u2 is always exactly the threshold.
    for b in &mut m.root.blocks {
        if b.block_type == "Clock" {
            b.block_type = "Constant".into();
            b.name = "Constant2".into();
            b.params.clear();
            b.params.insert("Value".into(), "1.234".into());
            b.params.insert("SampleTime".into(), "inf".into());
        }
    }
    set(&mut m, "Switch", "Threshold", "1.234");
    let r = simulate_model(&m).unwrap();
    assert_close(&r.channels[0].values, &[0.0, 0.5, 1.0, 1.5, 2.0], 1e-9);
}
