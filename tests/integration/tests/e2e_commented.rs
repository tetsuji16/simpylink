//! #179: commented-out (`on`) and commented-through (`through`) blocks.
use sim_core::model::Model;
use sim_integration::e2e::{assert_close, simulate_model};
use sim_integration::load_fixture;

fn comment(m: &mut Model, sid: u32, state: &str) {
    m.root
        .blocks
        .iter_mut()
        .find(|b| b.sid.0 == sid)
        .unwrap()
        .params
        .insert("Commented".into(), state.into());
}

#[test]
fn commented_out_gain_leaves_the_scope_at_zero() {
    let mut m = load_fixture("gain_constant");
    comment(&mut m, 2, "on");
    let r = simulate_model(&m).unwrap();
    assert_close(&r.channels[0].values, &[0.0, 0.0, 0.0], 1e-12);
}

#[test]
fn commented_through_gain_passes_its_input() {
    let mut m = load_fixture("gain_constant");
    comment(&mut m, 2, "through");
    let r = simulate_model(&m).unwrap();
    assert_close(&r.channels[0].values, &[2.0, 2.0, 2.0], 1e-12);
}

#[test]
fn commented_unknown_block_type_is_not_an_error() {
    let mut m = load_fixture("gain_constant");
    let b = m.root.blocks.iter_mut().find(|b| b.sid.0 == 2).unwrap();
    b.block_type = "Foo".into();
    b.params.clear();
    b.params.insert("Commented".into(), "on".into());
    // Port counts come from the SLX PortCounts element, as on import (#147).
    b.params
        .insert(sim_core::library::OPAQUE_INPUTS.into(), "1".into());
    b.params
        .insert(sim_core::library::OPAQUE_OUTPUTS.into(), "1".into());
    let errors: Vec<_> = sim_core::validate::validate_model(&m)
        .into_iter()
        .filter(|d| d.severity == sim_core::diag::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn mux_cannot_be_commented_through() {
    let mut m = load_fixture("gain_constant");
    let b = m.root.blocks.iter_mut().find(|b| b.sid.0 == 2).unwrap();
    b.block_type = "Mux".into();
    b.params.clear();
    b.params.insert("Inputs".into(), "2".into());
    b.params.insert("Commented".into(), "through".into());
    let c = sim_ir::compile(&m).unwrap();
    let w: Vec<_> = c
        .diagnostics
        .iter()
        .filter(|d| d.message.contains("cannot be commented through"))
        .collect();
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].code, "W_UNCONNECTED_OUTPUT");
    let r = simulate_model(&m).unwrap();
    assert_close(&r.channels[0].values, &[0.0, 0.0, 0.0], 1e-12);
}

#[test]
fn commented_subsystem_contents_are_not_simulated() {
    let mut m = load_fixture("subsystem_gain");
    let ss = m
        .root
        .blocks
        .iter()
        .find(|b| b.block_type == "SubSystem")
        .unwrap()
        .sid
        .0;
    comment(&mut m, ss, "on");
    let c = sim_ir::compile(&m).unwrap();
    let root: Vec<_> = m.root.blocks.iter().map(|b| b.sid).collect();
    assert!(c.ir.blocks.iter().all(|b| root.contains(&b.sid)));
}
