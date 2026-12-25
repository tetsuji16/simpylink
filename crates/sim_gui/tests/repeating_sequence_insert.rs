use egui::{Context, Event, Key, Modifiers, RawInput};
use sim_core::geom::Point;
use sim_gui::{
    canvas::controller::CanvasAction, dialogs::quick_insert::search_blocks, panels, state::AppState,
};
#[test]
fn repeating_sequence_search_and_keyboard_placement_preserve_common_defaults() {
    let got = search_blocks("", 10);
    assert_eq!(
        got[..7].iter().map(|s| s.block_type).collect::<Vec<_>>(),
        vec!["Constant", "Step", "Gain", "Sum", "Scope", "Inport", "Outport"]
    );
    for query in ["repeating", "repeating seq"] {
        let got = search_blocks(query, 10);
        assert_eq!(
            got.first().map(|s| s.block_type),
            Some("RepeatingSequence"),
            "{query}"
        );
    }
    let ctx = Context::default();
    let mut state = AppState::new();
    let at = Point::new(150.0, 100.0);
    state.handle_action(CanvasAction::QuickInsert { at });
    let run = |state: &mut AppState, events: Vec<Event>| {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            },
            |ui| panels::quick_insert(ui.ctx(), state, egui::Pos2::ZERO),
        );
        output.textures_delta.clear();
    };
    run(&mut state, vec![]);
    run(&mut state, vec![Event::Text("repeating seq".into())]);
    assert_eq!(
        state.quick_insert.as_ref().unwrap().chosen(),
        Some("RepeatingSequence")
    );
    run(
        &mut state,
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert!(state.quick_insert.is_none());
    let block = state
        .current_system()
        .blocks
        .iter()
        .find(|b| b.block_type == "RepeatingSequence")
        .unwrap();
    assert_eq!(block.position.center(), at);
    assert_eq!(block.params["rep_seq_t"], "[0 2]");
    assert_eq!(block.params["rep_seq_y"], "[0 2]");
}
