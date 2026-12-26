//! A JSON decimal immediately below a Step time must not create an extra switch.
use sim_core::json::from_json_str;
use sim_integration::{e2e::simulate_model, fixtures_dir};

#[test]
fn json_stop_time_below_step_boundary_does_not_switch() {
    let fixture =
        std::fs::read_to_string(fixtures_dir().join("models/step_gain_scope.json")).unwrap();
    // The fixture Step switches from 0 to 2 at t=1; Gain=3 -> signal 6.
    // No switching may occur before that exact boundary.
    for (raw, expected_final) in [("1.0", 6.0), ("0.9999999999999999", 0.0)] {
        let json = fixture.replace("\"stop_time\": 2.0", &format!("\"stop_time\": {raw}"));
        let model = from_json_str(&json).unwrap();
        let result = simulate_model(&model).unwrap_or_else(|e| panic!("{raw}: {e}"));
        let final_time = *result.time.last().unwrap();
        let final_value = *result.channels[0].values.last().unwrap();
        let expected_time = raw.parse::<f64>().unwrap();
        assert_eq!(
            final_value, expected_final,
            "{raw}: time {final_time:.17e}, values {:?}",
            result.channels[0].values
        );
        assert_eq!(
            final_time.to_bits(),
            expected_time.to_bits(),
            "{raw}: final time {final_time:.17e}"
        );
    }
}
