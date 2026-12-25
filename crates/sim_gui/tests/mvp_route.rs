//! M1/M3 acceptance: actual headless egui App route, with file-picker boundary
//! supplied by the test. No native window/chooser or Simulink installation claimed.
use eframe::egui::{self, Event, Key, Modifiers, Pos2, Shape};
use eframe::App;
use sim_core::edit::Command;
use sim_core::ids::BlockId;
use sim_gui::state::PendingAction;
use sim_gui::SimpylinkApp;
use std::time::{Duration, Instant};

struct Harness {
    ctx: egui::Context,
    frame: eframe::Frame,
    app: SimpylinkApp,
    time: f64,
}

impl Harness {
    fn new() -> Self {
        let ctx = egui::Context::default();
        sim_gui::theme::apply(&ctx);
        Self {
            ctx,
            frame: eframe::Frame::_new_kittest(),
            app: SimpylinkApp::new(None),
            time: 0.0,
        }
    }

    fn frame(&mut self, mut events: Vec<Event>, modifiers: Modifiers) -> egui::FullOutput {
        events.insert(0, Event::ModifiersChanged(modifiers));
        self.time += 0.05;
        let mut out = self.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(1280.0, 1000.0),
                )),
                events,
                time: Some(self.time),
                ..Default::default()
            },
            |ui| self.app.ui(ui, &mut self.frame),
        );
        // A headless test has no renderer to consume these.
        out.textures_delta.clear();
        out
    }

    fn idle(&mut self) -> egui::FullOutput {
        self.frame(vec![], Modifiers::NONE)
    }

    fn click(&mut self, pos: Pos2, modifiers: Modifiers) {
        self.frame(
            vec![Event::PointerMoved(pos), pointer(pos, true, modifiers)],
            modifiers,
        );
        self.frame(vec![pointer(pos, false, modifiers)], modifiers);
    }

    fn key(&mut self, key: Key, mods: Modifiers) {
        self.frame(
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: mods,
            }],
            mods,
        );
        self.frame(
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: mods,
            }],
            mods,
        );
    }

    fn double_click(&mut self, pos: Pos2) {
        self.time += 0.5; // isolate from the previous operation's click count
        self.click(pos, Modifiers::NONE);
        self.click(pos, Modifiers::NONE);
        self.idle();
    }

    fn drag(&mut self, start: Pos2, end: Pos2) {
        self.time += 0.5;
        self.frame(vec![Event::PointerMoved(start)], Modifiers::NONE);
        self.frame(vec![pointer(start, true, Modifiers::NONE)], Modifiers::NONE);
        self.frame(
            vec![Event::PointerMoved(start + egui::vec2(8.0, 0.0))],
            Modifiers::NONE,
        );
        self.frame(vec![Event::PointerMoved(end)], Modifiers::NONE);
        self.frame(vec![pointer(end, false, Modifiers::NONE)], Modifiers::NONE);
        self.idle();
    }

    fn library_drop(&mut self, block_type: &str, end: Pos2) -> BlockId {
        // Search query is a test input; real library tile is dragged and canvas
        // processes the actual egui drag/release payload.
        self.app.state.library_filter = block_type.into();
        self.idle();
        let out = self.idle();
        let start = text_positions(&out, block_type)
            .into_iter()
            .filter(|p| p.x < 300.0)
            .max_by(|a, b| a.y.total_cmp(&b.y))
            .expect("library tile rendered");
        let count = self.app.state.doc.model.root.blocks.len();
        self.drag(start, end);
        assert_eq!(
            self.app.state.doc.model.root.blocks.len(),
            count + 1,
            "library drag failed for {block_type}"
        );
        let b = self.app.state.doc.model.root.blocks.last().unwrap();
        assert_eq!(b.block_type, block_type);
        b.sid
    }

    fn change_param(
        &mut self,
        block: BlockId,
        center: Pos2,
        field_label: &str,
        current: &str,
        value: &str,
    ) {
        self.double_click(center);
        let dialog = self
            .app
            .state
            .param_dialog
            .as_ref()
            .expect("double-click opened dialog");
        assert_eq!(dialog.block, block);
        // Locate the editable value beneath the field label, not another
        // same-valued field or a coincident library/diagram label.
        let out = self.idle();
        let labels = text_positions(&out, field_label);
        let values = text_positions(&out, current);
        let input = labels
            .iter()
            .flat_map(|l| {
                values.iter().filter_map(move |v| {
                    let dy = v.y - l.y;
                    (dy > 0.0 && dy < 45.0 && (v.x - l.x).abs() < 120.0).then_some((*v, dy))
                })
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .expect("visible text input")
            .0;
        self.click(input, Modifiers::NONE);
        self.key(Key::A, Modifiers::COMMAND);
        self.frame(vec![Event::Text(value.into())], Modifiers::NONE);
        let d = self.app.state.param_dialog.as_ref().unwrap();
        assert!(
            d.fields
                .iter()
                .any(|f| f.label == field_label && f.value == value),
            "edited value not visible"
        );
        let ok = text_positions(&self.idle(), "OK")
            .into_iter()
            .next()
            .expect("dialog OK");
        self.click(ok, Modifiers::NONE);
        assert!(self.app.state.param_dialog.is_none());
    }
}

fn pointer(pos: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    }
}

