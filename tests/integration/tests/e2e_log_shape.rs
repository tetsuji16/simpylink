//! Regression tests for log channel shape (#258).
//!
//! Every logged channel must produce one scalar column at every time point. These
//! tests cover scalar, width-1, width-2, mixed-width and feedback-loop logging.
use sim_codegen_py::{generate, CodegenOptions};
use sim_core::geom::Point;
use sim_core::ids::{BlockId, LineId};
use sim_core::library::new_block;
use sim_core::model::{Block, Line, Model, PortRef, System};
use sim_integration::e2e::{assert_close, simulate_model};
use sim_integration::load_fixture;

fn block(sid: u32, kind: &str, name: &str, params: &[(&str, &str)]) -> Block {
    let mut b = new_block(
        &System::default(),
        kind,
        BlockId(sid),
        Point::new(60.0 * sid as f64, 50.0),
    )
    .unwrap_or_else(|e| panic!("{kind}: {e}"));
    b.name = name.into();
    for (key, value) in params {
        b.params.insert((*key).into(), (*value).into());
    }
    b
}

fn line(id: u32, src: u32, src_port: u32, dst: u32, dst_port: u32) -> Line {
    Line {
        id: LineId(id),
        src: PortRef {
            block: BlockId(src),
            port: src_port,
        },
        points: vec![],
        dst: Some(PortRef {
            block: BlockId(dst),
            port: dst_port,
        }),
        branches: vec![],
        name: String::new(),
    }
}

fn model(name: &str, blocks: Vec<Block>, lines: Vec<Line>) -> Model {
    let mut m = Model::new(name);
    m.config.stop_time = 1.0;
    m.config.output_step = 0.5;
    m.next_sid = blocks.iter().map(|b| b.sid.0).max().unwrap_or(0) + 1;
    m.next_line_id = lines.iter().map(|l| l.id.0).max().unwrap_or(0) + 1;
    m.root.blocks = blocks;
    m.root.lines = lines;
    m
}

fn log_channel_lines(source: &str) -> Vec<&str> {
    let start = source
        .find("LOG_CHANNELS = [")
        .expect("LOG_CHANNELS declaration");
    let tail = &source[start..];
    let end = tail.find(']').expect("LOG_CHANNELS closing bracket") + start;
    source[start..end]
        .lines()
        .filter(|line| line.trim_start().starts_with("{\"name\":"))
        .collect()
}

/// Checks the generated metadata and the returned result columns have the same
/// number of channels, and every returned value is a finite scalar.
fn assert_log_shape(model: &Model) {
    let compiled = sim_ir::compile(model)
        .unwrap_or_else(|failure| panic!("{failure:?}"))
        .ir;
    let generated = generate(&compiled, &CodegenOptions::default()).unwrap();
    let metadata = log_channel_lines(&generated.source);
    assert_eq!(
        metadata.len(),
        compiled.logs.len(),
        "LOG_CHANNELS metadata does not match IR logs"
    );

    let result = simulate_model(model).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        result.channels.len(),
        compiled.logs.len(),
        "returned channels do not match LOG_CHANNELS"
    );
    assert_eq!(result.channels.len(), metadata.len());
    for (channel, log) in result.channels.iter().zip(&compiled.logs) {
        assert_eq!(channel.name, log.name);
        assert_eq!(channel.element, log.element);
        assert_eq!(
            channel.values.len(),
            result.time.len(),
            "{} does not have one scalar per time point",
            channel.name
        );
        assert!(
            channel.values.iter().all(|v| v.is_finite()),
            "{} contains a non-finite value",
            channel.name
        );
    }
}

