//! A valid logging block name must not shadow the public sample-time CSV column.
use sim_codegen_py::{generate, CodegenOptions};
use sim_core::{
    geom::Point,
    ids::{BlockId, LineId},
    library::new_block,
    model::{Line, Model, PortRef},
};
use sim_runner::{discover_python, load_results, run_blocking, RunStatus, RunnerConfig};

fn add_constant_sink(model: &mut Model, kind: &str, alias: &str, value: &str) -> BlockId {
    let source_id = BlockId(model.next_sid);
    let sink_id = BlockId(model.next_sid + 1);
    let mut source = new_block(&model.root, "Constant", source_id, Point::new(20.0, 50.0)).unwrap();
    source.params.insert("Value".into(), value.into());
    model.root.insert_block_sorted(source);
    let mut sink = new_block(&model.root, kind, sink_id, Point::new(100.0, 50.0)).unwrap();
    if kind == "ToWorkspace" {
        sink.params.insert("VariableName".into(), alias.into());
    } else {
        sink.name = alias.into();
    }
    model.root.insert_block_sorted(sink);
    model.root.insert_line_sorted(Line {
        id: LineId(model.next_line_id),
        src: PortRef {
            block: source_id,
            port: 1,
        },
        dst: Some(PortRef {
            block: sink_id,
            port: 1,
        }),
        points: vec![],
        branches: vec![],
        name: String::new(),
    });
    model.next_sid += 2;
    model.next_line_id += 1;
    sink_id
}

fn check(kind: &str) {
    let mut model = Model::new("named_result");
    model.config.stop_time = 1.0;
    model.config.output_step = 0.5;
    let reserved = add_constant_sink(&mut model, kind, "time", "7");
    let case_distinct = add_constant_sink(&mut model, "Display", "Time", "8");
    let explicit_suffix = add_constant_sink(&mut model, "Display", "time_2", "9");
    let compiled = sim_ir::compile(&model).unwrap();
    let generated = generate(&compiled.ir, &CodegenOptions::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join(&generated.file_name);
    std::fs::write(&script, generated.source).unwrap();
    let env = discover_python(&RunnerConfig::default()).unwrap();
    let outcome = run_blocking(&env, &script, dir.path(), None).unwrap();
    assert_eq!(outcome.status, RunStatus::Succeeded, "{:?}", outcome.stderr);
    let positional = load_results(dir.path()).unwrap();
    assert_eq!(positional.time, vec![0.0, 0.5, 1.0]);
    for (sid, value) in [
        (reserved, 7.0),
        (case_distinct, 8.0),
        (explicit_suffix, 9.0),
    ] {
        let channel = positional
            .channels
            .iter()
            .find(|c| c.block_sid == sid.0)
            .unwrap();
        assert_eq!(channel.values, vec![value; 3]);
        assert_eq!(channel.port, 1);
    }

    // Independent named-column consumer of the actual generated CSV.
    let csv = dir.path().join("results.csv");
    let header = std::fs::read_to_string(&csv)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_owned();
    let consumer = std::process::Command::new(&env.program)
        .args(&env.prefix_args)
        .args([
            "-c",
            r#"import csv,sys
with open(sys.argv[1], encoding='utf-8', newline='') as f:
    rows=list(csv.DictReader(f))
assert [float(r['time']) for r in rows] == [0.0, 0.5, 1.0], rows
assert [float(r['Time']) for r in rows] == [8.0]*3, rows
assert [float(r['time_2']) for r in rows] == [9.0]*3, rows
assert [float(r['time_3']) for r in rows] == [7.0]*3, rows
"#,
        ])
        .arg(&csv)
        .output()
        .unwrap();
    assert!(
        consumer.status.success(),
        "{kind}: header={header}; named consumer: {}",
        String::from_utf8_lossy(&consumer.stderr)
    );
    let names = positional
        .channels
        .iter()
        .map(|c| (c.block_sid, c.name.as_str()))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(names[&reserved.0], "time_3");
    assert_eq!(names[&case_distinct.0], "Time");
    assert_eq!(names[&explicit_suffix.0], "time_2");
}

#[test]
fn to_workspace_named_time_preserves_sample_time_column() {
    check("ToWorkspace");
}
#[test]
fn display_named_time_preserves_sample_time_column() {
    check("Display");
}
#[test]
fn root_outport_named_time_preserves_sample_time_column() {
    check("Outport");
}