fn text_positions(output: &egui::FullOutput, needle: &str) -> Vec<Pos2> {
    fn visit(shape: &Shape, needle: &str, clip: egui::Rect, out: &mut Vec<Pos2>) {
        match shape {
            Shape::Text(t) if t.galley.text() == needle => {
                let pos = t.pos + t.galley.size() * 0.5;
                if clip.contains(pos) {
                    out.push(pos);
                }
            }
            Shape::Vec(shapes) => {
                for s in shapes {
                    visit(s, needle, clip, out);
                }
            }
            _ => {}
        }
    }
    let mut out = vec![];
    for s in &output.shapes {
        visit(&s.shape, needle, s.clip_rect, &mut out);
    }
    out
}

fn scope_waveform_shape(shape: &Shape) -> bool {
    match shape {
        Shape::Path(path) => {
            matches!(path.stroke.color, egui::epaint::ColorMode::Solid(c) if c == sim_gui::scope::SCOPE_COLORS[0])
                && path.points.len() == 5
                && path.points.windows(2).all(|p| p[0].x < p[1].x)
                && (path.points[0].y - path.points[1].y).abs() < 0.01
                && path.points[1].y - path.points[2].y > 1.0
                && (path.points[2].y - path.points[3].y).abs() < 0.01
                && (path.points[3].y - path.points[4].y).abs() < 0.01
        }
        Shape::Vec(shapes) => shapes.iter().any(scope_waveform_shape),
        _ => false,
    }
}

