//! Editing commands with inverse commands, and the Undo/Redo history.
use crate::geom::Rect;
use crate::ids::{BlockId, LineId};
use crate::library::port_counts;
use crate::model::{Block, Branch, Line, Model, Orientation, PortRef, SimConfig, System};
use crate::path::SystemPath;
use std::collections::{BTreeMap, BTreeSet};

// Direction is part of the key: an output and an input on the same block/port
// are independent endpoints.
type HistoricalPort = (LineId, bool, PortRef);

/// An inverse line edit with the exact out-of-range endpoints that already existed.
/// Only applying an edit can create this payload; a fresh command cannot opt out
/// of port validation. Missing blocks and input conflicts are never exempted.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoricalLineEdit {
    command: Box<Command>,
    invalid_ports: BTreeSet<HistoricalPort>,
}

/// A model edit. `apply` returns its inverse.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Adds a block.
    AddBlock {
        /// System to change.
        path: SystemPath,
        /// The new block; its SID must be unused.
        block: Block,
    },
    /// Deletes blocks and lines; lines attached to deleted blocks are cut back.
    DeleteItems {
        /// System to change.
        path: SystemPath,
        /// Blocks to delete.
        blocks: Vec<BlockId>,
        /// Lines to delete.
        lines: Vec<LineId>,
    },
    /// Inverse of `DeleteItems`: puts deleted items back.
    RestoreItems {
        /// System to change.
        path: SystemPath,
        /// Blocks to restore.
        blocks: Vec<Block>,
        /// Lines to restore.
        lines: Vec<Line>,
        /// Lines that were cut back, in their previous form.
        modified_lines: Vec<Line>,
    },
    /// Moves blocks (and the bend points between them) by an offset.
    MoveBlocks {
        /// System to change.
        path: SystemPath,
        /// Blocks to move.
        blocks: Vec<BlockId>,
        /// Horizontal offset in model units.
        dx: f64,
        /// Vertical offset in model units.
        dy: f64,
    },
    /// Sets a block's rectangle (resize).
    SetBlockPosition {
        /// System to change.
        path: SystemPath,
        /// Block to change.
        block: BlockId,
        /// New rectangle in model units.
        position: Rect,
    },
    /// Rotates or flips a block.
    SetOrientation {
        /// System to change.
        path: SystemPath,
        /// Block to change.
        block: BlockId,
        /// New orientation.
        orientation: Orientation,
    },
    /// Sets or removes block parameters.
    SetParams {
        /// System to change.
        path: SystemPath,
        /// Block to change.
        block: BlockId,
        /// (name, value) pairs; a `None` value removes the parameter.
        params: Vec<(String, Option<String>)>,
    },
    /// Renames a block.
    RenameBlock {
        /// System to change.
        path: SystemPath,
        /// Block to rename.
        block: BlockId,
        /// New name; must be unique in the system.
        name: String,
    },
    /// Adds a line.
    AddLine {
        /// System to change.
        path: SystemPath,
        /// The new line; its id must be unused.
        line: Line,
    },
    /// Removes a line.
    RemoveLine {
        /// System to change.
        path: SystemPath,
        /// Line to remove.
        line: LineId,
    },
    /// Replaces a line with the same id (route or branch edits).
    ReplaceLine {
        /// System to change.
        path: SystemPath,
        /// The new form of the line.
        line: Line,
    },
    /// Replays an inverse with previously diagnosed out-of-range line endpoints.
    HistoricalLineEdit(HistoricalLineEdit),
    /// Replaces the simulation settings.
    SetConfig {
        /// New settings.
        config: SimConfig,
    },
    /// Replaces all model variables; the inverse holds the previous map (#157).
    SetVariables {
        /// New variables: name → expression text.
        variables: BTreeMap<String, String>,
    },
    /// Several commands applied and undone as one step.
    Batch {
        /// Name shown in the Undo menu.
        label: String,
        /// Commands in application order.
        commands: Vec<Command>,
    },
}