#[test]
fn scalar_scope_logs_one_scalar_column() {
    let model = load_fixture("step_gain_scope");
    let compiled = sim_ir::compile(&model).unwrap().ir;
    assert_eq!(
        compiled
            .logs
            .iter()
            .map(|l| (l.name.as_str(), l.element))
            .collect::<Vec<_>>(),
        vec![("Scope/1", None)]
    );
    let result = simulate_model(&model).unwrap();
    assert_eq!(result.channels.len(), 1);
    assert_eq!(result.channels[0].name, "Scope/1");
    assert_eq!(result.channels[0].element, None);
    assert_close(
        &result.channels[0].values,
        &[0.0, 0.0, 6.0, 6.0, 6.0],
        1e-12,
    );
    assert_log_shape(&model);
}

#[test]
fn width_one_mux_logs_one_scalar_column() {
    // A one-input Mux has width 1. It must stay one channel without element keys.
    let m = model(
        "log_shape_width_one",
        vec![
            block(1, "Constant", "Constant", &[("Value", "4")]),
            block(2, "Mux", "Mux", &[("Inputs", "1")]),
            block(3, "Scope", "Scope", &[("NumInputPorts", "1")]),
        ],
        vec![line(1, 1, 1, 2, 1), line(2, 2, 1, 3, 1)],
    );
    let compiled = sim_ir::compile(&m).unwrap().ir;
    let mux = compiled
        .blocks
        .iter()
        .find(|b| matches!(b.kind, sim_ir::IrBlockKind::Mux { .. }))
        .expect("Mux block");
    assert_eq!(mux.width, 1);
    assert_eq!(
        compiled
            .logs
            .iter()
            .map(|l| (l.name.as_str(), l.element))
            .collect::<Vec<_>>(),
        vec![("Scope/1", None)]
    );
    let result = simulate_model(&m).unwrap();
    assert_eq!(result.channels.len(), 1);
    assert_eq!(result.channels[0].name, "Scope/1");
    assert_eq!(result.channels[0].element, None);
    assert_close(&result.channels[0].values, &[4.0, 4.0, 4.0], 1e-12);
    assert_log_shape(&m);
}

#[test]
fn width_two_mux_logs_two_scalar_columns() {
    let m = model(
        "log_shape_width_two",
        vec![
            block(1, "Constant", "Constant", &[("Value", "1")]),
            block(2, "Constant", "Constant1", &[("Value", "2")]),
            block(3, "Mux", "Mux", &[("Inputs", "2")]),
            block(4, "Scope", "Scope", &[("NumInputPorts", "1")]),
        ],
        vec![
            line(1, 1, 1, 3, 1),
            line(2, 2, 1, 3, 2),
            line(3, 3, 1, 4, 1),
        ],
    );
    let compiled = sim_ir::compile(&m).unwrap().ir;
    let mux = compiled
        .blocks
        .iter()
        .find(|b| matches!(b.kind, sim_ir::IrBlockKind::Mux { .. }))
        .expect("Mux block");
    assert_eq!(mux.width, 2);
    assert_eq!(
        compiled
            .logs
            .iter()
            .map(|l| (l.name.as_str(), l.element))
            .collect::<Vec<_>>(),
        vec![("Scope/1(1)", Some(1)), ("Scope/1(2)", Some(2))]
    );
    let generated = generate(&compiled, &CodegenOptions::default()).unwrap();
    assert!(
        generated.source.contains("\"element\": 1"),
        "{}",
        generated.source
    );
    assert!(
        generated.source.contains("\"element\": 2"),
        "{}",
        generated.source
    );

    let result = simulate_model(&m).unwrap();
    assert_eq!(result.channels.len(), 2);
    assert_close(&result.channels[0].values, &[1.0, 1.0, 1.0], 1e-12);
    assert_close(&result.channels[1].values, &[2.0, 2.0, 2.0], 1e-12);
    assert_log_shape(&m);
}

