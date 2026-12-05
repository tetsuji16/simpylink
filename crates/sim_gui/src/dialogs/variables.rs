//! Model Variables dialog (#157): add, edit and remove `Model::variables`.
use super::{DialogButton, DialogOutcome};
use sim_core::edit::Command;
use sim_core::expr::Value;
use sim_core::workspace::{is_valid_variable_name, Workspace};
use std::collections::BTreeMap;

/// One row of the table.
#[derive(Debug, Clone, PartialEq)]
pub struct VariableRow {
    /// Variable name (`K`, `az.Umax`).
    pub name: String,
    /// Expression text (`3`, `K*2`, `[1 2; 3 4]`).
    pub expr: String,
}

/// Dialog state.
#[derive(Debug, Clone, PartialEq)]
pub struct VariablesDialog {
    /// Rows in display order.
    pub rows: Vec<VariableRow>,
    /// Variables as they were when opened or last applied.
    pub original: BTreeMap<String, String>,
    /// Row index → error (invalid name, duplicate name, evaluation error).
    pub errors: BTreeMap<usize, String>,
    /// Report of the last "Import from .m…" (imported count and skipped lines).
    pub import_note: Vec<String>,
}

/// What the user did in the dialog this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariablesEvent {
    /// OK / Cancel / Apply.
    Button(DialogButton),
    /// "Import from .m…": the caller asks for a file and calls [`VariablesDialog::import_m`].
    ImportM,
}

impl VariablesDialog {
    /// Opens with `vars`, one row per variable in name order.
    pub fn new(vars: &BTreeMap<String, String>) -> Self {
        VariablesDialog {
            rows: vars
                .iter()
                .map(|(name, expr)| VariableRow {
                    name: name.clone(),
                    expr: expr.clone(),
                })
                .collect(),
            original: vars.clone(),
            errors: BTreeMap::new(),
            import_note: vec![],
        }
    }

    /// Adds the assignments of a `.m` script (#158): an existing row with the same name
    /// gets the new expression, other names become new rows. Skipped lines are listed
    /// in `import_note`.
    pub fn import_m(&mut self, file: &str, m: &sim_core::workspace::MImport) {
        for (name, expr) in &m.assignments {
            match self.rows.iter_mut().find(|r| r.name.trim() == name) {
                Some(r) => r.expr = expr.clone(),
                None => self.rows.push(VariableRow {
                    name: name.clone(),
                    expr: expr.clone(),
                }),
            }
        }
        self.errors.clear();
        self.import_note = vec![format!(
            "Imported {} variables from {file} ({} lines skipped)",
            m.assignments.len(),
            m.skipped.len()
        )];
        self.import_note.extend(
            m.skipped
                .iter()
                .map(|(n, line)| format!("  line {n}: {line}")),
        );
    }

    /// Appends an empty row (name "", expression "0").
    pub fn add_row(&mut self) {
        self.rows.push(VariableRow {
            name: String::new(),
            expr: "0".into(),
        });
    }

    /// Removes row `i` (ignored when out of range).
    pub fn remove_row(&mut self, i: usize) {
        if i < self.rows.len() {
            self.rows.remove(i);
        }
        self.errors.clear();
    }

