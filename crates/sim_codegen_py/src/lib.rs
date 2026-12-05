//! sim_codegen_py: SimIr → standalone Python (generator format 1, DES-04).
#![warn(missing_docs)]

pub mod emit;
pub mod generate;
pub mod runtime;

pub use generate::generate;

/// Options for code generation.
#[derive(Debug, Clone, PartialEq)]
pub struct CodegenOptions {
    /// Version string written in the generated file header.
    pub generator_version: String,
}

impl Default for CodegenOptions {
    fn default() -> Self {
        CodegenOptions {
            generator_version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }
}

/// Generated file.
#[derive(Debug, Clone, PartialEq)]
pub struct GeneratedCode {
    /// Suggested file name, e.g. `model_name.py`.
    pub file_name: String,
    /// Complete Python source text.
    pub source: String,
}

/// Generation failure.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CodegenError {
    #[error("unsupported block '{name}' (type {block_type}) in code generation")]
    /// A block kind the generator cannot emit.
    UnsupportedBlock {
        /// Block name.
        name: String,
        /// Simulink block type.
        block_type: String,
    },
    #[error("invalid number {0} (NaN cannot be generated)")]
    /// A number that has no Python literal (NaN).
    InvalidNumber(String),
    /// The IR is inconsistent (a compiler bug), e.g. it refers to a signal it does not declare.
    #[error("internal error: {0}")]
    Internal(String),
}

/// Returns the crate name. Used only by the workspace smoke test.
pub fn crate_name() -> &'static str {
    "sim_codegen_py"
}