#[test]
fn new_model_library_wiring_edit_save_reopen_and_run_scope() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("mvp.json");
    let mut h = Harness::new();
    // Unique model name isolates this test's own existing GUI runner scratch path.
    h.app.state.doc.model.name =
        format!("mvp_{}", temp.path().file_name().unwrap().to_string_lossy());
    let mut config = h.app.state.doc.model.config.clone();
    config.stop_time = 2.0;
    config.output_step = 0.5;
    assert!(h.app.state.execute(Command::SetConfig { config }));
    h.idle();
    let step_pos = Pos2::new(450.0, 400.0);
    let gain_pos = Pos2::new(650.0, 400.0);
    let scope_pos = Pos2::new(850.0, 400.0);
    let step = h.library_drop("Step", step_pos);
    let gain = h.library_drop("Gain", gain_pos);
    let scope = h.library_drop("Scope", scope_pos);
    // All three drops placed exactly where the pointer released. A first
    // placement calibrates the model/screen origin; actual rendered port
    // geometry drives the wire gesture rather than constructing Lines.
    let view = h.app.state.canvas.view;
    let step_b = h.app.state.doc.model.root.block(step).unwrap();
    let center = view.to_screen(step_b.position.center());
    let origin = step_pos - egui::vec2(center.x, center.y);
    let screen_port = |sid, output, h: &Harness| {
        let b = h.app.state.doc.model.root.block(sid).unwrap();
        let ports = sim_gui::canvas::geometry::block_ports(b);
        let p = if output {
            ports.outputs[0]
        } else {
            ports.inputs[0]
        };
        let pt = view.to_screen(p);
        origin + egui::vec2(pt.x, pt.y)
    };
    let a = screen_port(step, true, &h);
    let b = screen_port(gain, false, &h);
    h.drag(a, b);
    assert_eq!(h.app.state.doc.model.root.lines.len(), 1);
    let a = screen_port(gain, true, &h);
    let b = screen_port(scope, false, &h);
    h.drag(a, b);
    assert_eq!(h.app.state.doc.model.root.lines.len(), 2);
    assert_eq!(h.app.state.doc.model.root.lines[0].src.block, step);
    assert_eq!(h.app.state.doc.model.root.lines[0].dst.unwrap().block, gain);
    assert_eq!(h.app.state.doc.model.root.lines[1].src.block, gain);
    assert_eq!(
        h.app.state.doc.model.root.lines[1].dst.unwrap().block,
        scope
    );

    // Supply the native Save As picker boundary, then make real edits so
    // Ctrl+S must persist new values, not merely re-save identical bytes.
    h.app.state.save_as(&path).unwrap();
    assert!(!h.app.state.doc.history.is_dirty());
    let initial_saved = sim_core::json::load_from_path(&path).unwrap();
    h.change_param(step, step_pos, "Final value", "1", "2");
    h.change_param(gain, gain_pos, "Gain", "1", "3");
    assert_eq!(
        h.app.state.doc.model.root.block(step).unwrap().params["After"],
        "2"
    );
    assert_eq!(
        h.app.state.doc.model.root.block(gain).unwrap().params["Gain"],
        "3"
    );
    assert!(h.app.state.doc.history.is_dirty());
    let expected = h.app.state.doc.model.clone();
    assert_ne!(initial_saved, expected);
    assert_eq!(
        sim_core::json::load_from_path(&path).unwrap(),
        initial_saved
    );
    h.key(Key::S, Modifiers::COMMAND);
    assert!(!h.app.state.doc.history.is_dirty());
    assert_eq!(sim_core::json::load_from_path(&path).unwrap(), expected);
    h.key(Key::N, Modifiers::COMMAND);
    assert!(h.app.state.doc.model.root.blocks.is_empty());
    assert!(h.app.state.request(PendingAction::Open(path.clone())));
    h.idle();
    assert_eq!(h.app.state.doc.model, expected);
    assert!(!h.app.state.doc.history.is_dirty());
    h.key(Key::T, Modifiers::COMMAND);
    let deadline = Instant::now() + Duration::from_secs(60);
    while h.app.state.sim.is_running() && Instant::now() < deadline {
        h.idle();
        std::thread::sleep(Duration::from_millis(20));
    }
    h.idle();
    let r = h
        .app
        .state
        .results
        .as_ref()
        .unwrap_or_else(|| panic!("no run results: {}", h.app.state.status));
    assert_eq!(r.time, vec![0.0, 0.5, 1.0, 1.5, 2.0]);
    assert_eq!(r.channels[0].values, vec![0.0, 0.0, 6.0, 6.0, 6.0]);
    assert!(h.app.state.open_scopes.contains(&scope));
    // Observe the actual plotted yellow signal with a visible ordinate
    // change, not merely a stored result or an open-window flag.
    let mut painted = false;
    // The embedded Scope window animates opacity on first open. Wait for
    // its fully opaque waveform while advancing egui's deterministic clock.
    for _ in 0..20 {
        let plotted = h.idle();
        if plotted
            .shapes
            .iter()
            .any(|s| scope_waveform_shape(&s.shape))
        {
            painted = true;
            break;
        }
    }
    assert!(painted, "Scope waveform was not painted");
    assert!(!h.app.state.doc.history.is_dirty());
    assert!(h.app.state.request(PendingAction::Quit));
    let out = h.idle();
    assert!(h.app.state.quit_confirmed);
    assert!(out.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .iter()
        .any(|c| matches!(c, egui::ViewportCommand::Close)));
    assert!(!h.app.state.sim.is_running());
    assert_eq!(sim_core::json::load_from_path(&path).unwrap(), expected);
}

#[test]
fn gui_stop_remains_responsive_during_a_long_run() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("long.json");
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/models/step_gain_scope.json");
    let mut model = sim_core::json::load_from_path(&fixture).unwrap();
    model.name = format!(
        "mvp_stop_{}",
        temp.path().file_name().unwrap().to_string_lossy()
    );
    // Bound eager scheduler allocation even if the test is descheduled.
    // 250,001 samples are enough to keep the child pending during the click.
    model.config.stop_time = 250.0;
    model.config.output_step = 1e-3;
    sim_core::json::save_to_path(&model, &path).unwrap();
    let mut h = Harness::new();
    assert!(h.app.state.request(PendingAction::Open(path)));
    h.idle();
    h.key(Key::T, Modifiers::COMMAND);
    assert!(h.app.state.sim.is_running());
    let running = h.idle();
    assert!(h.app.state.sim.is_running());
    // The live toolbar must render while the real Python child is pending.
    let stop = text_positions(&running, "Stop")
        .into_iter()
        .find(|p| p.y < 125.0)
        .expect("live Stop button");
    h.click(stop, Modifiers::NONE);
    let deadline = Instant::now() + Duration::from_secs(30);
    while h.app.state.sim.is_running() && Instant::now() < deadline {
        h.idle();
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = h.idle();
    assert!(!h.app.state.sim.is_running());
    assert_eq!(h.app.state.status, "Stopped");
    assert!(!text_positions(&output, "Stopped").is_empty());
    assert!(h.app.state.results.is_none());
    assert!(!h.app.state.doc.history.is_dirty());
    assert!(h.app.state.request(PendingAction::Quit));
    assert!(h.idle().viewport_output[&egui::ViewportId::ROOT]
        .commands
        .iter()
        .any(|c| matches!(c, egui::ViewportCommand::Close)));
}
