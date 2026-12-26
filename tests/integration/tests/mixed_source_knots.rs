//! Current-base composition: nearby knots from three distinct sources must all survive.
use sim_core::library::fill_default_params;
use sim_integration::{e2e::simulate_model, load_fixture};

#[test]
fn workspace_knot_repeat_reset_and_pulse_rise_remain_three_distinct_events() {
    // Source times are just 1e-13 apart, below the ordinary deduplication threshold.
    const A: f64 = 0.25;
    const B: f64 = 0.2500000000001;
    const C: f64 = 0.2500000000002;
    const STOP: f64 = 0.2500000000003;
    let mut m = load_fixture("pulse_ramp");
    m.root.blocks.retain(|b| b.sid.0 != 4);
    m.root.lines.retain(|l| l.id.0 != 4);
    for line in &mut m.root.lines {
        line.branches.clear();
    }
    for block in &mut m.root.blocks {
        match block.sid.0 {
            1 => {
                block
                    .params
                    .insert("PhaseDelay".into(), "0.2500000000002".into());
            }
            2 => {
                block.block_type = "RepeatingSequence".into();
                block.name = "Periodic".into();
                block.params.clear();
                block.params.insert("rep_seq_t".into(), "[0 .25]".into());
                block.params.insert("rep_seq_y".into(), "[5 7]".into());
                fill_default_params(block);
            }
            3 => {
                block.block_type = "FromWorkspace".into();
                block.name = "Table".into();
                block.params.clear();
                block.params.insert(
                    "VariableName".into(),
                    "[0 0; .25 0; .2500000000001 10]".into(),
                );
                block
                    .params
                    .insert("OutputAfterFinalValue".into(), "Holding final value".into());
                fill_default_params(block);
            }
            5 => {
                block.params.insert("NumInputPorts".into(), "3".into());
            }
            _ => unreachable!(),
        }
    }
    m.config.stop_time = STOP;
    for (tick, expected) in [
        (A, [0.0, 5.0, 0.0]),
        (B, [0.0, 5.0000000000008, 10.0]),
        (C, [2.0, 5.0000000000016, 10.0]),
    ] {
        m.config.output_step = tick;
        let ir = sim_ir::compile(&m).unwrap().ir;
        // a shared .25 knot from two owners must not displace B or C.
        assert_eq!(ir.breakpoints, [A, B, C]);
        let mut keys: Vec<f64> = ir
            .precise_breakpoints
            .iter()
            .map(|v| v.parse().unwrap())
            .collect();
        keys.sort_by(f64::total_cmp);
        keys.dedup();
        assert_eq!(keys, [A, B, C]);
        let result = simulate_model(&m).unwrap();
        assert_eq!(result.time, [0.0, tick, STOP]);
        assert_eq!(result.channels.len(), 3);
        for (channel, want) in result.channels.iter().zip(expected) {
            let got = channel.values[1];
            // Repeat rises 8 per second after its reset. Do not tolerate losing even one 1e-13 tick.
            assert!(
                (got - want).abs() < 2e-14,
                "tick {tick:?}, channel expected {want}, got {got}"
            );
        }
    }
}
