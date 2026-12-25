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

#[test]
fn accepted_event_restart_preserves_elapsed_integral_at_large_absolute_times() {
    // Equal switch arms isolate the time-integration contract: the derivative
    // is exactly one even though the clock still trips a registered root.
    // Check an internal event, an endpoint event, and a no-event control.
    for start in [0.0_f64, 1e9, -1e9] {
        for offset in [0.125, 0.25, 0.5] {
            let mut m = load_fixture("switch_clock_integrator");
            m.config.start_time = start;
            m.config.stop_time = start + 0.25;
            m.config.output_step = 0.25;
            m.config.rel_tol = 1e-8;
            m.config.abs_tol = 1e-10;
            set(&mut m, "Constant", "Value", "1");
            set(&mut m, "Switch", "Threshold", &(start + offset).to_string());
            let src = source(&m);
            assert!(src.contains("NUM_ZERO_CROSSINGS = 1\n"));
            let r = simulate_model(&m).unwrap_or_else(|e| panic!("{start}, {offset}: {e}"));
            assert_eq!(r.time, vec![start, start + 0.25]);
            assert_close(&r.channels[0].values, &[0.0, 0.25], 1e-9);
        }
    }
}

#[test]
fn clock_switch_event_integral_uses_correct_side_after_restart() {
    // Unequal arms: dx/dt = 0 before the root and 1 after it.
    // The absolute-time shift must not delete a physical part of the high interval.
    for start in [0.0_f64, 1e9, -1e9] {
        let mut m = load_fixture("switch_clock_integrator");
        m.config.start_time = start;
        m.config.stop_time = start + 0.25;
        m.config.output_step = 0.25;
        // A discontinuous derivative requires a representable error tolerance
        // for SciPy at large absolute time. The independent value oracle
        // below stays strict; this test does not assert arbitrary tolerances.
        m.config.rel_tol = 1e-3;
        m.config.abs_tol = 1e-5;
        set(&mut m, "Switch", "Threshold", &(start + 0.125).to_string());
        let r = simulate_model(&m).unwrap_or_else(|e| panic!("{start}: {e}"));
        assert_eq!(r.time, vec![start, start + 0.25]);
        // The root location at |t|=1e9 is limited by f64 representation.
        assert_close(&r.channels[0].values, &[0.0, 0.125], 2e-6);
    }
}

#[test]
fn multiple_crossings_of_same_signal_are_not_suppressed_after_restart() {
    let mut m = load_fixture("switch_clock_integrator");
    m.config.stop_time = 2.0;
    m.config.output_step = 2.0;
    m.config.max_step = Some(0.025);
    m.config.rel_tol = 1e-7;
    m.config.abs_tol = 1e-9;
    let clock = m
        .root
        .blocks
        .iter_mut()
        .find(|b| b.block_type == "Clock")
        .unwrap();
    clock.block_type = "Sin".into();
    clock.name = "Sine".into();
    clock.params = sim_core::library::spec("Sin")
        .unwrap()
        .params
        .iter()
        .map(|p| (p.name.to_string(), p.default.to_string()))
        .collect();
    clock
        .params
        .insert("Frequency".into(), (2.0 * std::f64::consts::PI).to_string());
    clock.params.insert("Phase".into(), "0.3".into());
    // A nonzero bias makes the represented control exactly equal to the
    // threshold for several adjacent times near a mathematical root.
    clock.params.insert("Amplitude".into(), "0.1".into());
    clock.params.insert("Bias".into(), "1".into());
    set(&mut m, "Switch", "Threshold", "1");
    let r = simulate_model(&m).unwrap();
    // Two complete periods have one unit of positive time, independent of phase.
    assert_close(&r.channels[0].values, &[0.0, 1.0], 2e-6);

    // An adaptive solver can approximate the integral even with most of the
    // crossings missing. Independently observe actual terminal root locations.
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("model.py");
    std::fs::write(&script, source(&m)).unwrap();
    let env = sim_runner::discover_python(&sim_runner::RunnerConfig::default()).unwrap();
    let result = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .arg("-c")
        .arg(
            r#"
import math, runpy, sys
m = runpy.run_path(sys.argv[1])
g = m['simulate'].__globals__
original = g['solve_ivp']
roots = []
departures = []
def observed(*args, **kwargs):
    sol = original(*args, **kwargs)
    if sol.status == 1:
        for event, times in zip(kwargs['events'], sol.t_events):
            (departures if getattr(event, 'direction', 0.0) == 1 else roots).extend(times)
    return sol
g['solve_ivp'] = observed
m['simulate']()
expected = [(k * math.pi - 0.3) / (2 * math.pi) for k in range(1, 5)]
assert len(roots) == len(expected), (roots, departures)
assert all(abs(a-b) < 1e-9 for a,b in zip(roots,expected)), (roots, expected)
assert departures, (roots, departures)
"#,
        )
        .arg(script)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}
