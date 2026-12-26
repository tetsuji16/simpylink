//! LF display names must not change the compiled graph or Python identities (#337).
use sim_core::ids::BlockId;
use sim_core::json::{from_json_str, load_from_path, to_json_string};
use std::path::PathBuf;

#[test]
fn distinct_lf_space_and_plain_block_names_compile_with_stable_sids() {
    let mut model = load_from_path(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/models/step_gain_scope.json"),
    )
    .unwrap();
    for (sid, name) in [(1, "A B"), (2, "A\nB"), (3, "AB")] {
        model.root.block_mut(BlockId(sid)).unwrap().name = name.into();
    }
    let model = from_json_str(&to_json_string(&model)).unwrap();
    let ir = sim_ir::compile(&model)
        .expect("valid LF block display name must not fail compilation")
        .ir;
    let observed: Vec<_> = ir
        .blocks
        .iter()
        .map(|b| (b.sid.0, b.name.as_str(), b.var_base.as_str()))
        .collect();
    assert_eq!(
        observed,
        vec![(1, "A B", "a_b_1"), (2, "A\nB", "a_b_2"), (3, "AB", "ab_3")]
    );
    assert_eq!(ir.logs.len(), 1);
    assert_eq!(ir.logs[0].block_sid, BlockId(3));
    assert_eq!(ir.logs[0].name, "AB/1");
}
