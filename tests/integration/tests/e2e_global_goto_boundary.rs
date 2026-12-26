//! #342: global Goto/From routing must not cross atomic subsystem boundaries.
use sim_core::diag::codes::{E_DUPLICATE_GOTO_TAG, E_UNMATCHED_FROM};
use sim_core::ids::BlockId;
use sim_core::model::{Block, Model, PortRef, System};
use sim_core::path::SystemPath;
use sim_core::validate::validate_model;
use sim_integration::{e2e::simulate_model, load_fixture};
use sim_ir::graph::build_connectivity;

const SENDER: BlockId = BlockId(6);
const RECEIVER: BlockId = BlockId(8);
const OUTER: BlockId = BlockId(7);
const INNER: BlockId = BlockId(11);
const SCOPE_INPUT: PortRef = PortRef {
    block: BlockId(3),
    port: 2,
};

fn fixture() -> Model {
    load_fixture("goto_from")
}

fn atomic(block: &mut Block, on: bool) {
    block.params.insert(
        "TreatAsAtomicUnit".into(),
        if on { "on" } else { "off" }.into(),
    );
}

fn take_block(system: &mut System, sid: BlockId) -> Block {
    let index = system.blocks.iter().position(|b| b.sid == sid).unwrap();
    system.blocks.remove(index)
}

fn take_sender(model: &mut Model) -> System {
    let blocks = [SENDER, BlockId(10)]
        .into_iter()
        .map(|sid| take_block(&mut model.root, sid))
        .collect();
    let index = model.root.lines.iter().position(|l| l.id.0 == 4).unwrap();
    let lines = vec![model.root.lines.remove(index)];
    System { blocks, lines }
}

fn sender_inside_receiver(mut model: Model) -> Model {
    atomic(model.root.block_mut(OUTER).unwrap(), true);
    let sender = take_sender(&mut model);
    let child = model
        .root
        .block_mut(OUTER)
        .unwrap()
        .system
        .as_mut()
        .unwrap();
    child.blocks.extend(sender.blocks);
    child.lines.extend(sender.lines);
    child.blocks.sort_by_key(|b| b.sid);
    child.lines.sort_by_key(|l| l.id);
    model
}

fn add_sender_subsystem(mut model: Model, nested: bool, sender_atomic: bool) -> Model {
    atomic(model.root.block_mut(OUTER).unwrap(), true);
    let sender = take_sender(&mut model);
    let mut block = model.root.block(OUTER).unwrap().clone();
    block.sid = INNER;
    block.name = "Sender subsystem".into();
    block.system = Some(sender);
    atomic(&mut block, sender_atomic);
    if nested {
        model
            .root
            .block_mut(OUTER)
            .unwrap()
            .system
            .as_mut()
            .unwrap()
            .blocks
            .push(block);
    } else {
        model.root.blocks.push(block);
    }
    model.next_sid = 12;
    model
}

fn assert_valid_route(model: &Model) {
    assert_eq!(
        build_connectivity(model).driver.get(&SCOPE_INPUT),
        Some(&PortRef {
            block: SENDER,
            port: 1
        })
    );
    let result = simulate_model(model).unwrap();
    assert_eq!(result.channel("Scope/2").unwrap().values, [5.0; 5]);
    // Existing local Goto route remains unchanged.
    assert_eq!(
        result.channel("Scope/1").unwrap().values,
        [0.0, 0.0, 6.0, 6.0, 6.0]
    );
}

fn assert_invalid_route(model: &Model, receiver_path: SystemPath) {
    let matches = |d: &sim_core::diag::Diagnostic| {
        d.code == E_UNMATCHED_FROM
            && d.location.block == Some(RECEIVER)
            && d.location.path == receiver_path
    };
    assert!(
        validate_model(model).iter().any(matches),
        "receiver must have a visibility diagnostic"
    );
    assert!(sim_ir::compile(model)
        .unwrap_err()
        .diagnostics
        .iter()
        .any(matches));
    assert!(
        !build_connectivity(model).driver.contains_key(&SCOPE_INPUT),
        "direct graph resolution must not bind an invisible Goto"
    );
    assert!(simulate_model(model)
        .unwrap_err()
        .contains(E_UNMATCHED_FROM));
}

