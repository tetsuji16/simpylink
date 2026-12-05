//! #205: an integral-only PID (P = 0, D = 0) has no direct feedthrough.
use sim_core::diag::codes::E_ALGEBRAIC_LOOP;
use sim_core::json::load_from_path;
use sim_core::model::*;
use sim_ir::*;

/// Step → Sum(+-) → PID → Gain(1) → back into Sum. Built from `pi_loop` by
/// replacing the Transfer Fcn with a Gain, which removes its state.
pub fn pid_gain_loop(p: &str) -> Model {
    let mut m = load_from_path(&std::path::PathBuf::from(format!(
        "{}/../../tests/fixtures/models/pi_loop.json",
        env!("CARGO_MANIFEST_DIR")
    )))
    .unwrap();
    for b in &mut m.root.blocks {
        match b.block_type.as_str() {
            "PIDController" => {
                b.params.insert("P".into(), p.into());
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
    m
}

#[test]
fn integral_only_pid_in_a_loop_compiles() {
    let c = compile(&pid_gain_loop("0")).unwrap_or_else(|f| panic!("{:?}", f.diagnostics));
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
}

#[test]
fn pid_with_proportional_gain_is_an_algebraic_loop() {
    let f = compile(&pid_gain_loop("1")).unwrap_err();
    assert!(
        f.diagnostics.iter().any(|d| d.code == E_ALGEBRAIC_LOOP),
        "{:?}",
        f.diagnostics
    );
}

#[test]
fn pid_with_undefined_variable_keeps_its_diagnostic() {
    let f = compile(&pid_gain_loop("k")).unwrap_err();
    assert!(
        f.diagnostics.iter().all(|d| d.code != E_ALGEBRAIC_LOOP),
        "{:?}",
        f.diagnostics
    );
    assert!(!f.diagnostics.is_empty());
}