    /// Rows that are not blank, with their indices.
    fn filled(&self) -> impl Iterator<Item = (usize, &VariableRow)> {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, r)| !(r.name.trim().is_empty() && r.expr.trim().is_empty()))
    }

    /// Checks every row; returns the new variable map when there is no error.
    pub fn validate(&mut self) -> Option<BTreeMap<String, String>> {
        self.errors.clear();
        let mut map: BTreeMap<String, String> = BTreeMap::new();
        let mut row_of: BTreeMap<String, usize> = BTreeMap::new();
        let filled: Vec<(usize, VariableRow)> =
            self.filled().map(|(i, r)| (i, r.clone())).collect();
        for (i, r) in filled {
            let name = r.name.trim().to_string();
            if !is_valid_variable_name(&name) {
                self.errors.insert(i, "invalid variable name".into());
            } else if row_of.contains_key(&name) {
                self.errors.insert(i, "duplicate name".into());
            } else {
                row_of.insert(name.clone(), i);
                map.insert(name, r.expr.trim().to_string());
            }
        }
        if let Err(errs) = Workspace::from_definitions(&map) {
            for e in errs {
                if let Some(&i) = row_of.get(&e.name) {
                    self.errors.entry(i).or_insert(e.message);
                }
            }
        }
        self.errors.is_empty().then_some(map)
    }

    /// Button press, with the same rules as the Model Settings dialog: OK applies and
    /// closes, Apply applies and stays open, Cancel closes. No command when unchanged.
    pub fn press(&mut self, b: DialogButton) -> DialogOutcome {
        if b == DialogButton::Cancel {
            return DialogOutcome::Close;
        }
        let Some(map) = self.validate() else {
            return DialogOutcome::KeepOpen;
        };
        if map == self.original {
            return if b == DialogButton::Ok {
                DialogOutcome::Close
            } else {
                DialogOutcome::KeepOpen
            };
        }
        let cmd = Command::SetVariables {
            variables: map.clone(),
        };
        if b == DialogButton::Ok {
            DialogOutcome::CloseAndExecute(cmd)
        } else {
            self.original = map;
            DialogOutcome::Execute(cmd)
        }
    }

    /// Value column: row index → evaluated value (`3`, `[1 2; 3 4]`) or the error.
    pub fn preview(&self) -> BTreeMap<usize, String> {
        let mut map = BTreeMap::new();
        let mut row_of = BTreeMap::new();
        let mut out = BTreeMap::new();
        for (i, r) in self.filled() {
            let name = r.name.trim().to_string();
            if !is_valid_variable_name(&name) {
                out.insert(i, "invalid variable name".to_string());
            } else if row_of.contains_key(&name) {
                out.insert(i, "duplicate name".to_string());
            } else {
                row_of.insert(name.clone(), i);
                map.insert(name, r.expr.trim().to_string());
            }
        }
        match Workspace::from_definitions(&map) {
            Ok(ws) => {
                for (name, i) in &row_of {
                    if let Some(v) = ws.get(name) {
                        out.insert(*i, format_value(v));
                    }
                }
            }
            Err(errs) => {
                let ws = Workspace::new();
                let failed: BTreeMap<&str, &str> = errs
                    .iter()
                    .map(|e| (e.name.as_str(), e.message.as_str()))
                    .collect();
                for (name, i) in &row_of {
                    let text = match failed.get(name.as_str()) {
                        Some(m) => m.to_string(),
                        // Evaluates on its own once the other rows are fixed.
                        None => map
                            .get(name)
                            .and_then(|e| sim_core::expr::parse_value_in(e, &ws).ok())
                            .map(|v| format_value(&v))
                            .unwrap_or_else(|| "…".into()),
                    };
                    out.insert(*i, text);
                }
            }
        }
        out
    }
}

/// `3`, `1.5`, or `[1 2; 3 4]`.
pub fn format_value(v: &Value) -> String {
    match v {
        Value::Scalar(x) => format!("{x}"),
        Value::Matrix(m) => {
            let rows: Vec<String> = (0..m.rows)
                .map(|r| {
                    (0..m.cols)
                        .map(|c| format!("{}", m.get(r, c)))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect();
            format!("[{}]", rows.join("; "))
        }
    }
}

/// Draws the dialog; returns what the user did, if anything.
pub fn show(ctx: &egui::Context, d: &mut VariablesDialog) -> Option<VariablesEvent> {
    let mut pressed = None;
    let preview = d.preview();
    let mut remove = None;
    let mut changed = false;
    egui::Window::new("Model Variables")
        .collapsible(false)
        .resizable(true)
        .show(ctx, |ui| {
            egui::Grid::new("model_variables")
                .num_columns(4)
                .striped(true)
                .show(ui, |ui| {
                    ui.strong("Name");
                    ui.strong("Expression");
                    ui.strong("Value");
                    ui.label("");
                    ui.end_row();
                    for (i, r) in d.rows.iter_mut().enumerate() {
                        changed |= ui.text_edit_singleline(&mut r.name).changed();
                        changed |= ui.text_edit_singleline(&mut r.expr).changed();
                        let text = preview.get(&i).cloned().unwrap_or_default();
                        match d.errors.get(&i) {
                            Some(e) => {
                                ui.colored_label(egui::Color32::from_rgb(0xC0, 0x20, 0x20), e)
                            }
                            None => ui.label(text),
                        };
                        if ui.small_button("Delete").clicked() {
                            remove = Some(i);
                        }
                        ui.end_row();
                    }
                });
            ui.label(
                egui::RichText::new(
                    "Parameters may refer to these names, e.g. Gain = K or SampleTime = Ts.",
                )
                .small(),
            );
            if !d.import_note.is_empty() {
                egui::ScrollArea::vertical()
                    .max_height(100.0)
                    .show(ui, |ui| {
                        for l in &d.import_note {
                            ui.label(egui::RichText::new(l).small());
                        }
                    });
            }
            ui.horizontal(|ui| {
                if ui.button("Add").clicked() {
                    changed = true;
                    d.add_row();
                }
                if ui.button("Import from .m…").clicked() {
                    pressed = Some(VariablesEvent::ImportM);
                }
                for (t, b) in [
                    ("OK", DialogButton::Ok),
                    ("Cancel", DialogButton::Cancel),
                    ("Apply", DialogButton::Apply),
                ] {
                    if ui.button(t).clicked() {
                        pressed = Some(VariablesEvent::Button(b));
                    }
                }
            });
        });
    if let Some(i) = remove {
        d.remove_row(i);
    } else if changed {
        d.errors.clear();
    }
    pressed
}
