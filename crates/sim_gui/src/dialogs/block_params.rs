//! Block Parameters dialog.
use super::{DialogButton, DialogOutcome};
use sim_core::edit::Command;
use sim_core::ids::BlockId;
use sim_core::library::{spec, validate_param_in, ParamKind};
use sim_core::model::Model;
use sim_core::path::SystemPath;
use sim_core::workspace::Workspace;
use std::collections::BTreeMap;

/// One editable field.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamField {
    /// Parameter name.
    pub name: String,
    /// Label shown next to the field.
    pub label: String,
    /// Current text.
    pub value: String,
    /// Text when the dialog was opened or last applied.
    pub original: String,
    /// How the text is validated.
    pub kind: ParamKind,
    /// Validation message; `None` when the text is valid.
    pub error: Option<String>,
}

/// Dialog state.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamDialogState {
    /// System that contains the block.
    pub path: SystemPath,
    /// The block being edited.
    pub block: BlockId,
    /// Window title.
    pub title: String,
    /// Editable block display name. LF is significant and never normalized.
    pub display_name: String,
    original_name: String,
    /// Name validation error, when the draft would be rejected.
    pub name_error: Option<String>,
    /// Block type, shown in the header.
    pub block_type: String,
    /// Block description, shown in the header.
    pub description: String,
    /// One field per parameter, in dialog order.
    pub fields: Vec<ParamField>,
    /// Model variables used to validate expressions (empty if they do not evaluate).
    pub workspace: Workspace,
}

impl ParamDialogState {
    /// Opens for a block (None if unknown).
    pub fn open(model: &Model, path: &SystemPath, block: BlockId) -> Option<Self> {
        let b = model.system(path)?.block(block)?;
        let s = spec(&b.block_type)?;
        let workspace =
            Workspace::from_definitions(&model.variables).unwrap_or_else(|_| Workspace::new());
        let fields = s
            .params
            .iter()
            .map(|p| {
                let v = b
                    .params
                    .get(p.name)
                    .cloned()
                    .unwrap_or_else(|| p.default.to_string());
                ParamField {
                    name: p.name.into(),
                    label: p.label.into(),
                    value: v.clone(),
                    original: v.clone(),
                    kind: p.kind,
                    error: validate_param_in(p.kind, &v, &workspace).err(),
                }
            })
            .collect();
        let mut dialog = ParamDialogState {
            path: path.clone(),
            block,
            title: format!("Block Parameters: {}", b.name),
            display_name: b.name.clone(),
            original_name: b.name.clone(),
            name_error: None,
            block_type: b.block_type.clone(),
            description: s.description.into(),
            fields,
            workspace,
        };
        dialog.revalidate();
        Some(dialog)
    }
    /// Sets a field value and revalidates it.
    pub fn set_value(&mut self, index: usize, value: String) {
        if let Some(f) = self.fields.get_mut(index) {
            f.value = value;
        }
        self.revalidate();
    }
    /// Recomputes the error of every field, including the port-count limit.
    ///
    /// `validate_param` only checks a value on its own; `Mux` with `Inputs = 257` is a
    /// positive integer but would make `port_counts` fail, and the ports would then
    /// disappear from the canvas. Checking the block's ports here keeps the model and
    /// the drawing consistent.
    fn revalidate(&mut self) {
        for f in &mut self.fields {
            f.error = validate_param_in(f.kind, &f.value, &self.workspace).err();
        }
        if let Some((index, message)) = self.port_count_error() {
            if let Some(f) = self.fields.get_mut(index) {
                f.error = Some(message);
            }
        }
    }
    /// The fields as a parameter map, as `port_counts` would see them.
    fn params(&self) -> BTreeMap<String, String> {
        self.fields
            .iter()
            .map(|f| (f.name.clone(), f.value.clone()))
            .collect()
    }
    /// The fields with their original values.
    fn original_params(&self) -> BTreeMap<String, String> {
        self.fields
            .iter()
            .map(|f| (f.name.clone(), f.original.clone()))
            .collect()
    }
    /// Field index and message when the edited values would give invalid port counts.
    ///
    /// The message is attributed to the field that causes it. Values that were not
    /// edited are never blamed, so a model that is already inconsistent can still be
    /// closed; but an edited value that is invalid on its own is always reported, even
    /// when the value it replaced was invalid too (257 -> 258 on a broken model).
    fn port_count_error(&self) -> Option<(usize, String)> {
        let ports = spec(&self.block_type)?.ports;
        let mut params = self.params();
        let Err(message) = ports(&params) else {
            return None;
        };
        // Prefer the field whose revert alone makes the block valid.
        for (index, f) in self.fields.iter().enumerate() {
            if f.value == f.original {
                continue;
            }
            params.insert(f.name.clone(), f.original.clone());
            let reverted_ok = ports(&params).is_ok();
            params.insert(f.name.clone(), f.value.clone());
            if reverted_ok {
                return Some((index, message));
            }
        }
        // Otherwise blame the first edited field that is invalid on its own.
        let original = self.original_params();
        for (index, f) in self.fields.iter().enumerate() {
            if f.value == f.original {
                continue;
            }
            let mut alone = original.clone();
            alone.insert(f.name.clone(), f.value.clone());
            if let Err(message) = ports(&alone) {
                return Some((index, message));
            }
        }
        None
    }
    /// Edits the name, preserving its exact spelling and line breaks.
    pub fn set_display_name(&mut self, name: String, model: &Model) {
        self.display_name = name;
        self.refresh_name_conflicts(model);
    }

