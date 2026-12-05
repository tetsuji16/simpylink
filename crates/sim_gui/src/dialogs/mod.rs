//! Dialog states (egui independent) and their egui views.
pub mod block_params;
pub mod model_settings;
pub mod quick_insert;
pub mod variables;

/// Dialog buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogButton {
    /// Apply the changes and close.
    Ok,
    /// Discard the changes and close.
    Cancel,
    /// Apply the changes and keep the dialog open.
    Apply,
}

/// Result of pressing a dialog button.
#[derive(Debug, Clone, PartialEq)]
pub enum DialogOutcome {
    /// Keep the dialog open (e.g. there are errors).
    KeepOpen,
    /// Close without changing the model.
    Close,
    /// Run the command, then close.
    CloseAndExecute(sim_core::edit::Command),
    /// Run the command and keep the dialog open.
    Execute(sim_core::edit::Command),
}
