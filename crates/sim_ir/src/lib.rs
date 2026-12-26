//! sim_ir: compiles a `sim_core` model into a Simulation IR (DES-03).
#![warn(missing_docs)]

pub mod compile;
mod decimal;
pub mod graph;
pub mod lower;
pub mod naming;
mod pulse;
pub mod realize;
mod repeating;
pub mod sample_time;
pub mod sort;
pub mod types;
pub mod width;

pub use compile::{compile, solver_method, CompileFailure, CompiledModel};
pub use types::*;

/// Returns the crate name. Used only by the workspace smoke test.
pub fn crate_name() -> &'static str {
    "sim_ir"
}