    /// Refreshes the owner name and exact sibling conflicts from the live model.
    /// A modeless dialog can stay open across Undo/Redo and toolbar commands.
    pub fn refresh_name_conflicts(&mut self, model: &Model) {
        let Some(system) = model.system(&self.path) else {
            self.name_error = Some("block's system no longer exists".into());
            return;
        };
        let Some(block) = system.block(self.block) else {
            self.name_error = Some("block no longer exists".into());
            return;
        };
        if block.name != self.original_name {
            if self.display_name != self.original_name {
                self.name_error = Some(
                    "block name changed while editing; cancel or restore the original draft".into(),
                );
                return;
            }
            // No pending name edit: track Undo/Redo or another command without
            // turning a stale display into an accidental rename on Apply.
            self.original_name = block.name.clone();
            self.display_name = block.name.clone();
            self.title = format!("Block Parameters: {}", block.name);
        }
        self.name_error = if self.display_name == self.original_name {
            None
        } else if let Some(message) = sim_core::validate::block_name_error(&self.display_name) {
            Some(message.into())
        } else if system
            .blocks
            .iter()
            .any(|sibling| sibling.sid != self.block && sibling.name == self.display_name)
        {
            Some("block name already used in this system".into())
        } else {
            None
        };
    }

    /// True if any field is invalid.
    pub fn has_errors(&self) -> bool {
        self.name_error.is_some() || self.fields.iter().any(|f| f.error.is_some())
    }
    /// Changed fields.
    pub fn changed(&self) -> Vec<(String, Option<String>)> {
        self.fields
            .iter()
            .filter(|f| f.value != f.original)
            .map(|f| (f.name.clone(), Some(f.value.clone())))
            .collect()
    }
    fn changed_command(&self) -> Option<Command> {
        let mut commands = Vec::new();
        if self.display_name != self.original_name {
            commands.push(Command::RenameBlock {
                path: self.path.clone(),
                block: self.block,
                name: self.display_name.clone(),
            });
        }
        let params = self.changed();
        if !params.is_empty() {
            commands.push(Command::SetParams {
                path: self.path.clone(),
                block: self.block,
                params,
            });
        }
        match commands.len() {
            0 => None,
            1 => commands.pop(),
            _ => Some(Command::Batch {
                label: "Block parameters and name".into(),
                commands,
            }),
        }
    }

    /// Button press.
    pub fn press(&mut self, button: DialogButton) -> DialogOutcome {
        match button {
            DialogButton::Cancel => DialogOutcome::Close,
            _ if self.has_errors() => DialogOutcome::KeepOpen,
            DialogButton::Ok => self
                .changed_command()
                .map_or(DialogOutcome::Close, DialogOutcome::CloseAndExecute),
            DialogButton::Apply => {
                let Some(command) = self.changed_command() else {
                    return DialogOutcome::KeepOpen;
                };
                for f in &mut self.fields {
                    f.original = f.value.clone();
                }
                self.original_name = self.display_name.clone();
                self.title = format!("Block Parameters: {}", self.display_name);
                DialogOutcome::Execute(command)
            }
        }
    }
}
