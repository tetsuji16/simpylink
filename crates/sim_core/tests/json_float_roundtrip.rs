//! Author-owned finite model numbers must survive serialization exactly.
use sim_core::json::{from_json_str, load_from_path, save_to_path, to_json_string};
use sim_core::model::Model;

#[test]
fn finite_decimal_config_matches_independent_rust_parse() {
    let base = to_json_string(&Model::new("precise"));
    let mut mismatch = Vec::new();
    let cases = [
        "0.1",
        "0.3",
        "0.12345678901234567",
        "0.12345678901234568",
        "0.10000000000000002",
        "0.10000000000000003",
        "0.3333333333333333",
        "0.6666666666666666",
        "0.9999999999999999",
        "0.010000000000000002",
        "0.3141592653589793",
        "0.2718281828459045",
        "0.1234567890123456",
        "0.8765432109876543",
        "0.125",
        "0.5",
        "1.0",
    ];
    for raw in cases {
        let text = base.replace("\"output_step\": 0.01", &format!("\"output_step\": {raw}"));
        assert_ne!(text, base, "fixture did not insert {raw}");
        let actual = from_json_str(&text).unwrap().config.output_step;
        let want = raw.parse::<f64>().unwrap();
        if actual.to_bits() != want.to_bits() {
            mismatch.push(format!(
                "{raw}: actual={actual:.17e} ({:016x}) expected={want:.17e} ({:016x})",
                actual.to_bits(),
                want.to_bits()
            ));
        }
    }
    assert!(
        mismatch.is_empty(),
        "{} literal mismatches:\n{}",
        mismatch.len(),
        mismatch.join("\n")
    );
}

#[test]
fn finite_nontrivial_model_config_is_bit_exact_after_file_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("model.json");
    let mut model = Model::new("precise");
    // Deterministically cover ordinary fractional values (not malformed/extreme inputs).
    let mut state = 0x6a09e667f3bcc909u64;
    let mut mismatches = Vec::new();
    for _ in 0..256 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let x = 0.01 + ((state >> 11) as f64) / (1u64 << 53) as f64 * 0.98;
        model.config.output_step = x;
        save_to_path(&model, &path).unwrap();
        let actual = load_from_path(&path).unwrap().config.output_step;
        if actual.to_bits() != x.to_bits() {
            mismatches.push(format!(
                "{x:.17e} ({:016x}) -> {actual:.17e} ({:016x})",
                x.to_bits(),
                actual.to_bits()
            ));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} save/reopen mismatches; examples:\n{}",
        mismatches.len(),
        mismatches
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn solver_config_and_canvas_geometry_roundtrip_exact_bits() {
    use sim_core::{
        geom::{Point, Rect},
        model::SolverKind,
    };
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/models/first_order_lag.json");
    let mut model = load_from_path(&fixture).unwrap();
    let before_one = f64::from_bits(1.0f64.to_bits() - 1);
    let fractional = "0.12345678901234567".parse::<f64>().unwrap();
    model.config.start_time = -fractional;
    model.config.stop_time = before_one;
    model.config.output_step = fractional;
    model.config.solver = SolverKind::Ode4;
    model.config.fixed_step = Some(fractional);
    model.config.max_step = Some(before_one);
    model.config.rel_tol = fractional;
    model.config.abs_tol = before_one;
    model.root.blocks[0].position = Rect::new(-fractional, -0.0, before_one, 30.0 + fractional);
    let line = model
        .root
        .lines
        .iter_mut()
        .find(|line| !line.branches.is_empty())
        .unwrap();
    line.points = vec![Point::new(before_one, -fractional)];
    line.branches[0].tap.t = before_one;
    line.branches[0].points = vec![Point::new(-0.0, fractional)];
    let values = |m: &Model| {
        let c = &m.config;
        let p = m.root.blocks[0].position;
        let line = m
            .root
            .lines
            .iter()
            .find(|line| !line.branches.is_empty())
            .unwrap();
        vec![
            c.start_time,
            c.stop_time,
            c.output_step,
            c.fixed_step.unwrap(),
            c.max_step.unwrap(),
            c.rel_tol,
            c.abs_tol,
            p.left,
            p.top,
            p.right,
            p.bottom,
            line.points[0].x,
            line.points[0].y,
            line.branches[0].tap.t,
            line.branches[0].points[0].x,
            line.branches[0].points[0].y,
        ]
        .into_iter()
        .map(f64::to_bits)
        .collect::<Vec<_>>()
    };
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("precision.json");
    save_to_path(&model, &path).unwrap();
    let reloaded = load_from_path(&path).unwrap();
    assert_eq!(values(&reloaded), values(&model));
    // The second persisted representation is stable as well.
    let first = std::fs::read(&path).unwrap();
    save_to_path(&reloaded, &path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), first);
}

#[test]
fn nonfinite_or_missing_required_json_number_is_still_rejected() {
    let base = to_json_string(&Model::new("precise"));
    for raw in ["1e400", "-1e400", "NaN", "Infinity", "null"] {
        let text = base.replace("\"output_step\": 0.01", &format!("\"output_step\": {raw}"));
        assert_ne!(text, base);
        assert!(from_json_str(&text).is_err(), "{raw}");
    }
}