/// Edit failure. The model is unchanged when an error is returned.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EditError {
    /// No ID can be allocated while keeping the next-ID counter representable.
    #[error("no free block or line id left")]
    IdSpaceExhausted,
    #[error("system not found")]
    /// The system path does not exist.
    SystemNotFound,
    #[error("block {0:?} not found")]
    /// The block does not exist.
    BlockNotFound(BlockId),
    #[error("line {0:?} not found")]
    /// The line does not exist.
    LineNotFound(LineId),
    #[error("block {0:?} already exists")]
    /// A block with this SID already exists.
    DuplicateBlock(BlockId),
    #[error("line {0:?} already exists")]
    /// A line with this id already exists.
    DuplicateLine(LineId),
    #[error("block name {0:?} already used")]
    /// Another block in the system has this name.
    DuplicateName(String),
    #[error("input port {0:?} is already connected")]
    /// The input port already has a source.
    InputAlreadyConnected(PortRef),
    /// A line endpoint names a port the block does not have.
    #[error("port {0:?} does not exist")]
    PortNotFound(PortRef),
}

/// Menu label of a command.
pub fn command_label(cmd: &Command) -> String {
    match cmd {
        Command::AddBlock { .. } => "Add Block",
        Command::DeleteItems { .. } => "Delete",
        Command::RestoreItems { .. } => "Restore",
        Command::MoveBlocks { .. } => "Move",
        Command::SetBlockPosition { .. } => "Resize",
        Command::SetOrientation { .. } => "Rotate",
        Command::SetParams { .. } => "Edit Parameters",
        Command::RenameBlock { .. } => "Rename",
        Command::AddLine { .. } => "Connect",
        Command::RemoveLine { .. } => "Delete Line",
        Command::ReplaceLine { .. } => "Edit Line",
        Command::HistoricalLineEdit(edit) => return command_label(&edit.command),
        Command::SetConfig { .. } => "Edit Configuration",
        Command::SetVariables { .. } => "Edit Variables",
        Command::Batch { label, .. } => return label.clone(),
    }
    .to_string()
}

fn prune_branches(bs: &[Branch], removed: &BTreeSet<BlockId>, changed: &mut bool) -> Vec<Branch> {
    let mut out = vec![];
    for b in bs {
        let children = prune_branches(&b.branches, removed, changed);
        let dst = match b.dst {
            Some(d) if removed.contains(&d.block) => {
                *changed = true;
                None
            }
            other => other,
        };
        if dst.is_none() && children.is_empty() {
            if b.dst.is_some() || !b.branches.is_empty() {
                *changed = true;
            }
            if b.dst.is_none() && b.branches.is_empty() {
                // already dangling: keep as it was
                out.push(b.clone());
            }
            continue;
        }
        out.push(Branch {
            tap: b.tap,
            points: b.points.clone(),
            dst,
            branches: children,
        });
    }
    out
}

/// Removes destinations pointing to `removed` blocks. None if unchanged.
pub fn prune_line(line: &Line, removed: &BTreeSet<BlockId>) -> Option<Line> {
    let mut changed = false;
    let branches = prune_branches(&line.branches, removed, &mut changed);
    let dst = match line.dst {
        Some(d) if removed.contains(&d.block) => {
            changed = true;
            None
        }
        other => other,
    };
    if !changed {
        return None;
    }
    let mut l = line.clone();
    l.dst = dst;
    l.branches = branches;
    Some(l)
}

fn sys_mut<'a>(m: &'a mut Model, p: &SystemPath) -> Result<&'a mut System, EditError> {
    m.system_mut(p).ok_or(EditError::SystemNotFound)
}

fn connected_inputs(sys: &System, except: Option<LineId>) -> BTreeSet<PortRef> {
    sys.lines
        .iter()
        .filter(|l| Some(l.id) != except)
        .flat_map(|l| l.destinations())
        .collect()
}

/// One endpoint of a line: the block must exist and must have that port.
///
/// Blocks whose port counts cannot be computed (unknown type, invalid parameter) are
/// left to `validate_model`, which reports them as its own diagnostics.
fn check_endpoint(
    sys: &System,
    p: PortRef,
    is_output: bool,
    check_port_range: bool,
) -> Result<(), EditError> {
    let block = sys
        .block(p.block)
        .ok_or(EditError::BlockNotFound(p.block))?;
    if !check_port_range {
        return Ok(());
    }
    let Ok(counts) = port_counts(block) else {
        return Ok(());
    };
    let available = if is_output {
        counts.outputs
    } else {
        counts.inputs
    };
    if p.port == 0 || p.port > available {
        return Err(EditError::PortNotFound(p));
    }
    Ok(())
}

