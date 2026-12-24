//! #172: Display and To Workspace log channels; Data Type Conversion rounds in double.
use sim_integration::e2e::{assert_close, simulate_model};
use sim_integration::load_fixture;

#[test]
fn sinks_and_conversions_match_the_expected_values() {
    let m = load_fixture("sinks_dtc");
    let compiled = sim_ir::compile(&m).unwrap();
    let ignored: Vec<_> = compiled
        .diagnostics
        .iter()
        .filter(|d| d.code == "W_DATA_TYPE_IGNORED")
        .collect();
    assert_eq!(ignored.len(), 1, "{:?}", compiled.diagnostics);
    assert!(ignored[0].message.contains("fixdt(1,16,15)"));
    let r = simulate_model(&m).unwrap();
    let names: Vec<_> = r.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["Scope/1", "Display", "y", "w"]);
    assert_close(&r.channels[0].values, &[0.0, 0.5, 1.0], 1e-12);
    assert_close(&r.channels[1].values, &[0.0, 1.0, 2.0], 0.0);
    assert_close(&r.channels[2].values, &[0.0, 1.0, 2.0], 0.0);
    assert_close(&r.channels[3].values, &[44.0, 44.0, 44.0], 0.0);
}

#[test]
fn duplicate_variable_names_are_qualified_with_the_sid() {
    let mut m = load_fixture("sinks_dtc");
    for b in &mut m.root.blocks {
        if b.block_type == "ToWorkspace" {
            b.params.insert("VariableName".into(), "y".into());
        }
    }
    let ir = sim_ir::compile(&m).unwrap().ir;
    let names: Vec<_> = ir.logs.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, vec!["Scope/1", "Display", "y (SID 6)", "y (SID 9)"]);
}

#[test]
fn integer_conversion_modes() {
    // Saturation and rounding of the integer conversions, checked through Simulink's
    // rules: (input, type, rounding, saturate, expected).
    let cases = [
        ("-2.5", "int8", "Round", "off", -3.0),
        // Adjacent representable doubles around the exact half-step. Adding 0.5
        // first can round a value below the boundary to the integer above it.
        ("0.49999999999999994", "int8", "Nearest", "off", 0.0),
        ("0.49999999999999994", "int8", "Round", "off", 0.0),
        ("-0.49999999999999994", "int8", "Round", "off", 0.0),
        ("0.5", "int8", "Nearest", "off", 1.0),
        ("0.5", "int8", "Round", "off", 1.0),
        ("-0.5", "int8", "Nearest", "off", 0.0),
        ("-0.5", "int8", "Round", "off", -1.0),
        ("0.5000000000000001", "int8", "Nearest", "off", 1.0),
        ("-0.5000000000000001", "int8", "Nearest", "off", -1.0),
        ("0.5000000000000001", "int8", "Round", "off", 1.0),
        ("-0.5000000000000001", "int8", "Round", "off", -1.0),
        ("1.5", "int8", "Nearest", "off", 2.0),
        ("-1.5", "int8", "Nearest", "off", -1.0),
        ("1.5", "int8", "Round", "off", 2.0),
        ("-1.5", "int8", "Round", "off", -2.0),
        ("127.5", "int8", "Nearest", "on", 127.0),
        ("127.5", "int8", "Nearest", "off", -128.0),
        ("-128.5", "int8", "Round", "on", -128.0),
        ("-128.5", "int8", "Round", "off", 127.0),
        ("255.5", "uint8", "Round", "off", 0.0),
        ("9007199254740994", "uint8", "Round", "off", 2.0),
        ("-9007199254740994", "uint8", "Nearest", "off", 254.0),
        ("2.5", "int8", "Convergent", "off", 2.0),
        ("-2.5", "int8", "Nearest", "off", -2.0),
        ("2.1", "int8", "Ceiling", "off", 3.0),
        ("-2.7", "int8", "Zero", "off", -2.0),
        ("300", "int8", "Zero", "on", 127.0),
        ("-5", "uint8", "Zero", "on", 0.0),
        ("-1", "uint8", "Zero", "off", 255.0),
        ("0.2", "boolean", "Zero", "off", 1.0),
        ("0.2", "double", "Zero", "off", 0.2),
    ];
    for (value, ty, rnd, sat, expected) in cases {
        let mut m = load_fixture("sinks_dtc");
        for b in &mut m.root.blocks {
            match b.name.as_str() {
                "Constant" => {
                    b.params.insert("Value".into(), value.into());
                }
                "Data Type Conversion2" => {
                    b.params.insert("OutDataTypeStr".into(), ty.into());
                    b.params.insert("RndMeth".into(), rnd.into());
                    b.params
                        .insert("SaturateOnIntegerOverflow".into(), sat.into());
                }
                _ => {}
            }
        }
        let r = simulate_model(&m).unwrap();
        assert_eq!(
            r.channels[3].values,
            vec![expected; r.time.len()],
            "{value} {ty} {rnd} {sat}"
        );
    }
}
