//! A code generation command must not overwrite the model it just loaded.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn model_bytes() -> Vec<u8> {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/models/step_gain_scope.json");
    std::fs::read(fixture).unwrap()
}
fn codegen(input: &Path, output: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_simpylink"))
        .arg("codegen")
        .arg(input)
        .arg("-o")
        .arg(output)
        .output()
        .unwrap()
}
fn rejected_alias(mode: u8) {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("model.json");
    let original = model_bytes();
    std::fs::write(&source, &original).unwrap();
    let output = match mode {
        0 => source.clone(),
        1 => {
            let sub = dir.path().join("sub");
            std::fs::create_dir(&sub).unwrap();
            sub.join("..").join("model.json")
        }
        _ => dir.path().join("new_sub").join("..").join("model.json"),
    };
    let entries = || {
        std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let before = entries();
    let result = codegen(&source, &output);
    assert_eq!(
        entries(),
        before,
        "rejected alias must not create files or directories (mode {mode})"
    );
    let saved = std::fs::read(&source).unwrap();
    assert!(
        saved == original,
        "input changed: mode {mode}, exit {:?}, stdout {:?}, stderr {:?}, new prefix {:?}",
        result.status.code(),
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr),
        String::from_utf8_lossy(&saved[..saved.len().min(80)])
    );
    assert_eq!(result.status.code(), Some(4), "{:?}", result);
    assert!(!String::from_utf8_lossy(&result.stdout).contains("wrote "));
    let err = String::from_utf8_lossy(&result.stderr);
    assert!(
        err.starts_with("error[E_IO]:") && err.contains("input model"),
        "{err}"
    );
}
#[test]
fn codegen_refuses_the_input_path() {
    rejected_alias(0);
}
#[test]
fn codegen_refuses_an_existing_relative_component_alias() {
    rejected_alias(1);
}
#[test]
fn codegen_refuses_an_alias_with_a_new_parent_component() {
    rejected_alias(2);
}

#[test]
fn codegen_keeps_distinct_output_creation_and_overwrite_workflow() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("model.json");
    let original = model_bytes();
    std::fs::write(&source, &original).unwrap();
    let output = dir.path().join("nested").join("generated.py");
    let first = codegen(&source, &output);
    assert_eq!(first.status.code(), Some(0), "{first:?}");
    let expected = std::fs::read(&output).unwrap();
    assert!(!expected.is_empty());
    std::fs::write(&output, b"# old script\n").unwrap();
    let replacement = codegen(&source, &output);
    assert_eq!(replacement.status.code(), Some(0), "{replacement:?}");
    assert_eq!(std::fs::read(&output).unwrap(), expected);
    assert_eq!(std::fs::read(&source).unwrap(), original);
    assert!(sim_core::json::load_from_path(&source).is_ok());
}

#[test]
fn codegen_keeps_distinct_output_with_a_missing_parent_component() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("model.json");
    let original = model_bytes();
    std::fs::write(&source, &original).unwrap();

    // A missing parent followed by .. is not itself an error: the selected
    // output must still be created/replaced at the actual distinct path.
    let path = dir.path().join("generated.py");
    let output = dir.path().join("new_sub").join("..").join("generated.py");
    let first = codegen(&source, &output);
    assert_eq!(first.status.code(), Some(0), "{first:?}");
    let expected = std::fs::read(&path).unwrap();
    assert!(!expected.is_empty());

    std::fs::write(&path, b"# old script\n").unwrap();
    let another = dir.path().join("other_sub").join("..").join("generated.py");
    let second = codegen(&source, &another);
    assert_eq!(second.status.code(), Some(0), "{second:?}");
    assert_eq!(std::fs::read(&path).unwrap(), expected);
    assert_eq!(std::fs::read(&source).unwrap(), original);
}