/// No destination input of `line` may already be driven by another line.
/// `ignore` is the id of a line that is being replaced (its own inputs do not count).
fn check_inputs_free(sys: &System, line: &Line, ignore: Option<LineId>) -> Result<(), EditError> {
    let used = connected_inputs(sys, ignore);
    for d in line.destinations() {
        if used.contains(&d) {
            return Err(EditError::InputAlreadyConnected(d));
        }
    }
    Ok(())
}

/// Checks that every endpoint of `line` names an existing block and port of `sys`
/// and that no destination input is already driven by another line.
/// `ignore` is the id of a line that is being replaced (its own inputs do not count).
fn check_line_endpoints(
    sys: &System,
    line: &Line,
    ignore: Option<LineId>,
    check_port_range: bool,
    historical_ports: &BTreeSet<HistoricalPort>,
) -> Result<(), EditError> {
    let check_range =
        |p, is_output| check_port_range && !historical_ports.contains(&(line.id, is_output, p));
    check_endpoint(sys, line.src, true, check_range(line.src, true))?;
    for d in line.destinations() {
        check_endpoint(sys, d, false, check_range(d, false))?;
    }
    check_inputs_free(sys, line, ignore)
}

/// Capture only diagnosed range errors, not missing endpoints or unknown counts.
fn record_historical_ports(sys: &System, line: &Line, ports: &mut BTreeSet<HistoricalPort>) {
    let mut record = |p: PortRef, is_output| {
        if matches!(
            check_endpoint(sys, p, is_output, true),
            Err(EditError::PortNotFound(_))
        ) {
            ports.insert((line.id, is_output, p));
        }
    };
    record(line.src, true);
    for d in line.destinations() {
        record(d, false);
    }
}

fn historical_inverse(command: Command, invalid_ports: BTreeSet<HistoricalPort>) -> Command {
    if invalid_ports.is_empty() {
        command
    } else {
        Command::HistoricalLineEdit(HistoricalLineEdit {
            command: Box::new(command),
            invalid_ports,
        })
    }
}

/// Raises the next-id counters past every id in the model. [`ensure_id_space`] has
/// rejected ids equal to `u32::MAX` beforehand, so the additions cannot overflow.
fn bump_ids(m: &mut Model) {
    m.next_sid = m.next_sid.max(m.max_sid().saturating_add(1));
    m.next_line_id = m.next_line_id.max(m.max_line_id().saturating_add(1));
}

/// Rejects a command that would insert a block or line whose id leaves no room for
/// the next-id counter (`id == u32::MAX`). Checked before the model is touched.
fn ensure_id_space(cmd: &Command) -> Result<(), EditError> {
    fn line_ok(l: &Line) -> bool {
        l.id.0 != u32::MAX
    }
    fn system_ok(s: &System) -> bool {
        s.blocks.iter().all(block_ok) && s.lines.iter().all(line_ok)
    }
    fn block_ok(b: &Block) -> bool {
        b.sid.0 != u32::MAX && b.system.as_ref().is_none_or(system_ok)
    }
    let ok = match cmd {
        Command::AddBlock { block, .. } => block_ok(block),
        Command::RestoreItems {
            blocks,
            lines,
            modified_lines,
            ..
        } => {
            blocks.iter().all(block_ok)
                && lines.iter().all(line_ok)
                && modified_lines.iter().all(line_ok)
        }
        Command::AddLine { line, .. } | Command::ReplaceLine { line, .. } => line_ok(line),
        Command::HistoricalLineEdit(edit) => return ensure_id_space(&edit.command),
        _ => true,
    };
    if ok {
        Ok(())
    } else {
        Err(EditError::IdSpaceExhausted)
    }
}

fn translate_line(l: &mut Line, dx: f64, dy: f64) {
    fn rec(bs: &mut [Branch], dx: f64, dy: f64) {
        for b in bs {
            for p in &mut b.points {
                p.x += dx;
                p.y += dy;
            }
            rec(&mut b.branches, dx, dy);
        }
    }
    for p in &mut l.points {
        p.x += dx;
        p.y += dy;
    }
    rec(&mut l.branches, dx, dy);
}

