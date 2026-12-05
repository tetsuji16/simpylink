//! #205: an integral-only PID in a feedback loop runs and matches 1 - exp(-t).
use sim_integration::e2e::{assert_close, simulate_model};
use sim_integration::load_fixture;

#[test]
fn integral_only_pid_loop_matches_first_order_lag() {
    let mut m = load_fixture("pi_loop");
    for b in &mut m.root.blocks {
        match b.block_type.as_str() {
            "PIDController" => {
                b.params.insert("P".into(), "0".into());
                b.params.insert("I".into(), "1".into());
                b.params.insert("D".into(), "0".into());
            }
            "TransferFcn" => {
                b.block_type = "Gain".into();
                b.name = "Gain".into();
                b.params.clear();
                b.params.insert("Gain".into(), "1".into());
                b.params.insert("SampleTime".into(), "-1".into());
            }
            _ => {}
        }
    }
    let r = simulate_model(&m).unwrap();
    let expected: Vec<f64> = r.time.iter().map(|t| 1.0 - (-t).exp()).collect();
    assert_close(&r.channels[0].values, &expected, 1e-6);
}
