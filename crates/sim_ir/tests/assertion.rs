//! Model Verification Assertion sink, MathWorks R2026b.
use sim_core::geom::{Point, Rect};
use sim_core::ids::{BlockId, LineId};
use sim_core::library::new_block;
use sim_core::model::{Block, Line, Model, Orientation, PortRef, System};
use sim_ir::{compile, SampleTime};

fn assertion_model(value: &str, sample_time: &str) -> Model {
    let mut m = Model::new("assertion");
    let mut c = new_block(
        &System::default(),
        "Constant",
        BlockId(1),
        Point::new(0.0, 0.0),
    )
    .unwrap();
    c.params.insert("Value".into(), value.into());
    let a = Block {
        sid: BlockId(2),
        block_type: "Assertion".into(),
        name: "Check".into(),
        position: Rect::new(40.0, 0.0, 70.0, 30.0),
        orientation: Orientation::Right,
        params: [
            ("enabled".into(), "on".into()),
            ("stopWhenAssertionFail".into(), "on".into()),
            ("AssertionFailFcn".into(), "".into()),
            ("SampleTime".into(), sample_time.into()),
        ]
        .into_iter()
        .collect(),
        system: None,
    };
    m.root.blocks = vec![c, a];
    m.root.lines = vec![Line {
        id: LineId(1),
        src: PortRef {
            block: BlockId(1),
            port: 1,
        },
        dst: Some(PortRef {
            block: BlockId(2),
            port: 1,
        }),
        points: vec![],
        branches: vec![],
        name: String::new(),
    }];
    m.next_sid = 3;
    m.next_line_id = 2;
    m
}

#[test]
fn assertion_is_a_sink_for_scalar_and_flat_vector_inputs() {
    for (value, width) in [("1", 1), ("[1 2 3]", 3)] {
        let m = assertion_model(value, "-1");
        let ir = compile(&m)
            .unwrap_or_else(|f| panic!("{:?}", f.diagnostics))
            .ir;
        let block = ir.blocks.iter().find(|b| b.sid == BlockId(2)).unwrap();
        assert_eq!(block.width, width);
        assert_eq!(block.inputs.len(), 1);
        assert!(block.outputs.is_empty());
        assert!(ir.logs.is_empty());
        assert_eq!(block.sample_time, SampleTime::Constant);
    }
}
