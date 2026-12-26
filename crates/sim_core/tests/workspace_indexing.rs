//! Read-only scalar subscript conformance, MathWorks R2026b.
use sim_core::expr::{parse_value_in, Matrix, Value};
use sim_core::workspace::{parse_m_assignments, Workspace};
use std::collections::BTreeMap;

fn matrix(rows: usize, cols: usize, data: &[f64]) -> Value {
    Value::Matrix(Matrix {
        rows,
        cols,
        data: data.into(),
    })
}

fn defs(values: &[(&str, &str)]) -> BTreeMap<String, String> {
    values
        .iter()
        .map(|(k, v)| ((*k).into(), (*v).into()))
        .collect()
}

#[test]
fn scalar_indices_are_one_based_and_matrix_linear_order_is_column_major() {
    let mut ws = Workspace::new();
    ws.insert("A", matrix(2, 3, &[11.0, 12.0, 13.0, 21.0, 22.0, 23.0]));
    ws.insert("row", matrix(1, 3, &[4.0, 5.0, 6.0]));
    ws.insert("col", matrix(3, 1, &[7.0, 8.0, 9.0]));
    ws.insert("cfg.gain", Value::Scalar(10.0));
    ws.insert("i", Value::Scalar(2.0));
    ws.insert("nonfinite", matrix(1, 2, &[1e308, f64::INFINITY]));
    assert_eq!(
        parse_value_in("nonfinite(2)", &ws),
        Ok(Value::Scalar(f64::INFINITY))
    );
    assert!(
        parse_value_in("nonfinite(1)*10", &ws).is_err(),
        "an unselected Inf must not authorize overflow"
    );

    for (expr, want) in [
        ("A(1)", 11.0),
        ("A(2)", 21.0),
        ("A(3)", 12.0),
        ("A(4)", 22.0),
        ("A(5)", 13.0),
        ("A(6)", 23.0),
        ("A(2,3)", 23.0),
        ("A(i, 1+1)", 22.0),
        ("A(row(1)-3, col(1)-5)", 12.0),
        ("row(3)", 6.0),
        ("col(3,1)", 9.0),
        ("cfg.gain(1)", 10.0),
        ("cfg.gain(1,1)", 10.0),
        ("sin(0)+A(2)", 21.0),
    ] {
        assert_eq!(parse_value_in(expr, &ws), Ok(Value::Scalar(want)), "{expr}");
    }
    assert_eq!(
        parse_value_in("[A(2) A(1,3)]", &ws),
        Ok(matrix(1, 2, &[21.0, 13.0]))
    );
    // In a matrix literal a spaced parenthesis is a separate element.
    let scalar = parse_value_in("[cfg.gain (2)]", &ws);
    assert_eq!(scalar, Ok(matrix(1, 2, &[10.0, 2.0])));
}

#[test]
fn invalid_or_unsupported_subscripts_never_truncate_or_clamp() {
    let mut ws = Workspace::new();
    ws.insert("A", matrix(2, 3, &[11.0, 12.0, 13.0, 21.0, 22.0, 23.0]));
    ws.insert("empty", matrix(0, 0, &[]));
    ws.insert("malformed", matrix(usize::MAX, 2, &[1.0]));
    ws.insert("bad_scalar", matrix(1, 1, &[]));
    for expr in [
        "A(0)",
        "A(-1)",
        "A(1.5)",
        "A(1e300)",
        "A(inf)",
        "A(7)",
        "A(3,1)",
        "A(1,4)",
        "A()",
        "A(1,1,1)",
        "A([1 2])",
        "A(:)",
        "A(end)",
        "A(true)",
        "A(1)=2",
        "empty(1)",
        "malformed(1)",
        "A(bad_scalar)",
        "A(1,)",
        "A(1",
    ] {
        assert!(parse_value_in(expr, &ws).is_err(), "{expr}");
    }
    let nested = format!("{}1{}", "A(".repeat(100_000), ")".repeat(100_000));
    assert!(parse_value_in(&nested, &ws)
        .unwrap_err()
        .message
        .contains("nested too deeply"));
}

#[test]
fn indexed_values_participate_in_forward_dependency_order_and_shadow_functions() {
    let ws = Workspace::from_definitions(&defs(&[
        ("a", "z(2,3)"),
        ("b", "sin(2)"),
        ("c", "cos(0)"),
        ("d", "cfg.gain(k)"),
        ("cfg.gain", "[4 5 6]"),
        ("k", "3"),
        ("z", "[11 12 13;21 22 23]"),
        ("sin", "[7 8]"),
    ]))
    .unwrap();
    for (name, value) in [("a", 23.0), ("b", 8.0), ("c", 1.0), ("d", 6.0)] {
        assert_eq!(ws.get(name), Some(&Value::Scalar(value)));
    }
    assert_eq!(parse_value_in("sin(1)", &ws), Ok(Value::Scalar(7.0)));
    assert!(
        parse_value_in("sin(0)", &ws).is_err(),
        "shadowed function must not be called"
    );
    let err = Workspace::from_definitions(&defs(&[("a", "z(1)"), ("z", "missing")])).unwrap_err();
    assert!(err
        .iter()
        .any(|e| e.name == "a" && e.message.contains("depends on an invalid variable 'z'")));
    let err = Workspace::from_definitions(&defs(&[("a", "b(1)"), ("b", "a(1)"), ("c", "a(1)")]))
        .unwrap_err();
    for name in ["a", "b"] {
        assert!(
            err.iter()
                .any(|e| e.name == name && e.message.contains("cyclic definition (a -> b -> a)")),
            "{err:?}"
        );
    }
    assert!(err
        .iter()
        .any(|e| e.name == "c" && e.message.contains("depends on an invalid variable 'a'")));
}