#[test]
fn global_route_within_same_owner_and_virtual_descendants_executes() {
    assert_valid_route(&fixture());
    assert_valid_route(&sender_inside_receiver(fixture()));
    let nested = add_sender_subsystem(fixture(), true, false);
    assert!(nested.same_atomic_scope(&SystemPath(vec![OUTER]), &SystemPath(vec![OUTER, INNER])));
    assert_valid_route(&nested);
}

#[test]
fn inbound_global_route_across_atomic_boundary_is_rejected() {
    let mut model = fixture();
    atomic(model.root.block_mut(OUTER).unwrap(), true);
    assert_invalid_route(&model, SystemPath(vec![OUTER]));
}

#[test]
fn outbound_global_route_across_atomic_boundary_is_rejected() {
    let mut model = sender_inside_receiver(fixture());
    let child = model
        .root
        .block_mut(OUTER)
        .unwrap()
        .system
        .as_mut()
        .unwrap();
    let receiver = take_block(child, RECEIVER);
    take_block(child, BlockId(9)); // No output port now: the receiver is in the root.
    child.lines.retain(|l| l.id.0 != 6);
    model.root.blocks.push(receiver);
    model.root.blocks.sort_by_key(|b| b.sid);
    model
        .root
        .lines
        .iter_mut()
        .find(|l| l.id.0 == 5)
        .unwrap()
        .src
        .block = RECEIVER;
    assert_invalid_route(&model, SystemPath::root());
}

#[test]
fn sibling_and_nested_atomic_subsystems_are_distinct_owners() {
    let sibling = add_sender_subsystem(fixture(), false, true);
    assert_invalid_route(&sibling, SystemPath(vec![OUTER]));
    let nested = add_sender_subsystem(fixture(), true, true);
    assert_invalid_route(&nested, SystemPath(vec![OUTER]));
    assert!(!nested.same_atomic_scope(
        &SystemPath(vec![OUTER, BlockId(999)]),
        &SystemPath(vec![OUTER, BlockId(999)])
    ));
}

fn add_duplicate_sender(model: &mut Model) {
    let mut sender = take_sender(&mut fixture());
    sender.blocks[0].sid = INNER;
    sender.blocks[0].name = "Duplicate source".into();
    sender.blocks[0].params.insert("Value".into(), "9".into());
    sender.blocks[1].sid = BlockId(12);
    sender.blocks[1].name = "Duplicate global".into();
    sender.lines[0].id = sim_core::ids::LineId(7);
    sender.lines[0].src.block = INNER;
    sender.lines[0].dst.as_mut().unwrap().block = BlockId(12);
    let child = model
        .root
        .block_mut(OUTER)
        .unwrap()
        .system
        .as_mut()
        .unwrap();
    child.blocks.extend(sender.blocks);
    child.lines.extend(sender.lines);
    model.next_sid = 13;
    model.next_line_id = 8;
}

#[test]
fn duplicate_globals_are_never_bound_even_when_one_candidate_is_visible() {
    let mut across = fixture();
    atomic(across.root.block_mut(OUTER).unwrap(), true);
    let mut same = sender_inside_receiver(fixture());
    for model in [&mut across, &mut same] {
        add_duplicate_sender(model);
        assert_invalid_route(model, SystemPath(vec![OUTER]));
        assert!(validate_model(model)
            .iter()
            .any(|d| d.code == E_DUPLICATE_GOTO_TAG));
        assert!(sim_ir::compile(model)
            .unwrap_err()
            .diagnostics
            .iter()
            .any(|d| d.code == E_DUPLICATE_GOTO_TAG));
    }
}