/// Applies a command and returns its inverse.
pub fn apply(model: &mut Model, cmd: Command) -> Result<Command, EditError> {
    apply_with_historical_ports(model, cmd, &BTreeSet::new())
}

fn apply_with_historical_ports(
    model: &mut Model,
    cmd: Command,
    historical_ports: &BTreeSet<HistoricalPort>,
) -> Result<Command, EditError> {
    ensure_id_space(&cmd)?;
    match cmd {
        Command::AddBlock { path, block } => {
            let sys = sys_mut(model, &path)?;
            if sys.block(block.sid).is_some() {
                return Err(EditError::DuplicateBlock(block.sid));
            }
            if sys.block_by_name(&block.name).is_some() {
                return Err(EditError::DuplicateName(block.name));
            }
            let sid = block.sid;
            sys.insert_block_sorted(block);
            bump_ids(model);
            Ok(Command::DeleteItems {
                path,
                blocks: vec![sid],
                lines: vec![],
            })
        }
        Command::DeleteItems {
            path,
            blocks,
            lines,
        } => {
            let sys = sys_mut(model, &path)?;
            for id in &lines {
                if sys.line(*id).is_none() {
                    return Err(EditError::LineNotFound(*id));
                }
            }
            for sid in &blocks {
                if sys.block(*sid).is_none() {
                    return Err(EditError::BlockNotFound(*sid));
                }
            }
            let bset: BTreeSet<BlockId> = blocks.iter().copied().collect();
            let lset: BTreeSet<LineId> = lines.iter().copied().collect();
            let removed_blocks: Vec<Block> = sys
                .blocks
                .iter()
                .filter(|b| bset.contains(&b.sid))
                .cloned()
                .collect();
            let removed_lines: Vec<Line> = sys
                .lines
                .iter()
                .filter(|l| lset.contains(&l.id) || bset.contains(&l.src.block))
                .cloned()
                .collect();
            let rl: BTreeSet<LineId> = removed_lines.iter().map(|l| l.id).collect();
            // Capture historical endpoint diagnostics before removing their blocks.
            let mut invalid_ports = BTreeSet::new();
            for l in &removed_lines {
                record_historical_ports(sys, l, &mut invalid_ports);
            }
            let mut modified = vec![];
            let mut replacements = BTreeMap::new();
            for l in sys.lines.iter().filter(|l| !rl.contains(&l.id)) {
                if let Some(n) = prune_line(l, &bset) {
                    record_historical_ports(sys, l, &mut invalid_ports);
                    modified.push(l.clone());
                    replacements.insert(l.id, n);
                }
            }
            sys.blocks.retain(|b| !bset.contains(&b.sid));
            sys.lines.retain(|l| !rl.contains(&l.id));
            for l in &mut sys.lines {
                if let Some(n) = replacements.remove(&l.id) {
                    *l = n;
                }
            }
            Ok(historical_inverse(
                Command::RestoreItems {
                    path,
                    blocks: removed_blocks,
                    lines: removed_lines,
                    modified_lines: modified,
                },
                invalid_ports,
            ))
        }
        Command::RestoreItems {
            path,
            blocks,
            lines,
            modified_lines,
        } => {
            let sys = sys_mut(model, &path)?;
            for b in &blocks {
                if sys.block(b.sid).is_some() {
                    return Err(EditError::DuplicateBlock(b.sid));
                }
            }
            for l in &lines {
                if sys.line(l.id).is_some() {
                    return Err(EditError::DuplicateLine(l.id));
                }
            }
            for l in &modified_lines {
                if sys.line(l.id).is_none() {
                    return Err(EditError::LineNotFound(l.id));
                }
            }
            // Check the lines against the system as it will look once restored, before
            // touching the model: a single bad line must leave the model unchanged.
            let mut probe = sys.clone();
            for b in &blocks {
                probe.insert_block_sorted(b.clone());
            }
            for l in &modified_lines {
                if let Some(existing) = probe.line_mut(l.id) {
                    *existing = l.clone();
                }
            }
            // Only a captured inverse can restore an already diagnosed range
            // error. Fresh RestoreItems checks both sets of lines strictly.
            for l in &modified_lines {
                check_line_endpoints(&probe, l, Some(l.id), true, historical_ports)?;
            }
            for l in &lines {
                check_line_endpoints(&probe, l, None, true, historical_ports)?;
                probe.insert_line_sorted(l.clone());
            }
            let inv = Command::DeleteItems {
                path: path.clone(),
                blocks: blocks.iter().map(|b| b.sid).collect(),
                lines: lines.iter().map(|l| l.id).collect(),
            };
            for b in blocks {
                sys.insert_block_sorted(b);
            }
            for l in lines {
                sys.insert_line_sorted(l);
            }
            for l in modified_lines {
                if let Some(x) = sys.line_mut(l.id) {
                    *x = l;
                }
            }
            bump_ids(model);
            Ok(inv)
        }
        Command::MoveBlocks {
            path,
            blocks,
            dx,
            dy,
        } => {
            let sys = sys_mut(model, &path)?;
            for sid in &blocks {
                if sys.block(*sid).is_none() {
                    return Err(EditError::BlockNotFound(*sid));
                }
            }
            let set: BTreeSet<BlockId> = blocks.iter().copied().collect();
            for b in sys.blocks.iter_mut().filter(|b| set.contains(&b.sid)) {
                b.position = b.position.translated(dx, dy);
            }
            for l in sys.lines.iter_mut() {
                if set.contains(&l.src.block)
                    && l.destinations().iter().all(|d| set.contains(&d.block))
                {
                    translate_line(l, dx, dy);
                }
            }
            Ok(Command::MoveBlocks {
                path,
                blocks,
                dx: -dx,
                dy: -dy,
            })
        }
        Command::SetBlockPosition {
            path,
            block,
            position,
        } => {
            let sys = sys_mut(model, &path)?;
            let b = sys
                .block_mut(block)
                .ok_or(EditError::BlockNotFound(block))?;
            let old = b.position;
            b.position = position;
            Ok(Command::SetBlockPosition {
                path,
                block,
                position: old,
            })
        }
        Command::SetOrientation {
            path,
            block,
            orientation,
        } => {
            let sys = sys_mut(model, &path)?;
            let b = sys
                .block_mut(block)
                .ok_or(EditError::BlockNotFound(block))?;
            let old = b.orientation;
            b.orientation = orientation;
            Ok(Command::SetOrientation {
                path,
                block,
                orientation: old,
            })
        }
        Command::SetParams {
            path,
            block,
            params,
        } => {
            let sys = sys_mut(model, &path)?;
            let b = sys
                .block_mut(block)
                .ok_or(EditError::BlockNotFound(block))?;
            let mut inv = vec![];
            for (k, v) in params {
                let old = b.params.get(&k).cloned();
                match v {
                    Some(v) => {
                        b.params.insert(k.clone(), v);
                    }
                    None => {
                        b.params.remove(&k);
                    }
                }
                inv.push((k, old));
            }
            inv.reverse();
            Ok(Command::SetParams {
                path,
                block,
                params: inv,
            })
        }
        Command::RenameBlock { path, block, name } => {
            let sys = sys_mut(model, &path)?;
            if sys.blocks.iter().any(|b| b.name == name && b.sid != block) {
                return Err(EditError::DuplicateName(name));
            }
            let b = sys
                .block_mut(block)
                .ok_or(EditError::BlockNotFound(block))?;
            let old = std::mem::replace(&mut b.name, name);
            Ok(Command::RenameBlock {
                path,
                block,
                name: old,
            })
        }
        Command::AddLine { path, line } => {
            let sys = sys_mut(model, &path)?;
            if sys.line(line.id).is_some() {
                return Err(EditError::DuplicateLine(line.id));
            }
            // Keep AddLine's historical behavior: port ranges are diagnosed by model
            // validation, allowing users to connect blocks before fixing parameters.
            check_line_endpoints(sys, &line, None, false, historical_ports)?;
            let id = line.id;
            sys.insert_line_sorted(line);
            bump_ids(model);
            Ok(Command::RemoveLine { path, line: id })
        }
        Command::RemoveLine { path, line } => {
            let sys = sys_mut(model, &path)?;
            let idx = sys
                .lines
                .iter()
                .position(|l| l.id == line)
                .ok_or(EditError::LineNotFound(line))?;
            let l = sys.lines.remove(idx);
            Ok(Command::AddLine { path, line: l })
        }
        Command::ReplaceLine { path, line } => {
            let sys = sys_mut(model, &path)?;
            let previous = sys.line(line.id).ok_or(EditError::LineNotFound(line.id))?;
            check_line_endpoints(sys, &line, Some(line.id), true, historical_ports)?;
            let mut invalid_ports = BTreeSet::new();
            record_historical_ports(sys, previous, &mut invalid_ports);
            let x = sys
                .line_mut(line.id)
                .ok_or(EditError::LineNotFound(line.id))?;
            let old = std::mem::replace(x, line);
            bump_ids(model);
            Ok(historical_inverse(
                Command::ReplaceLine { path, line: old },
                invalid_ports,
            ))
        }
        Command::HistoricalLineEdit(edit) => {
            apply_with_historical_ports(model, *edit.command, &edit.invalid_ports)
        }
        Command::SetConfig { config } => {
            let old = std::mem::replace(&mut model.config, config);
            Ok(Command::SetConfig { config: old })
        }
        Command::SetVariables { variables } => {
            let old = std::mem::replace(&mut model.variables, variables);
            Ok(Command::SetVariables { variables: old })
        }
        Command::Batch { label, commands } => {
            let mut done = vec![];
            for c in commands {
                match apply(model, c) {
                    Ok(inv) => done.push(inv),
                    Err(e) => {
                        for inv in done.into_iter().rev() {
                            apply(model, inv)?;
                        }
                        return Err(e);
                    }
                }
            }
            done.reverse();
            Ok(Command::Batch {
                label,
                commands: done,
            })
        }
    }
}