#[test]
fn mixed_widths_share_one_row_of_scalars() {
    // One scalar channel and two elements from a width-2 vector are logged at once.
    let m = model(
        "log_shape_mixed",
        vec![
            block(1, "Constant", "Scalar", &[("Value", "5")]),
            block(2, "Scope", "ScalarScope", &[("NumInputPorts", "1")]),
            block(3, "Constant", "Vector", &[("Value", "[10 20]")]),
            block(4, "Scope", "VectorScope", &[("NumInputPorts", "1")]),
        ],
        vec![line(1, 1, 1, 2, 1), line(2, 3, 1, 4, 1)],
    );
    let compiled = sim_ir::compile(&m).unwrap().ir;
    assert_eq!(
        compiled
            .logs
            .iter()
            .map(|l| (l.name.as_str(), l.element))
            .collect::<Vec<_>>(),
        vec![
            ("ScalarScope/1", None),
            ("VectorScope/1(1)", Some(1)),
            ("VectorScope/1(2)", Some(2)),
        ]
    );
    let result = simulate_model(&m).unwrap();
    assert_eq!(result.channels.len(), 3);
    assert_close(&result.channels[0].values, &[5.0, 5.0, 5.0], 1e-12);
    assert_close(&result.channels[1].values, &[10.0, 10.0, 10.0], 1e-12);
    assert_close(&result.channels[2].values, &[20.0, 20.0, 20.0], 1e-12);
    assert_log_shape(&m);
}

#[test]
fn feedback_loop_transfer_fcn_keeps_mux_and_log_widths() {
    // Same shape as the corpus PID models: a TransferFcn in a feedback loop feeds a
    // Mux. The scalar-only TransferFcn width must resolve before its input is known,
    // so the Mux is width 2 and each logged channel becomes a scalar column.
    let m = model(
        "log_shape_feedback_mux",
        vec![
            block(
                1,
                "Step",
                "Step",
                &[("Time", "0"), ("Before", "0"), ("After", "1")],
            ),
            block(2, "Sum", "Sum", &[("Inputs", "+-")]),
            block(
                3,
                "TransferFcn",
                "TransferFcn",
                &[("Numerator", "[1]"), ("Denominator", "[1 1]")],
            ),
            block(4, "Mux", "Mux", &[("Inputs", "2")]),
            block(5, "Scope", "Scope", &[("NumInputPorts", "1")]),
            block(6, "Display", "Display", &[]),
            block(7, "Display", "Display1", &[]),
        ],
        vec![
            line(1, 1, 1, 2, 1),
            line(2, 3, 1, 2, 2),
            line(3, 2, 1, 3, 1),
            line(4, 1, 1, 4, 1),
            line(5, 3, 1, 4, 2),
            line(6, 4, 1, 5, 1),
            line(7, 4, 1, 6, 1),
            line(8, 1, 1, 7, 1),
        ],
    );
    let compiled = sim_ir::compile(&m).unwrap().ir;
    let mux = compiled
        .blocks
        .iter()
        .find(|b| matches!(b.kind, sim_ir::IrBlockKind::Mux { .. }))
        .expect("Mux block");
    assert_eq!(mux.width, 2);
    assert_eq!(
        compiled
            .logs
            .iter()
            .map(|l| (l.name.as_str(), l.element))
            .collect::<Vec<_>>(),
        vec![
            ("Scope/1(1)", Some(1)),
            ("Scope/1(2)", Some(2)),
            ("Display(1)", Some(1)),
            ("Display(2)", Some(2)),
            ("Display1", None),
        ]
    );

    let result = simulate_model(&m).unwrap();
    assert_eq!(result.time.len(), 3);
    assert_eq!(result.channels.len(), 5);
    assert_close(&result.channels[0].values, &[1.0, 1.0, 1.0], 1e-12);
    // Closed loop 1/(s+2): y(t) = 0.5 * (1 - exp(-2t)).
    assert_close(
        &result.channels[1].values,
        &[0.0, 0.3160603, 0.4323324],
        1e-3,
    );
    assert_close(&result.channels[2].values, &[1.0, 1.0, 1.0], 1e-12);
    assert_close(
        &result.channels[3].values,
        &[0.0, 0.3160603, 0.4323324],
        1e-3,
    );
    assert_close(&result.channels[4].values, &[1.0, 1.0, 1.0], 1e-12);
    assert_log_shape(&m);
}