#[test]
fn matlab_rhs_subscript_import_remains_read_only() {
    let imported = parse_m_assignments("z = [11 12;21 22]; a = z(2,1); z(1) = 100;");
    assert_eq!(
        imported.assignments,
        vec![
            ("z".into(), "[11 12;21 22]".into()),
            ("a".into(), "z(2,1)".into())
        ]
    );
    assert_eq!(imported.skipped.len(), 1);
    let ws = Workspace::from_definitions(&imported.assignments.into_iter().collect()).unwrap();
    assert_eq!(ws.get("a"), Some(&Value::Scalar(21.0)));
    assert_eq!(parse_value_in("z(1)", &ws), Ok(Value::Scalar(11.0)));
}

#[test]
fn a_later_defined_variable_shadows_the_builtin_at_every_reference() {
    let ws = Workspace::from_definitions(&defs(&[("a", "sin(1)"), ("sin", "[7 8]")])).unwrap();
    assert_eq!(ws.get("a"), Some(&Value::Scalar(7.0)));
}

#[test]
fn every_small_matrix_subscript_has_the_same_column_major_and_pair_identity() {
    let mut ws = Workspace::new();
    for rows in 1..=5 {
        for cols in 1..=7 {
            let data: Vec<f64> = (0..rows * cols).map(|i| i as f64 + 1.0).collect();
            ws.insert("A", matrix(rows, cols, &data));
            let mut k = 0;
            for col in 0..cols {
                for row in 0..rows {
                    k += 1;
                    let expected = Value::Scalar(data[row * cols + col]);
                    assert_eq!(
                        parse_value_in(&format!("A({k})"), &ws),
                        Ok(expected.clone())
                    );
                    assert_eq!(
                        parse_value_in(&format!("A({},{})", row + 1, col + 1), &ws),
                        Ok(expected)
                    );
                }
            }
            for invalid in [
                format!("A({})", k + 1),
                format!("A({},1)", rows + 1),
                format!("A(1,{})", cols + 1),
            ] {
                assert!(parse_value_in(&invalid, &ws).is_err());
            }
        }
    }
    for (expr, pos, message) in [
        ("A(1.0000000000000002)", 2, "positive integer"),
        ("A(1e-300)", 2, "positive integer"),
        ("A(1e20)", 2, "exceeds array bounds"),
        ("A(1,8)", 4, "exceeds array bounds"),
        ("A([1 2])", 2, "scalar subscripts"),
        ("A(end-1)", 2, "'end' index keyword"),
        ("A(true)", 2, "logical subscripts"),
    ] {
        let error = parse_value_in(expr, &ws).unwrap_err();
        assert_eq!(error.pos, pos, "{expr}: {error:?}");
        assert!(error.message.contains(message), "{expr}: {error:?}");
    }
}

#[test]
fn malformed_external_matrices_fail_before_transposing_or_indexing() {
    let mut ws = Workspace::new();
    ws.insert("A", matrix(1, 2, &[1.0, 2.0]));
    ws.insert("bad_scalar", matrix(1, 1, &[]));
    ws.insert("malformed", matrix(usize::MAX, 2, &[1.0]));
    ws.insert("wrong_length", matrix(2, 2, &[1.0]));
    for expr in [
        "A(bad_scalar')",
        "A(malformed')",
        "malformed'",
        "bad_scalar'",
        "wrong_length'",
        "wrong_length",
        "malformed",
    ] {
        let result = std::panic::catch_unwind(|| parse_value_in(expr, &ws));
        assert!(result.is_ok(), "panic evaluating {expr}");
        assert!(
            result.unwrap().is_err(),
            "malformed matrix accepted: {expr}"
        );
    }
}

#[test]
fn valid_empty_matrices_transpose_without_iterating_the_large_empty_dimension() {
    let mut ws = Workspace::new();
    ws.insert("tall", matrix(usize::MAX, 0, &[]));
    ws.insert("wide", matrix(0, usize::MAX, &[]));
    assert_eq!(parse_value_in("tall'", &ws), Ok(matrix(0, usize::MAX, &[])));
    assert_eq!(parse_value_in("wide'", &ws), Ok(matrix(usize::MAX, 0, &[])));
    assert!(parse_value_in("tall(1)", &ws).is_err());
    assert!(parse_value_in("wide(1,1)", &ws).is_err());
}