/// Undo/Redo stacks with dirty tracking.
#[derive(Debug, Clone)]
pub struct History {
    undo: Vec<(Command, u64, String)>,
    redo: Vec<(Command, u64, String)>,
    current: u64,
    next_id: u64,
    saved: u64,
    limit: usize,
}

impl Default for History {
    fn default() -> Self {
        History::new(200)
    }
}

impl History {
    /// New history with a size limit.
    pub fn new(limit: usize) -> History {
        History {
            undo: vec![],
            redo: vec![],
            current: 0,
            next_id: 1,
            saved: 0,
            limit: limit.max(1),
        }
    }
    /// Applies and records a command.
    pub fn execute(&mut self, model: &mut Model, cmd: Command) -> Result<(), EditError> {
        let label = command_label(&cmd);
        let inv = apply(model, cmd)?;
        self.undo.push((inv, self.current, label));
        self.current = self.next_id;
        self.next_id += 1;
        self.redo.clear();
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
        Ok(())
    }
    /// Undo the last command. Ok(false) if nothing to undo.
    pub fn undo(&mut self, model: &mut Model) -> Result<bool, EditError> {
        let Some((inv, prev, label)) = self.undo.pop() else {
            return Ok(false);
        };
        match apply(model, inv.clone()) {
            Ok(redo_cmd) => {
                self.redo.push((redo_cmd, self.current, label));
                self.current = prev;
                Ok(true)
            }
            Err(e) => {
                self.undo.push((inv, prev, label));
                Err(e)
            }
        }
    }
    /// Redo. Ok(false) if nothing to redo.
    pub fn redo(&mut self, model: &mut Model) -> Result<bool, EditError> {
        let Some((cmd, next, label)) = self.redo.pop() else {
            return Ok(false);
        };
        match apply(model, cmd.clone()) {
            Ok(inv) => {
                self.undo.push((inv, self.current, label));
                self.current = next;
                Ok(true)
            }
            Err(e) => {
                self.redo.push((cmd, next, label));
                Err(e)
            }
        }
    }
    /// True if undo is possible.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    /// True if redo is possible.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// Label of the operation that would be undone.
    pub fn undo_label(&self) -> Option<String> {
        self.undo.last().map(|x| x.2.clone())
    }
    /// Label of the operation that would be redone.
    pub fn redo_label(&self) -> Option<String> {
        self.redo.last().map(|x| x.2.clone())
    }
    /// Marks the current state as saved.
    pub fn mark_saved(&mut self) {
        self.saved = self.current;
    }
    /// True if the model differs from the last saved state.
    pub fn is_dirty(&self) -> bool {
        self.current != self.saved
    }
    /// Clears all history (used when opening a file).
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.current = 0;
        self.saved = 0;
        self.next_id = 1;
    }
}
