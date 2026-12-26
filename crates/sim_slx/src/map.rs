//! SLX ⇔ Model mapping (best effort, not verified against Simulink R2026b).
use crate::error::SlxError;
use crate::opc::{read_package, write_package, OpcPackage};
use crate::xml::{parse_xml, write_xml, XmlDocument, XmlElement, XmlNode};
use sim_core::geom::{Point, Rect};
use sim_core::ids::{BlockId, LineId};
use sim_core::library::{fill_default_params, spec, OPAQUE_INPUTS, OPAQUE_OUTPUTS};
use sim_core::model::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// What happened during import.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImportReport {
    /// Informational notes about the conversion.
    pub info: Vec<String>,
    /// Things that were converted approximately.
    pub warnings: Vec<String>,
    /// Unsupported blocks as (path, block type).
    pub unsupported_blocks: Vec<(String, String)>,
    /// Things that were dropped and will not be written back.
    pub dropped: Vec<String>,
    /// Kept unchanged on export (simpylink cannot edit them) (#178).
    pub preserved: Vec<String>,
}

impl ImportReport {
    /// Human-readable lines.
    pub fn lines(&self) -> Vec<String> {
        let mut v = vec![
            "SLX import is experimental and has not been verified against Simulink R2026b."
                .to_string(),
        ];
        v.extend(self.info.iter().map(|s| format!("[Info] {s}")));
        let types: BTreeSet<_> = self.unsupported_blocks.iter().map(|(_, t)| t).collect();
        v.push(format!("[Summary] {} blocks not supported ({} types); they are kept as opaque blocks and cannot be simulated.", self.unsupported_blocks.len(), types.len()));
        v.extend(self.warnings.iter().map(|s| format!("[Warning] {s}")));
        v.extend(
            self.unsupported_blocks
                .iter()
                .map(|(p, t)| format!("[Unsupported] {p} (BlockType {t})")),
        );
        v.extend(self.preserved.iter().map(|s| format!("[Preserved] {s}")));
        v.extend(self.dropped.iter().map(|s| format!("[Dropped] {s}")));
        v
    }
}

/// Original package, kept for export.
#[derive(Debug, Clone, PartialEq)]
pub struct PreservedData {
    /// The original package, kept for lossless write-back.
    pub package: OpcPackage,
    /// True when subsystems were stored in separate system parts.
    pub split_systems: bool,
    /// simpylink BlockId to original SLX SID string.
    pub sid_map: BTreeMap<BlockId, String>,
    /// Imported line identity to its ordinal among original XML Line elements in its system.
    pub line_ordinals: BTreeMap<LineId, usize>,
    /// Model exactly as imported; used to find edits before writing.
    pub baseline: Model,
}

impl Default for PreservedData {
    fn default() -> Self {
        Self {
            package: OpcPackage::default(),
            split_systems: false,
            sid_map: BTreeMap::new(),
            line_ordinals: BTreeMap::new(),
            baseline: Model::new(""),
        }
    }
}

/// Import result.
#[derive(Debug, Clone, PartialEq)]
pub struct SlxImport {
    /// The converted model.
    pub model: Model,
    /// What was converted, approximated, kept or dropped.
    pub report: ImportReport,
    /// Data needed to write the file back without losing content.
    pub preserved: PreservedData,
}

pub(crate) const BD: &str = "simulink/blockdiagram.xml";
pub(crate) const ROOT_SYS: &str = "simulink/systems/system_root.xml";

/// Loads a part that the model cannot be read without.
///
/// A part that is present but is not well-formed XML is reported as `SlxError::Xml`
/// with that part name, so a truncated file is not read as a complete one.
fn required_part(pkg: &OpcPackage, name: &str, missing: &str) -> Result<XmlDocument, SlxError> {
    let part = pkg
        .part(name)
        .ok_or_else(|| SlxError::Unsupported(missing.into()))?;
    parse_xml(name, &part.data)
}

// The in-memory representation expands references into a tree. Bound that
// expansion independently of the ZIP byte/part limits before recursing into it.
const MAX_SYSTEM_DEPTH: usize = 64;
const MAX_EXPANDED_SYSTEMS: usize = 100_000;
const MAX_EXPANDED_BLOCKS: usize = 1_000_000;

#[derive(Clone, Copy)]
struct SystemShape {
    depth: usize,
    systems: usize,
    blocks: usize,
}

fn collect_sids(pkg: &OpcPackage, split: bool) -> Result<Vec<String>, SlxError> {
    fn check(shape: SystemShape, depth: usize, part: &str) -> Result<(), SlxError> {
        if depth.saturating_add(shape.depth) > MAX_SYSTEM_DEPTH {
            return Err(SlxError::Unsupported(format!(
                "system hierarchy exceeds depth limit {MAX_SYSTEM_DEPTH} at {part}"
            )));
        }
        if shape.systems > MAX_EXPANDED_SYSTEMS || shape.blocks > MAX_EXPANDED_BLOCKS {
            return Err(SlxError::Unsupported(format!(
                "expanded system hierarchy exceeds {MAX_EXPANDED_SYSTEMS} systems or {MAX_EXPANDED_BLOCKS} blocks at {part}"
            )));
        }
        Ok(())
    }

    fn walk(
        pkg: &OpcPackage,
        sys: &XmlElement,
        active: &mut Vec<String>,
        completed: &mut BTreeMap<String, SystemShape>,
        out: &mut Vec<String>,
        depth: usize,
    ) -> Result<SystemShape, SlxError> {
        let mut shape = SystemShape {
            depth: 1,
            systems: 1,
            blocks: 0,
        };
        check(shape, depth, active.last().map_or("", String::as_str))?;
        for block in sys.children_named("Block") {
            shape.blocks += 1;
            if let Some(sid) = block.attr("SID") {
                out.push(sid);
            }
            if let Some(child) = block.children_named("System").next() {
                let child_shape = if let Some(reference) = child.attr("Ref") {
                    let part = format!("simulink/systems/{reference}.xml");
                    if active.contains(&part) {
                        return Err(SlxError::Unsupported(format!(
                            "cyclic system reference in block SID {}: {} -> {part}",
                            block.attr("SID").as_deref().unwrap_or("(missing)"),
                            active.join(" -> ")
                        )));
                    }
                    if let Some(&previous) = completed.get(&part) {
                        // A shared (already completed) reference is not a cycle.
                        // Account for its expansion at this distinct placement.
                        check(previous, depth + 1, &part)?;
                        Some(previous)
                    } else if let Some(p) = pkg.part(&part) {
                        let doc = parse_xml(&part, &p.data)?;
                        if let Some(root) = doc.root() {
                            active.push(part.clone());
                            let result = walk(pkg, root, active, completed, out, depth + 1);
                            active.pop();
                            let result = result?;
                            completed.insert(part, result);
                            Some(result)
                        } else {
                            None
                        }
                    } else {
                        // Missing parts keep their existing import warning; they
                        // are not a cycle and cannot be expanded.
                        None
                    }
                } else {
                    Some(walk(pkg, child, active, completed, out, depth + 1)?)
                };
                if let Some(child) = child_shape {
                    shape.depth = shape.depth.max(1 + child.depth);
                    shape.systems = shape.systems.saturating_add(child.systems);
                    shape.blocks = shape.blocks.saturating_add(child.blocks);
                }
            }
            check(shape, depth, active.last().map_or("", String::as_str))?;
        }
        Ok(shape)
    }
    let mut out = Vec::new();
    let mut completed = BTreeMap::new();
    let root_part = if split { ROOT_SYS } else { BD };
    let root = pkg
        .part(root_part)
        .map(|p| parse_xml(root_part, &p.data))
        .transpose()?;
    if let Some(doc) = root {
        let system = if split {
            doc.root()
        } else {
            doc.root()
                .and_then(|r| {
                    r.children_named("Model").next().or(if r.name == "Model" {
                        Some(r)
                    } else {
                        None
                    })
                })
                .and_then(|m| m.children_named("System").next())
        };
        if let Some(sys) = system {
            walk(
                pkg,
                sys,
                &mut vec![root_part.into()],
                &mut completed,
                &mut out,
                0,
            )?;
        }
    }
    Ok(out)
}

struct SidAssignment {
    lookup: BTreeMap<String, BlockId>,
    reverse: BTreeMap<BlockId, String>,
    occurrences: BTreeMap<String, Vec<BlockId>>,
    renumbered: usize,
}

fn assign_sids(raw: &[String]) -> SidAssignment {
    let mut used = BTreeSet::new();
    let mut by_text = BTreeMap::new();
    let mut reverse = BTreeMap::new();
    let mut assignments: BTreeMap<String, Vec<BlockId>> = BTreeMap::new();
    let mut counts = BTreeMap::<String, usize>::new();
    for sid in raw {
        *counts.entry(sid.clone()).or_default() += 1;
    }
    let mut max = 0u32;
    for sid in raw {
        if counts.get(sid) == Some(&1) {
            if let Ok(n) = sid.parse::<u32>() {
                used.insert(n);
                max = max.max(n);
            }
        }
    }
    let mut next = max.saturating_add(1);
    let mut renumbered = 0;
    let mut seen = BTreeMap::<String, usize>::new();
    for sid in raw {
        let occurrence = seen.entry(sid.clone()).or_default();
        let id = if *occurrence == 0 && counts.get(sid) == Some(&1) && sid.parse::<u32>().is_ok() {
            sid.parse::<u32>().map(BlockId).unwrap_or(BlockId(0))
        } else {
            while used.contains(&next) {
                next = next.saturating_add(1);
            }
            let id = BlockId(next);
            used.insert(next);
            next = next.saturating_add(1);
            renumbered += 1;
            id
        };
        *occurrence += 1;
        assignments.entry(sid.clone()).or_default().push(id);
        by_text.entry(sid.clone()).or_insert(id);
        reverse.insert(id, sid.clone());
    }
    SidAssignment {
        lookup: by_text,
        reverse,
        occurrences: assignments,
        renumbered,
    }
}

fn p_map(e: &XmlElement) -> BTreeMap<String, String> {
    e.children_named("P")
        .filter_map(|p| Some((p.attr("Name")?, p.text())))
        .collect()
}

fn orientation_from_slx(
    rotation: Option<&str>,
    mirror: Option<&str>,
    legacy: Option<&str>,
) -> (Orientation, bool) {
    if rotation.is_none() && mirror.is_none() {
        return (
            match legacy {
                Some("left") => Orientation::Left,
                Some("up") => Orientation::Up,
                Some("down") => Orientation::Down,
                _ => Orientation::Right,
            },
            false,
        );
    }
    let turns = match rotation.unwrap_or("0") {
        "0" => 0,
        "90" => 1,
        "180" => 2,
        "270" => 3,
        _ => return (Orientation::Right, false),
    };
    let mut orientation = Orientation::Right;
    for _ in 0..turns {
        orientation = orientation.rotated_cw();
    }
    if mirror == Some("on") {
        orientation = orientation.flipped();
    }
    (orientation, turns == 2)
}

fn orientation_to_slx(orientation: Orientation) -> (Option<&'static str>, bool) {
    match orientation {
        Orientation::Right => (None, false),
        Orientation::Left => (None, true),
        Orientation::Down => (Some("90"), false),
        Orientation::Up => (Some("270"), false),
    }
}

fn set_orientation_xml(block: &mut XmlElement, orientation: Orientation) {
    block.children.retain(|node| match node {
        XmlNode::Element(element) if element.name == "P" => !matches!(
            element.attr("Name").as_deref(),
            Some("BlockRotation" | "BlockMirror" | "Orientation")
        ),
        _ => true,
    });
    let (rotation, mirror) = orientation_to_slx(orientation);
    let at = block
        .children
        .iter()
        .position(|node| {
            matches!(node, XmlNode::Element(element) if element.name == "P" && element.attr("Name").as_deref() == Some("Position"))
        })
        .map(|index| index + 1)
        .unwrap_or(block.children.len());
    let mut values = Vec::new();
    if let Some(rotation) = rotation {
        values.push(p_el("BlockRotation", rotation));
    }
    if mirror {
        values.push(p_el("BlockMirror", "on"));
    }
    for (offset, value) in values.into_iter().enumerate() {
        block.children.insert(at + offset, XmlNode::Element(value));
    }
}

fn patch_orientations_in_system(
    xml: &mut XmlElement,
    before: &System,
    after: &System,
    sid_map: &BTreeMap<BlockId, String>,
    split: bool,
    pkg: &mut OpcPackage,
) -> Result<bool, SlxError> {
    let mut changed = false;
    for node in &mut xml.children {
        let XmlNode::Element(block_xml) = node else {
            continue;
        };
        if block_xml.name != "Block" {
            continue;
        }
        let Some(sid_text) = block_xml.attr("SID") else {
            continue;
        };
        let id = sid_map
            .iter()
            .find_map(|(id, sid)| (sid == &sid_text).then_some(*id))
            .or_else(|| sid_text.parse::<u32>().ok().map(BlockId));
        let Some(id) = id else {
            continue;
        };
        let old = before.blocks.iter().find(|block| block.sid == id);
        let new = after.blocks.iter().find(|block| block.sid == id);
        if let Some(new) = new {
            if old.is_none_or(|old| old.orientation != new.orientation) {
                set_orientation_xml(block_xml, new.orientation);
                changed = true;
            }
            if let Some(new_child) = &new.system {
                if split {
                    let name = sid_map
                        .get(&new.sid)
                        .cloned()
                        .unwrap_or_else(|| new.sid.0.to_string());
                    let part = format!("simulink/systems/system_{name}.xml");
                    if let Some(original) = pkg.part(&part).map(|p| p.data.clone()) {
                        let mut doc = parse_xml(&part, &original)?;
                        let updated = if let Some(root) = doc.root_mut() {
                            patch_orientations_in_system(
                                root,
                                old.and_then(|block| block.system.as_ref())
                                    .unwrap_or(&System::default()),
                                new_child,
                                sid_map,
                                true,
                                pkg,
                            )?
                        } else {
                            false
                        };
                        if updated {
                            pkg.set_part(&part, write_xml(&doc));
                        }
                    }
                } else if let Some(child_xml) =
                    block_xml.children.iter_mut().find_map(|node| match node {
                        XmlNode::Element(element)
                            if element.name == "System" && element.attr("Ref").is_none() =>
                        {
                            Some(element)
                        }
                        _ => None,
                    })
                {
                    changed |= patch_orientations_in_system(
                        child_xml,
                        old.and_then(|block| block.system.as_ref())
                            .unwrap_or(&System::default()),
                        new_child,
                        sid_map,
                        false,
                        pkg,
                    )?;
                }
            }
        }
    }
    Ok(changed)
}

fn patch_orientations(
    pkg: &mut OpcPackage,
    model: &Model,
    preserved: &PreservedData,
) -> Result<(), SlxError> {
    let part = if preserved.split_systems {
        ROOT_SYS
    } else {
        BD
    };
    if model == &preserved.baseline {
        return Ok(());
    }
    let Some(original) = pkg.part(part).map(|p| p.data.clone()) else {
        return Ok(());
    };
    let mut doc = parse_xml(part, &original)?;
    let Some(root) = doc.root_mut() else {
        return Ok(());
    };
    let system = if preserved.split_systems {
        Some(root)
    } else {
        root.children.iter_mut().find_map(|node| match node {
            XmlNode::Element(model) if model.name == "Model" => {
                model.children.iter_mut().find_map(|node| match node {
                    XmlNode::Element(system) if system.name == "System" => Some(system),
                    _ => None,
                })
            }
            _ => None,
        })
    };
    let changed = if let Some(system) = system {
        patch_orientations_in_system(
            system,
            &preserved.baseline.root,
            &model.root,
            &preserved.sid_map,
            preserved.split_systems,
            pkg,
        )?
    } else {
        false
    };
    if changed {
        pkg.set_part(part, write_xml(&doc));
    }
    Ok(())
}

/// Sets the text of the first `<P Name="{name}">` below `e`; true if one was found.
fn set_first_p(e: &mut XmlElement, name: &str, value: &str) -> bool {
    for node in &mut e.children {
        if let XmlNode::Element(c) = node {
            if c.name == "P" && c.attr("Name").as_deref() == Some(name) {
                c.set_text(value);
                return true;
            }
            if set_first_p(c, name, value) {
                return true;
            }
        }
    }
    false
}

/// Differential export (#160): when the solver or fixed step changed since import,
/// updates `SolverName` / `FixedStep` in the XML config set (`configSet0.xml`) or the
/// model element of `blockdiagram.xml`. Unchanged settings leave the parts untouched.
fn patch_solver_settings(
    pkg: &mut OpcPackage,
    model: &Model,
    preserved: &PreservedData,
) -> Result<(), SlxError> {
    let (old, new) = (&preserved.baseline.config, &model.config);
    if old.solver == new.solver && old.fixed_step == new.fixed_step {
        return Ok(());
    }
    let step = new
        .fixed_step
        .map(|h| format!("{h}"))
        .unwrap_or_else(|| "auto".into());
    for part in ["simulink/configSet0.xml", BD] {
        let Some(data) = pkg.part(part).map(|p| p.data.clone()) else {
            continue;
        };
        let mut doc = parse_xml(part, &data)?;
        let Some(root) = doc.root_mut() else {
            continue;
        };
        let mut changed = set_first_p(root, "SolverName", new.solver.simulink_name());
        if new.solver.is_fixed_step() {
            changed |= set_first_p(root, "FixedStep", &step);
        }
        if changed {
            pkg.set_part(part, write_xml(&doc));
            return Ok(());
        }
    }
    Ok(())
}

/// Splits a Simulink number list.
///
/// Returns the values that could be read and, if any element was not a number, the
/// first offending element. A caller must treat the whole list as unreadable then,
/// rather than silently working with the remaining numbers.
fn parse_num_list(s: &str) -> (Vec<f64>, Option<String>) {
    let mut values = vec![];
    let mut bad = None;
    for x in s
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split([',', ';', ' '])
    {
        let x = x.trim();
        if x.is_empty() {
            continue;
        }
        match x.parse::<f64>() {
            Ok(v) => values.push(v),
            Err(_) => {
                if bad.is_none() {
                    bad = Some(x.to_string());
                }
            }
        }
    }
    (values, bad)
}

/// True for a destination on a trigger, enable or other control port (#178).
fn is_control_port(dst: &str) -> bool {
    ["#trigger", "#enable", "#ifaction", "#reset", "#state"]
        .iter()
        .any(|k| dst.contains(k))
}

/// `[dx1, dy1; dx2, dy2]` as offsets; None unless every row has two numbers (#176).
fn parse_points(text: &str) -> Option<Vec<(f64, f64)>> {
    let inner = text.trim().strip_prefix('[')?.strip_suffix(']')?.trim();
    if inner.is_empty() {
        return Some(vec![]);
    }
    inner
        .split(';')
        .map(|row| {
            let nums: Vec<f64> = row
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|t| !t.is_empty())
                .map(|t| t.parse::<f64>().ok().filter(|v| v.is_finite()))
                .collect::<Option<Vec<f64>>>()?;
            match nums.as_slice() {
                [dx, dy] => Some((*dx, *dy)),
                _ => None,
            }
        })
        .collect()
}

/// Position of an output port of a block in `sys`, if its port count is known.
pub(crate) fn output_port_point(sys: &System, r: PortRef) -> Option<Point> {
    let b = sys.blocks.iter().find(|b| b.sid == r.block)?;
    let ports = sim_core::ports::block_ports(b);
    ports
        .outputs
        .get((r.port as usize).checked_sub(1)?)
        .copied()
}

/// Position of an input port of a block in `sys`, if its port count is known.
fn input_port_point(sys: &System, r: PortRef) -> Option<Point> {
    let b = sys.blocks.iter().find(|b| b.sid == r.block)?;
    let ports = sim_core::ports::block_ports(b);
    ports.inputs.get((r.port as usize).checked_sub(1)?).copied()
}

/// Where `p` lies on `polyline`: the end of the segment that ends at it, the start
/// of the first segment, or the middle of the first segment when it is elsewhere.
fn tap_at(polyline: &[Point], p: Point) -> TapPoint {
    let same = |a: Point| (a.x - p.x).abs() < 1e-9 && (a.y - p.y).abs() < 1e-9;
    if let Some(i) = polyline.iter().skip(1).position(|v| same(*v)) {
        return TapPoint {
            segment: u32::try_from(i).unwrap_or(0),
            t: 1.0,
        };
    }
    let t = if polyline.first().is_some_and(|v| same(*v)) {
        0.0
    } else {
        0.5
    };
    TapPoint { segment: 0, t }
}

/// Bend points as `[dx1, dy1; …]` offsets from `start` (#176).
pub(crate) fn points_text(start: Point, points: &[Point]) -> String {
    let mut at = start;
    let rows: Vec<String> = points
        .iter()
        .map(|p| {
            let row = format!("{}, {}", fmt_num(p.x - at.x), fmt_num(p.y - at.y));
            at = *p;
            row
        })
        .collect();
    format!("[{}]", rows.join("; "))
}

fn parse_port_ref(s: &str, want_in: bool, sid_map: &BTreeMap<String, BlockId>) -> Option<PortRef> {
    let (sid, rest) = s.trim().split_once('#')?;
    let (kind, n) = rest.split_once(':')?;
    if (want_in && kind != "in") || (!want_in && kind != "out") {
        return None;
    }
    let sid = *sid_map.get(sid)?;
    Some(PortRef {
        block: sid,
        port: n.parse().ok()?,
    })
}

struct Reader<'a> {
    pkg: &'a OpcPackage,
    report: ImportReport,
    max_line: u32,
    line_ordinals: BTreeMap<LineId, usize>,
    sid_map: BTreeMap<String, BlockId>,
    sid_assignments: BTreeMap<String, Vec<BlockId>>,
    sid_occurrences: BTreeMap<String, usize>,
    physical: usize,
    /// Trigger/enable (and other non-signal port) connections seen so far (#178).
    control_connections: usize,
    orientation_approximated: usize,
    /// Lines whose bend points were dropped because the source port is unknown (#176).
    unplaced_lines: usize,
}

impl Reader<'_> {
    /// Loads an optional part; one that exists but cannot be parsed becomes a warning.
    fn load_part(&mut self, name: &str) -> Option<XmlDocument> {
        // Copy the reference out so the borrow of `self` ends before the warning is pushed.
        let pkg = self.pkg;
        let part = pkg.part(name)?;
        match parse_xml(name, &part.data) {
            Ok(doc) => Some(doc),
            Err(e) => {
                self.report
                    .warnings
                    .push(format!("{name}: could not be parsed ({e}); ignored"));
                None
            }
        }
    }

    fn system(&mut self, sys_el: &XmlElement, path: &str) -> System {
        let mut sys = System::default();
        let physical_before = self.physical;
        let control_before = self.control_connections;
        for b in sys_el.children_named("Block") {
            if let Some(blk) = self.block(b, path) {
                sys.insert_block_sorted(blk);
            }
        }
        let unplaced_before = self.unplaced_lines;
        for (ordinal, l) in sys_el.children_named("Line").enumerate() {
            if let Some(line) = self.line(l, path, &sys) {
                self.line_ordinals.insert(line.id, ordinal);
                sys.insert_line_sorted(line);
            }
        }
        let unplaced = self.unplaced_lines - unplaced_before;
        if unplaced > 0 {
            self.report.info.push(format!(
                "{path}: {unplaced} lines are routed automatically (source port position unknown)"
            ));
        }
        // Lines of a system whose lines are not edited are written back unchanged (#178).
        let physical = self.physical - physical_before;
        if physical > 0 {
            self.report.preserved.push(format!(
                "{path}: {physical} physical connections are kept unless lines in this system are edited"
            ));
        }
        let control = self.control_connections - control_before;
        if control > 0 {
            self.report.preserved.push(format!(
                "{path}: {control} trigger/enable connections are kept unless lines in this system are edited"
            ));
        }
        sys
    }

    fn block(&mut self, b: &XmlElement, path: &str) -> Option<Block> {
        let ps = p_map(b);
        // `Name` is needed to build the block path, so it comes first.
        let name = b.attr("Name").unwrap_or_default();
        let full = format!("{path}/{name}");
        if b.children_named("Mask").next().is_some() {
            self.report
                .preserved
                .push(format!("{full}: mask kept as-is"));
        }
        if name.is_empty() {
            self.report
                .warnings
                .push(format!("{path}: block has no Name"));
        }
        // A block without a BlockType cannot be mapped to a known block; keep it opaque
        // instead of pretending it is a valid empty type.
        let mut bt = match b.attr("BlockType") {
            Some(v) => v,
            None => {
                self.report.warnings.push(format!(
                    "{full}: block has no BlockType; kept as an opaque block"
                ));
                String::new()
            }
        };
        let Some(sid_text) = b.attr("SID") else {
            self.report
                .dropped
                .push(format!("{full}: block without numeric SID"));
            return None;
        };
        let occurrence = self.sid_occurrences.entry(sid_text.clone()).or_default();
        let assigned = self
            .sid_assignments
            .get(&sid_text)
            .and_then(|ids| ids.get(*occurrence))
            .copied();
        *occurrence += 1;
        let Some(sid) = assigned.or_else(|| self.sid_map.get(&sid_text).copied()) else {
            self.report
                .dropped
                .push(format!("{full}: SID '{sid_text}' was not assigned"));
            return None;
        };
        let raw_position = ps
            .get("Position")
            .map(String::as_str)
            .unwrap_or("[0, 0, 30, 30]");
        let (pos, bad_position) = parse_num_list(raw_position);
        let position = match bad_position {
            Some(raw) => {
                self.report.warnings.push(format!(
                    "{full}: Position has a value that is not a number: '{raw}'; using the default position"
                ));
                Rect::new(0.0, 0.0, 30.0, 30.0)
            }
            None if pos.len() == 4 => Rect::new(pos[0], pos[1], pos[2], pos[3]),
            None => Rect::new(0.0, 0.0, 30.0, 30.0),
        };
        let rotation = ps.get("BlockRotation").map(String::as_str);
        if let Some(value) = rotation.filter(|value| !matches!(*value, "0" | "90" | "180" | "270"))
        {
            self.report.warnings.push(format!(
                "{full}: invalid BlockRotation '{value}'; using right"
            ));
        }
        let (orientation, approximated) = orientation_from_slx(
            rotation,
            ps.get("BlockMirror").map(String::as_str),
            ps.get("Orientation").map(String::as_str),
        );
        if approximated {
            self.orientation_approximated += 1;
        }
        let mut params = BTreeMap::new();
        let mut system = None;
        // Optional: only library-linked blocks carry a SourceBlock.
        let source = ps.get("SourceBlock").map(String::as_str).unwrap_or("");
        if (bt == "SubSystem" && source.contains("PID Controller"))
            || (bt == "Reference" && source.contains("PID Controller"))
        {
            bt = "PIDController".into();
            let inst: BTreeMap<String, String> =
                b.children_named("InstanceData").flat_map(p_map).collect();
            let all: BTreeMap<String, String> =
                ps.clone().into_iter().chain(inst.clone()).collect();
            for k in ["P", "I", "D", "N", "Controller", "Form", "TimeDomain"] {
                if let Some(v) = all.get(k) {
                    params.insert(k.to_string(), v.clone());
                }
            }
            if !params.contains_key("TimeDomain")
                && ps
                    .get("LibrarySourceBlock")
                    .is_some_and(|s| s.starts_with("simulink/Discrete/"))
            {
                params.insert("TimeDomain".into(), "Discrete-time".into());
            }
            if inst.get("UseFilter").is_some_and(|s| s == "off") {
                self.report.warnings.push(format!(
                    "{full}: PID without derivative filter is approximated with N"
                ));
            }
            if ["InitialConditionForIntegrator", "InitialConditionForFilter"]
                .iter()
                .any(|k| inst.get(*k).is_some_and(|v| v != "0"))
            {
                self.report
                    .warnings
                    .push(format!("{full}: PID initial conditions are ignored"));
            }
            self.report.info.push(format!(
                "{full}: PID Controller library block mapped to PIDController"
            ));
        } else if (bt == "Reference" && source == REPEATING_SOURCE) || bt == "RepeatingSequence" {
            bt = "RepeatingSequence".into();
            let inst: BTreeMap<String, String> =
                b.children_named("InstanceData").flat_map(p_map).collect();
            for k in REPEATING_PARAMS
                .into_iter()
                .chain(["SampleTime", "OutDataTypeStr"])
            {
                if let Some(v) = inst.get(k).or_else(|| ps.get(k)) {
                    params.insert(k.into(), v.clone());
                }
                let effective = b
                    .children_named("InstanceData")
                    .flat_map(|parent| parent.children_named("P"))
                    .filter(|p| p.attr("Name").as_deref() == Some(k))
                    .last()
                    .or_else(|| {
                        b.children_named("P")
                            .filter(|p| p.attr("Name").as_deref() == Some(k))
                            .last()
                    });
                if effective.is_some_and(|p| {
                    p.children
                        .iter()
                        .any(|node| matches!(node, XmlNode::Element(_)))
                }) {
                    params.insert("__repeating_unsupported_xml".into(), "true".into());
                }
            }
            let nested_identity = ["SourceBlock", "SourceType", "LibrarySourceBlock"]
                .iter()
                .any(|key| {
                    b.children_named("P")
                        .filter(|p| p.attr("Name").as_deref() == Some(*key))
                        .last()
                        .is_some_and(|p| {
                            p.children.iter().any(|n| matches!(n, XmlNode::Element(_)))
                        })
                });
            if nested_identity
                || (!source.is_empty() && source != REPEATING_SOURCE)
                || b.children_named("Mask").next().is_some()
                || b.children_named("System").next().is_some()
                || ps
                    .get("SourceType")
                    .is_some_and(|v| v != "Repeating Sequence")
                || ps
                    .get("LibrarySourceBlock")
                    .is_some_and(|v| v != REPEATING_SOURCE)
            {
                params.insert("__repeating_unsupported_xml".into(), "true".into());
            }
        } else if bt == "Reference" && source == RAMP_SOURCE {
            // Ramp is a masked library block; its values are in InstanceData (#171).
            bt = "Ramp".into();
            let inst: BTreeMap<String, String> =
                b.children_named("InstanceData").flat_map(p_map).collect();
            for k in RAMP_PARAMS {
                if let Some(v) = inst.get(k).or_else(|| ps.get(k)) {
                    params.insert(k.to_string(), v.clone());
                }
            }
        } else if bt == "SubSystem" {
            if let Some(value) = ps.get("TreatAsAtomicUnit") {
                params.insert("TreatAsAtomicUnit".into(), value.clone());
            }
            let inline = b.children_named("System").next();
            let child = match inline {
                Some(s) if s.attr("Ref").is_none() => Some(self.system(s, &full)),
                Some(s) => match s.attr("Ref") {
                    Some(r) => {
                        let part = format!("simulink/systems/{r}.xml");
                        match self.load_part(&part) {
                            Some(doc) => doc.root().map(|root| self.system(root, &full)),
                            None => {
                                self.report.warnings.push(format!(
                                    "{full}: referenced system part {part} not found"
                                ));
                                None
                            }
                        }
                    }
                    // Unreachable: the arm above handles a System without a Ref.
                    None => None,
                },
                None => None,
            };
            // A SubSystem without a readable body keeps an empty system.
            system = Some(child.unwrap_or_else(System::default));
        } else if let Some(s) = spec(&bt) {
            for p in s.params {
                if let Some(v) = ps.get(p.name) {
                    params.insert(p.name.to_string(), v.clone());
                }
            }
            // Blocks that read SampleTime in lowering keep explicit timing
            // from SLX even when their editor spec does not list the parameter.
            if LOWERED_SAMPLE_TIME_BLOCKS.contains(&bt.as_str()) {
                if let Some(v) = ps.get("SampleTime") {
                    params.insert("SampleTime".into(), v.clone());
                }
            }
            // The Sqrt editor exposes its supported operator. Keep explicit
            // execution settings from SLX as well, so lowering can reject
            // unsupported numeric modes rather than quietly use defaults.
            // Omitted settings remain omitted for older JSON/SLX round trips.
            if bt == "Sqrt" {
                for name in [
                    "OutputSignalType",
                    "SampleTime",
                    "SqrtAlgorithmType",
                    "RSqrtAlgorithmType",
                    "RsqrtAlgorithmType",
                    "NumberOfDataPoints",
                    "Iterations",
                    "IntermediateResultsDataTypeStr",
                    "OutDataTypeStr",
                    "OutMin",
                    "OutMax",
                    "RndMeth",
                    "LockScale",
                    "SaturateOnIntegerOverflow",
                ] {
                    if let Some(v) = ps.get(name) {
                        params.insert(name.to_string(), v.clone());
                    }
                }
            }
            if bt == "Selector" {
                for (_, alias) in sim_core::library::SELECTOR_PARAM_ALIASES {
                    if let Some(raw) = ps.get(alias) {
                        params.insert(alias.into(), raw.clone());
                    }
                }
                // p_map uses the last effective P and text() alone ignores
                // nested elements; never mistake such content for a plain cell.
                for key in s.params.iter().map(|p| p.name).chain(
                    sim_core::library::SELECTOR_PARAM_ALIASES
                        .iter()
                        .map(|(_, alias)| *alias),
                ) {
                    if b.children_named("P")
                        .filter(|p| p.attr("Name").as_deref() == Some(key))
                        .last()
                        .is_some_and(|p| {
                            p.children.iter().any(|n| matches!(n, XmlNode::Element(_)))
                        })
                    {
                        params.insert(
                            format!("{}{key}", sim_core::library::SELECTOR_NESTED_PREFIX),
                            "true".into(),
                        );
                    }
                }
            }
        } else {
            if let Some(pc) = b.children_named("PortCounts").next() {
                let input = pc.attr("in");
                let output = pc.attr("out");
                let parsed_in = input.as_deref().map(str::parse::<u32>);
                let parsed_out = output.as_deref().map(str::parse::<u32>);
                if parsed_in.as_ref().is_some_and(Result::is_err)
                    || parsed_out.as_ref().is_some_and(Result::is_err)
                {
                    self.report
                        .warnings
                        .push(format!("{full}: cannot parse PortCounts; using zero ports"));
                } else {
                    if let Some(Ok(n)) = parsed_in {
                        if n > 0 {
                            params.insert(OPAQUE_INPUTS.into(), n.to_string());
                        }
                    }
                    if let Some(Ok(n)) = parsed_out {
                        if n > 0 {
                            params.insert(OPAQUE_OUTPUTS.into(), n.to_string());
                        }
                    }
                }
            }
            let kind = if bt == "Reference" {
                format!("Reference:{}", source.replace('\n', " "))
            } else {
                bt.clone()
            };
            self.report.preserved.push(format!(
                "{full}: block kept as-is (BlockType {kind}), not simulated"
            ));
            self.report.unsupported_blocks.push((full.clone(), kind));
        }
        // Comment-out state is kept for every block type (#179).
        if let Some(v) = ps
            .get("Commented")
            .filter(|v| matches!(v.trim(), "on" | "through"))
        {
            params.insert("Commented".into(), v.trim().to_string());
        }
        let mut blk = Block {
            sid,
            block_type: bt,
            name,
            position,
            orientation,
            params,
            system,
        };
        fill_default_params(&mut blk);
        Some(blk)
    }

    /// Absolute bend points of `e` from its relative `Points`, starting at `start`
    /// (#176). Without a known start, or with malformed Points, there are none.
    fn points(&mut self, e: &XmlElement, path: &str, start: Option<Point>) -> Vec<Point> {
        let ps = p_map(e);
        let (Some(start), Some(text)) = (start, ps.get("Points")) else {
            return vec![];
        };
        match parse_points(text) {
            Some(offsets) => offsets
                .iter()
                .scan(start, |at, (dx, dy)| {
                    *at = Point::new(at.x + dx, at.y + dy);
                    Some(*at)
                })
                .collect(),
            None => {
                self.report.warnings.push(format!(
                    "{path}: line Points '{text}' could not be read; routed automatically"
                ));
                vec![]
            }
        }
    }

    fn branches(
        &mut self,
        e: &XmlElement,
        path: &str,
        start: Option<Point>,
        own_points: &[Point],
        sys: &System,
    ) -> (Option<PortRef>, Vec<Branch>) {
        let ps = p_map(e);
        let dst = ps.get("Dst").and_then(|d| {
            if d.contains("#lconn:") || d.contains("#rconn:") {
                return None;
            }
            let r = parse_port_ref(d, true, &self.sid_map);
            if r.is_none() && is_control_port(d) {
                self.control_connections += 1;
            } else if r.is_none() {
                self.report
                    .dropped
                    .push(format!("{path}: connection to '{d}' is not supported"));
            }
            r
        });
        // Branches start where this element's bend points end (#176).
        let branch_start = own_points.last().copied().or(start);
        let mut polyline: Vec<Point> = start
            .into_iter()
            .chain(own_points.iter().copied())
            .collect();
        if let Some(end) = dst.and_then(|d| input_port_point(sys, d)) {
            polyline.push(end);
        }
        let mut brs = vec![];
        for b in e.children_named("Branch") {
            let points = self.points(b, path, branch_start);
            let (d, sub) = self.branches(b, path, branch_start, &points, sys);
            brs.push(Branch {
                tap: branch_start
                    .map(|p| tap_at(&polyline, p))
                    .unwrap_or(TapPoint { segment: 0, t: 0.5 }),
                points,
                dst: d,
                branches: sub,
            });
        }
        (dst, brs)
    }

    fn line(&mut self, l: &XmlElement, path: &str, sys: &System) -> Option<Line> {
        let ps = p_map(l);
        fn physical(e: &XmlElement) -> bool {
            let props = p_map(e);
            props
                .values()
                .any(|v| v.contains("#lconn:") || v.contains("#rconn:"))
                || e.children_named("Branch").any(physical)
        }
        if physical(l) {
            self.physical += 1;
        }
        if ps
            .get("Src")
            .is_some_and(|s| s.contains("#lconn:") || s.contains("#rconn:"))
        {
            return None;
        }
        let Some(src) = ps
            .get("Src")
            .and_then(|s| parse_port_ref(s, false, &self.sid_map))
        else {
            self.report
                .dropped
                .push(format!("{path}: line without a supported source"));
            return None;
        };
        let start = output_port_point(sys, src);
        let has_points = std::iter::once(l)
            .chain(l.children_named("Branch"))
            .any(|e| p_map(e).contains_key("Points"));
        if start.is_none() && has_points {
            self.unplaced_lines += 1;
        }
        let points = self.points(l, path, start);
        let (dst, branches) = self.branches(l, path, start, &points, sys);
        self.max_line += 1;
        Some(Line {
            id: LineId(self.max_line),
            src,
            points,
            dst,
            branches,
            // A branch without a Name is still a branch; keep the label empty.
            name: ps.get("Name").cloned().unwrap_or_else(String::new),
        })
    }
}

/// Every `P` value found in the optional `simulink/*.xml` parts (first occurrence wins).
///
/// A part that exists but cannot be parsed is reported through `warnings` instead of
/// being skipped without a trace.
fn config_values(pkg: &OpcPackage, warnings: &mut Vec<String>) -> BTreeMap<String, String> {
    fn collect(e: &XmlElement, out: &mut BTreeMap<String, String>) {
        for p in e.children_named("P") {
            if let Some(name) = p.attr("Name") {
                out.entry(name).or_insert_with(|| p.text());
            }
        }
        for c in e.elements() {
            collect(c, out);
        }
    }
    let mut out = BTreeMap::new();
    for part in &pkg.parts {
        if !part.name.starts_with("simulink/")
            || !part.name.ends_with(".xml")
            || part.name.starts_with("simulink/systems/")
        {
            continue;
        }
        match parse_xml(&part.name, &part.data) {
            Ok(doc) => {
                if let Some(r) = doc.root() {
                    collect(r, &mut out);
                }
            }
            Err(e) => warnings.push(format!("{}: could not be parsed ({e}); ignored", part.name)),
        }
    }
    out
}

/// Active config-set solver properties as name to string value.
fn solver_settings(pkg: &OpcPackage, warnings: &mut Vec<String>) -> BTreeMap<String, String> {
    let json_path = pkg
        .part("simulink/configSetInfo.json")
        .and_then(|p| serde_json::from_slice::<serde_json::Value>(&p.data).ok())
        .and_then(|v| {
            v.get("ConfigSetInfo")?
                .as_array()?
                .iter()
                .find(|x| x.get("Active").and_then(|a| a.as_bool()) == Some(true))?
                .get("PartName")?
                .as_str()
                .map(|s| s.trim_start_matches('/').to_string())
        })
        .filter(|s| pkg.part(s).is_some())
        .or_else(|| {
            pkg.part("simulink/configSet0.json")
                .map(|_| "simulink/configSet0.json".to_string())
        });
    if let Some(path) = json_path {
        let Some(part) = pkg.part(&path) else {
            return BTreeMap::new();
        };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&part.data) else {
            return BTreeMap::new();
        };
        let mut out = BTreeMap::new();
        if let Some(items) = value
            .pointer("/_properties/Components/_elements")
            .and_then(|v| v.as_array())
        {
            for item in items {
                if item.get("_object_class").and_then(|v| v.as_str()) != Some("Simulink.SolverCC") {
                    continue;
                }
                if let Some(props) = item.pointer("/_properties").and_then(|v| v.as_object()) {
                    for (key, value) in props {
                        if let Some(s) = value.as_str() {
                            out.insert(key.clone(), s.to_string());
                        } else if value.is_number() || value.is_boolean() {
                            out.insert(key.clone(), value.to_string());
                        }
                    }
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    for (info, fallback) in [
        ("simulink/configSetInfo.xml", "simulink/configSet0.xml"),
        ("", "simulink/configSet0.xml"),
    ] {
        let target = if !info.is_empty() {
            let doc = match pkg.part(info) {
                Some(p) => match parse_xml(info, &p.data) {
                    Ok(d) => Some(d),
                    Err(e) => {
                        warnings.push(format!("{info}: could not be parsed ({e}); ignored"));
                        None
                    }
                },
                None => None,
            };
            doc.and_then(|d| {
                d.root()
                    .and_then(|r| {
                        r.children_named("ConfigSet")
                            .find(|e| e.attr("Active").as_deref() == Some("true"))
                    })
                    .and_then(|e| e.attr("PartName"))
            })
            .map(|p| p.trim_start_matches('/').to_string())
            .unwrap_or_else(|| fallback.to_string())
        } else {
            fallback.to_string()
        };
        if let Some(part) = pkg.part(&target) {
            let doc = match parse_xml(&target, &part.data) {
                Ok(d) => d,
                Err(e) => {
                    warnings.push(format!("{target}: could not be parsed ({e}); ignored"));
                    continue;
                }
            };
            if let Some(root) = doc.root() {
                let mut solver = None;
                fn find_solver(
                    e: &XmlElement,
                    inside: bool,
                    out: &mut Option<BTreeMap<String, String>>,
                ) {
                    let is_solver = inside
                        || (e.name == "Object"
                            && e.attr("ClassName").as_deref() == Some("Simulink.SolverCC"));
                    if is_solver {
                        let values: BTreeMap<_, _> = e
                            .children_named("P")
                            .filter_map(|p| Some((p.attr("Name")?, p.text())))
                            .collect();
                        if !values.is_empty() {
                            *out = Some(values);
                        }
                    }
                    for c in e.elements() {
                        find_solver(c, is_solver, out);
                    }
                }
                find_solver(root, false, &mut solver);
                if let Some(values) = solver {
                    return values;
                }
            }
        }
    }
    BTreeMap::new()
}

fn contains_assertion(root: &System) -> bool {
    let mut todo = vec![root];
    while let Some(system) = todo.pop() {
        for block in &system.blocks {
            if block.block_type == "Assertion" {
                return true;
            }
            if let Some(child) = &block.system {
                todo.push(child);
            }
        }
    }
    false
}

/// Decode a JSON value while refusing duplicate object keys. A last-wins map
/// would otherwise conceal a conflicting assertion configuration or reference.
struct UniqueJson(serde_json::Value);

impl<'de> serde::Deserialize<'de> for UniqueJson {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::{Error, MapAccess, SeqAccess, Visitor};
        struct UniqueVisitor;
        impl<'de> Visitor<'de> for UniqueVisitor {
            type Value = UniqueJson;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("JSON with unique object keys")
            }
            fn visit_bool<E: Error>(self, v: bool) -> Result<UniqueJson, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_i64<E: Error>(self, v: i64) -> Result<UniqueJson, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_u64<E: Error>(self, v: u64) -> Result<UniqueJson, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_f64<E: Error>(self, v: f64) -> Result<UniqueJson, E> {
                serde_json::Number::from_f64(v)
                    .map(|n| UniqueJson(n.into()))
                    .ok_or_else(|| E::custom("non-finite JSON number"))
            }
            fn visit_str<E: Error>(self, v: &str) -> Result<UniqueJson, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_string<E: Error>(self, v: String) -> Result<UniqueJson, E> {
                Ok(UniqueJson(v.into()))
            }
            fn visit_unit<E: Error>(self) -> Result<UniqueJson, E> {
                Ok(UniqueJson(serde_json::Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<UniqueJson, A::Error> {
                let mut values = Vec::new();
                while let Some(v) = seq.next_element::<UniqueJson>()? {
                    values.push(v.0);
                }
                Ok(UniqueJson(serde_json::Value::Array(values)))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<UniqueJson, A::Error> {
                let mut fields = serde_json::Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if fields.contains_key(&key) {
                        return Err(A::Error::custom("duplicate JSON key"));
                    }
                    fields.insert(key, map.next_value::<UniqueJson>()?.0);
                }
                Ok(UniqueJson(serde_json::Value::Object(fields)))
            }
        }
        d.deserialize_any(UniqueVisitor)
    }
}

fn is_config_set_ref(class: &str) -> bool {
    class == "ConfigSetRef" || class.ends_with(".ConfigSetRef")
}

/// This implementation supports per-block assertion settings only. Refuse
/// any explicit non-local AssertControl (even in an inactive config set)
/// instead of guessing which configuration overrides a verification block.
fn require_local_assert_control(pkg: &OpcPackage) -> Result<(), SlxError> {
    let unsupported = || {
        SlxError::Unsupported(
        "Assertion requires local AssertControl settings; non-local or ambiguous model verification configuration is not supported".into(),
    )
    };
    let mut parts: BTreeSet<String> = pkg
        .parts
        .iter()
        .filter(|p| {
            p.name.starts_with("simulink/configSet")
                || p.name == BD
                || p.name == "simulink/blockDiagram.json"
        })
        .map(|p| p.name.clone())
        .collect();
    let mut visited = BTreeSet::new();
    while let Some(path) = parts.pop_first() {
        if !visited.insert(path.clone()) {
            continue;
        }
        let part = pkg.part(&path).ok_or_else(unsupported)?;
        let is_info = path == "simulink/configSetInfo.xml" || path == "simulink/configSetInfo.json";
        if path.ends_with(".xml") {
            let doc = parse_xml(&path, &part.data).map_err(|_| unsupported())?;
            let mut root = None;
            let mut declaration = false;
            for node in &doc.nodes {
                match node {
                    XmlNode::Element(e) if root.is_none() => root = Some(e),
                    XmlNode::Text(t) if t.trim().is_empty() => {}
                    XmlNode::Comment(_) => {}
                    XmlNode::Decl(_) if root.is_none() && !declaration => declaration = true,
                    _ => return Err(unsupported()),
                }
            }
            let root = root.ok_or_else(unsupported)?;
            if !is_info {
                if path == BD {
                    if !matches!(root.name.as_str(), "ModelInformation" | "Model") {
                        return Err(unsupported());
                    }
                } else if root.name != "ConfigSet"
                    || !root
                        .elements()
                        .any(|e| matches!(e.name.as_str(), "Object" | "P"))
                {
                    return Err(unsupported());
                }
            }
            if is_info {
                if root.name != "ConfigSetInfo" || root.elements().any(|e| e.name != "ConfigSet") {
                    return Err(unsupported());
                }
                let mut active = 0;
                for config in root.children_named("ConfigSet") {
                    match config.attr("Active").as_deref() {
                        Some("true") => active += 1,
                        Some("false") | None => {}
                        _ => return Err(unsupported()),
                    }
                    let target = config.attr("PartName").ok_or_else(unsupported)?;
                    parts.insert(target.trim_start_matches('/').to_string());
                }
                if active != 1 {
                    return Err(unsupported());
                }
            }
            let mut todo = vec![root];
            while let Some(node) = todo.pop() {
                if is_config_set_ref(&node.name)
                    || node
                        .attr("ClassName")
                        .is_some_and(|class| is_config_set_ref(&class))
                {
                    return Err(unsupported());
                }
                if node.name == "P"
                    && node.attr("Name").as_deref() == Some("AssertControl")
                    && node.text().trim() != "UseLocalSettings"
                {
                    return Err(unsupported());
                }
                todo.extend(node.elements());
            }
        } else if path.ends_with(".json") {
            let UniqueJson(value) =
                serde_json::from_slice(&part.data).map_err(|_| unsupported())?;
            if !value.is_object() {
                return Err(unsupported());
            }
            if !is_info {
                if path == "simulink/blockDiagram.json" {
                    if !value.get("BlockDiagram").is_some_and(|v| v.is_object()) {
                        return Err(unsupported());
                    }
                } else if value.get("_object_class").and_then(|v| v.as_str())
                    != Some("Simulink.ConfigSet")
                    || !value
                        .pointer("/_properties/Components/_elements")
                        .is_some_and(|v| {
                            v.as_array()
                                .is_some_and(|a| !a.is_empty() && a.iter().all(|v| v.is_object()))
                        })
                {
                    return Err(unsupported());
                }
            }
            if is_info {
                let entries = value
                    .get("ConfigSetInfo")
                    .and_then(|v| v.as_array())
                    .ok_or_else(unsupported)?;
                let mut active = 0;
                for config in entries {
                    match config.get("Active") {
                        Some(serde_json::Value::Bool(true)) => active += 1,
                        Some(serde_json::Value::Bool(false)) | None => {}
                        _ => return Err(unsupported()),
                    }
                    let target = config
                        .get("PartName")
                        .and_then(|v| v.as_str())
                        .ok_or_else(unsupported)?;
                    parts.insert(target.trim_start_matches('/').to_string());
                }
                if active != 1 {
                    return Err(unsupported());
                }
            }
            let mut todo = vec![&value];
            while let Some(node) = todo.pop() {
                if let Some(fields) = node.as_object() {
                    if ["_object_class", "ClassName"].iter().any(|key| {
                        fields
                            .get(*key)
                            .and_then(|v| v.as_str())
                            .is_some_and(is_config_set_ref)
                    }) {
                        return Err(unsupported());
                    }
                    if let Some(control) = fields.get("AssertControl") {
                        if control.as_str().map(str::trim) != Some("UseLocalSettings") {
                            return Err(unsupported());
                        }
                    }
                    todo.extend(fields.values());
                } else if let Some(items) = node.as_array() {
                    todo.extend(items);
                }
            }
        } else {
            return Err(unsupported());
        }
    }
    Ok(())
}

/// Reads an SLX from bytes.
pub fn read_slx_bytes(bytes: &[u8], model_name: &str) -> Result<SlxImport, SlxError> {
    let pkg = read_package(bytes)?;
    let split = pkg.part(ROOT_SYS).is_some();
    if let Some(part) = pkg.part("simulink/blockDiagram.json") {
        let value: serde_json::Value = serde_json::from_slice(&part.data)
            .map_err(|_| SlxError::Unsupported("cannot parse blockDiagram.json".into()))?;
        if value.get("BlockDiagram").is_none() {
            let root_key = value
                .as_object()
                .and_then(|o| o.keys().next())
                .map(String::as_str)
                .unwrap_or("?");
            return Err(SlxError::Unsupported(format!(
                "unsupported blockDiagram.json root '{root_key}'"
            )));
        }
    }
    // `blockdiagram.xml` is a required part: one that exists but cannot be parsed is an
    // error, not a model that happens to look empty.
    if pkg.part(BD).is_some() {
        let doc = required_part(
            &pkg,
            BD,
            "no simulink/blockdiagram.xml or systems/system_root.xml",
        )?;
        if doc
            .root()
            .is_some_and(|r| r.children_named("Library").next().is_some())
        {
            return Err(SlxError::Unsupported(
                "this SLX is a block library, not a model".into(),
            ));
        }
    }
    let raw_sids = collect_sids(&pkg, split)?;
    let assigned = assign_sids(&raw_sids);
    let mut r = Reader {
        pkg: &pkg,
        report: ImportReport::default(),
        max_line: 0,
        line_ordinals: BTreeMap::new(),
        sid_map: assigned.lookup,
        sid_assignments: assigned.occurrences,
        sid_occurrences: BTreeMap::new(),
        physical: 0,
        control_connections: 0,
        orientation_approximated: 0,
        unplaced_lines: 0,
    };
    if assigned.renumbered > 0 {
        r.report.info.push(format!(
            "{} block SIDs were renumbered (non-numeric or duplicate SID)",
            assigned.renumbered
        ));
    }
    let root = if split {
        let doc = required_part(&pkg, ROOT_SYS, "cannot parse system_root.xml")?;
        let el = doc
            .root()
            .cloned()
            .ok_or_else(|| SlxError::Unsupported("empty system_root.xml".into()))?;
        r.system(&el, model_name)
    } else {
        let doc = required_part(
            &pkg,
            BD,
            "no simulink/blockdiagram.xml or systems/system_root.xml",
        )?;
        let root = doc
            .root()
            .ok_or_else(|| SlxError::Unsupported("empty blockdiagram.xml".into()))?;
        let model_el = root
            .children_named("Model")
            .next()
            .or(if root.name == "Model" {
                Some(root)
            } else {
                None
            });
        let sys_el = model_el
            .and_then(|m| m.children_named("System").next())
            .cloned();
        match sys_el {
            Some(s) => r.system(&s, model_name),
            None => return Err(SlxError::Unsupported("no root System element found".into())),
        }
    };
    let mut model = Model::new(model_name);
    model.root = root;
    if contains_assertion(&model.root) {
        require_local_assert_control(&pkg)?;
    }
    if r.orientation_approximated > 0 {
        r.report.info.push(format!(
            "{} blocks rotated by 180 degrees were mapped to a flip; port order may differ",
            r.orientation_approximated
        ));
    }
    // Optional parts that cannot be parsed are collected here and reported at the end.
    let mut part_warnings: Vec<String> = Vec::new();
    let settings = solver_settings(&pkg, &mut part_warnings);
    let config = config_values(&pkg, &mut part_warnings);
    if pkg
        .part("simulink/configSet0.json")
        .is_some_and(|p| serde_json::from_slice::<serde_json::Value>(&p.data).is_err())
    {
        r.report
            .warnings
            .push("cannot parse configSet0.json".into());
    }
    let value = |key: &str| {
        settings
            .get(key)
            .cloned()
            .or_else(|| config.get(key).cloned())
    };
    let mut num = |k: &str, default: f64| {
        let raw = value(k)?;
        if raw == "auto" && ["MaxStep", "RelTol", "AbsTol"].contains(&k) {
            return None;
        }
        if raw.eq_ignore_ascii_case("inf") && k == "StopTime" {
            r.report
                .warnings
                .push("StopTime inf is not supported; using 10".into());
            return Some(default);
        }
        match raw.trim().parse::<f64>() {
            Ok(v) if v.is_finite() => Some(v),
            _ => {
                r.report
                    .warnings
                    .push(format!("{k} '{raw}' is not a number; using {default}"));
                Some(default)
            }
        }
    };
    if let Some(v) = num("StartTime", model.config.start_time) {
        model.config.start_time = v;
    }
    if let Some(v) = num("StopTime", model.config.stop_time) {
        model.config.stop_time = v;
    }
    if let Some(v) = num("RelTol", model.config.rel_tol) {
        model.config.rel_tol = v;
    }
    if let Some(v) = num("AbsTol", model.config.abs_tol) {
        model.config.abs_tol = v;
    }
    if let Some(raw) = value("MaxStep") {
        if raw != "auto" {
            if let Ok(v) = raw.trim().parse::<f64>() {
                if v.is_finite() {
                    model.config.max_step = Some(v);
                } else {
                    r.report
                        .warnings
                        .push(format!("MaxStep '{raw}' is not a number; using default"));
                }
            } else {
                r.report
                    .warnings
                    .push(format!("MaxStep '{raw}' is not a number; using default"));
            }
        }
    }
    match settings
        .get("SolverName")
        .or_else(|| settings.get("Solver"))
        .cloned()
        .or_else(|| config.get("SolverName").cloned())
        .or_else(|| config.get("Solver").cloned())
        .as_deref()
    {
        Some("ode45") => model.config.solver = SolverKind::Ode45,
        Some("ode23") => model.config.solver = SolverKind::Ode23,
        Some("ode15s") => model.config.solver = SolverKind::Ode15s,
        // Fixed-step solvers (#160).
        Some("FixedStepDiscrete") => model.config.solver = SolverKind::FixedDiscrete,
        Some("ode1") => model.config.solver = SolverKind::Ode1,
        Some("ode2") => model.config.solver = SolverKind::Ode2,
        Some("ode3") => model.config.solver = SolverKind::Ode3,
        Some("ode4") => model.config.solver = SolverKind::Ode4,
        Some("ode5") => model.config.solver = SolverKind::Ode5,
        Some("FixedStepAuto") => {
            model.config.solver = SolverKind::Ode3;
            r.report.info.push("FixedStepAuto mapped to ode3".into());
        }
        Some(s @ ("ode8" | "ode14x")) => {
            model.config.solver = SolverKind::Ode5;
            r.report
                .warnings
                .push(format!("solver '{s}' is not supported; using ode5"));
        }
        Some(s) if !s.is_empty() && s != "VariableStepAuto" => r
            .report
            .warnings
            .push(format!("solver '{s}' is not supported; using auto (RK45)")),
        _ => {}
    }
    if model.config.solver.is_fixed_step() {
        if let Some(raw) = value("FixedStep") {
            let raw = raw.trim();
            if raw != "auto" {
                match raw.parse::<f64>() {
                    Ok(v) if v.is_finite() && v > 0.0 => model.config.fixed_step = Some(v),
                    _ => r
                        .report
                        .warnings
                        .push(format!("FixedStep '{raw}' is not a number; using auto")),
                }
            }
        }
    } else if let Some(v) = value("FixedStep").filter(|v| v.trim() != "auto") {
        r.report.info.push(format!(
            "FixedStep '{v}' is ignored by the variable-step solver"
        ));
    }
    model.config.output_step =
        ((model.config.stop_time - model.config.start_time) / 500.0).max(1e-6);
    r.report.info.push(format!(
        "output_step set to {} (Simulink logs at solver steps)",
        model.config.output_step
    ));
    r.report
        .info
        .push("line routing points are not imported (lines are auto-routed)".into());
    model.next_sid = model.max_sid() + 1;
    model.next_line_id = model.max_line_id() + 1;
    let baseline = model.clone();
    // Parts the importer never reads are checked too: one that exists but is not
    // well-formed XML means the package is damaged, and the user should hear about it.
    for part in &pkg.parts {
        if !part.name.ends_with(".xml") {
            continue;
        }
        if let Err(e) = parse_xml(&part.name, &part.data) {
            let prefix = format!("{}: could not be parsed (", part.name);
            let already_reported = part_warnings
                .iter()
                .chain(r.report.warnings.iter())
                .any(|warning| warning.starts_with(&prefix));
            if !already_reported {
                part_warnings.push(format!("{}: could not be parsed ({e}); ignored", part.name));
            }
        }
    }
    r.report.warnings.extend(part_warnings);
    // Parts simpylink does not read are written back unchanged (#178).
    let stateflow = pkg
        .parts
        .iter()
        .filter(|p| p.name.starts_with("simulink/stateflow/"))
        .count();
    if stateflow > 0 {
        r.report.preserved.push(format!(
            "Stateflow charts are kept as-is ({stateflow} parts)"
        ));
    }
    if pkg.part("simulink/modelWorkspace.mxarray").is_some() {
        r.report
            .preserved
            .push("model workspace kept as-is (not imported)".into());
    }
    let report = r.report;
    Ok(SlxImport {
        model,
        report,
        preserved: PreservedData {
            package: pkg.clone(),
            split_systems: split,
            sid_map: assigned.reverse,
            line_ordinals: r.line_ordinals,
            baseline,
        },
    })
}

/// Reads an SLX file.
pub fn read_slx(path: &Path) -> Result<SlxImport, SlxError> {
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "model".into());
    let bytes = std::fs::read(path)?;
    let mut imp = read_slx_bytes(&bytes, &name)?;
    let pkg = read_package(&bytes)?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    import_callback_scripts(&pkg, dir, &mut imp);
    Ok(imp)
}

/// `PreLoadFcn` / `InitFcn` of the model, from `blockdiagram.xml` or `blockDiagram.json`.
fn model_callbacks(pkg: &OpcPackage) -> Vec<(&'static str, String)> {
    let mut out = vec![];
    let json: Option<serde_json::Value> = pkg
        .part("simulink/blockDiagram.json")
        .and_then(|p| serde_json::from_slice(&p.data).ok());
    let xml = pkg.part(BD).and_then(|p| parse_xml(BD, &p.data).ok());
    for cb in ["PreLoadFcn", "InitFcn"] {
        let from_xml = xml.as_ref().and_then(|d| {
            let root = d.root()?;
            let model = root
                .children_named("Model")
                .next()
                .or((root.name == "Model").then_some(root))?;
            model
                .children_named("P")
                .find(|p| p.attr("Name").as_deref() == Some(cb))
                .map(|p| p.text())
        });
        let from_json = json
            .as_ref()
            .and_then(|v| v.get("BlockDiagram")?.get(cb)?.as_str().map(str::to_string));
        if let Some(text) = from_xml.or(from_json) {
            if !text.trim().is_empty() {
                out.push((cb, text));
            }
        }
    }
    out
}

/// The script a callback runs: `name` / `name;` → `name.m`, `run('path')` → `path`
/// (with `.m` added when missing). `None` for any other code.
pub fn callback_script(code: &str) -> Option<String> {
    let t = code.trim();
    let bare = t.strip_suffix(';').unwrap_or(t).trim();
    let mut chars = bare.chars();
    if matches!(chars.next(), Some(c) if c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Some(format!("{bare}.m"));
    }
    let inner = bare
        .strip_prefix("run")?
        .trim_start()
        .strip_prefix('(')?
        .strip_suffix(')')?
        .trim();
    let file = inner.strip_prefix('\'')?.strip_suffix('\'')?;
    if file.is_empty() || file.contains('\'') {
        return None;
    }
    Some(if file.ends_with(".m") {
        file.to_string()
    } else {
        format!("{file}.m")
    })
}

/// Imports variables from the `.m` scripts that `PreLoadFcn` / `InitFcn` run (#158).
///
/// Only plain assignments are read ([`sim_core::workspace::parse_m_assignments`]); the
/// scripts are looked up next to the model file. Later callbacks override earlier ones.
fn import_callback_scripts(pkg: &OpcPackage, dir: &Path, imp: &mut SlxImport) {
    for (cb, code) in model_callbacks(pkg) {
        let Some(file) = callback_script(&code) else {
            imp.report.warnings.push(format!(
                "callback {cb} is not a script name; variables may be undefined"
            ));
            continue;
        };
        let path = dir.join(&file);
        let text = match std::fs::read(&path) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(_) => {
                imp.report.warnings.push(format!(
                    "{cb} script '{file}' not found next to the model; variables may be undefined"
                ));
                continue;
            }
        };
        let m = sim_core::workspace::parse_m_assignments(&text);
        let n = m.assignments.len();
        for (name, expr) in m.assignments {
            imp.model.variables.insert(name, expr);
        }
        imp.report.info.push(format!(
            "imported {n} variables from {file} ({} lines skipped)",
            m.skipped.len()
        ));
    }
    // A FixedStep written as a variable (`Ts`) can be evaluated now (#160 §J).
    if imp.model.config.solver.is_fixed_step() && imp.model.config.fixed_step.is_none() {
        let mut ignored = vec![];
        let settings = solver_settings(pkg, &mut ignored);
        let raw = settings
            .get("FixedStep")
            .cloned()
            .or_else(|| config_values(pkg, &mut ignored).get("FixedStep").cloned());
        if let Some(raw) = raw.filter(|r| r.trim() != "auto") {
            let ws = sim_core::workspace::Workspace::from_definitions(&imp.model.variables)
                .unwrap_or_else(|_| sim_core::workspace::Workspace::new());
            if let Some(h) = sim_core::expr::parse_value_in(&raw, &ws)
                .ok()
                .and_then(|v| v.as_scalar())
                .filter(|h| h.is_finite() && *h > 0.0)
            {
                imp.model.config.fixed_step = Some(h);
                let stale = format!("FixedStep '{}' is not a number; using auto", raw.trim());
                imp.report.warnings.retain(|w| *w != stale);
                imp.report
                    .info
                    .push(format!("FixedStep '{}' evaluated to {h}", raw.trim()));
            }
        }
    }
    if pkg.part("simulink/modelWorkspace.mxarray").is_some() {
        imp.report
            .warnings
            .push("model workspace (modelWorkspace.mxarray) is not imported".into());
    }
    if !imp.model.variables.is_empty() {
        imp.model.format_version = imp.model.format_version.max(2);
    }
}

// ------------------------------------------------------------------ writing

pub(crate) fn p_el(name: &str, value: &str) -> XmlElement {
    let mut e = XmlElement::new("P");
    e.set_attr("Name", name);
    e.set_text(value);
    e
}

pub(crate) fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

fn sid_text(id: BlockId, sid_map: Option<&BTreeMap<BlockId, String>>) -> String {
    sid_map
        .and_then(|m| m.get(&id))
        .cloned()
        .unwrap_or_else(|| id.0.to_string())
}

fn branch_el(
    dst: Option<PortRef>,
    brs: &[Branch],
    sid_map: Option<&BTreeMap<BlockId, String>>,
    branch_start: Option<Point>,
) -> Vec<XmlElement> {
    let mut v = vec![];
    if let Some(d) = dst {
        v.push(p_el(
            "Dst",
            &format!("{}#in:{}", sid_text(d.block, sid_map), d.port),
        ));
    }
    for b in brs {
        let mut e = XmlElement::new("Branch");
        if let (Some(start), false) = (branch_start, b.points.is_empty()) {
            e.push(p_el("Points", &points_text(start, &b.points)));
        }
        let next = b.points.last().copied().or(branch_start);
        for c in branch_el(b.dst, &b.branches, sid_map, next) {
            e.push(c);
        }
        v.push(e);
    }
    v
}

/// Block types whose lowering reads `SampleTime`; explicit timing survives SLX
/// import/save/reopen even when the editor spec does not expose the parameter (#330).
const LOWERED_SAMPLE_TIME_BLOCKS: [&str; 24] = [
    "Constant",
    "Step",
    "Gain",
    "Sum",
    "Product",
    "Abs",
    "Signum",
    "Math",
    "Sqrt",
    "MinMax",
    "DeadZone",
    "Relay",
    "RelationalOperator",
    "Logic",
    "Trigonometry",
    "Lookup_n-D",
    "DataTypeConversion",
    "UnitDelay",
    "Delay",
    "DiscreteTransferFcn",
    "DiscreteIntegrator",
    "ZeroOrderHold",
    "Selector",
    "Sin",
];

/// Library path of the Ramp block (#171).
const RAMP_SOURCE: &str = "simulink/Sources/Ramp";
const REPEATING_SOURCE: &str = "simulink/Sources/Repeating Sequence";
const REPEATING_PARAMS: [&str; 2] = ["rep_seq_t", "rep_seq_y"];
/// Mask parameters of the Ramp block, as named in its InstanceData.
const RAMP_PARAMS: [&str; 3] = ["slope", "start", "InitialOutput"];

pub(crate) fn system_el(
    sys: &System,
    split: bool,
    parts: &mut Vec<(String, XmlElement)>,
    sid_map: Option<&BTreeMap<BlockId, String>>,
) -> XmlElement {
    let mut s = XmlElement::new("System");
    for b in &sys.blocks {
        let mut e = XmlElement::new("Block");
        let ramp = b.block_type == "Ramp";
        let repeating = b.block_type == "RepeatingSequence";
        let (bt, extra) = if b.block_type == "PIDController" {
            ("Reference", true)
        } else if ramp || repeating {
            ("Reference", false)
        } else {
            (b.block_type.as_str(), false)
        };
        e.set_attr("BlockType", bt);
        e.set_attr("Name", &b.name);
        e.set_attr("SID", &sid_text(b.sid, sid_map));
        let r = b.position;
        e.push(p_el(
            "Position",
            &format!(
                "[{}, {}, {}, {}]",
                fmt_num(r.left),
                fmt_num(r.top),
                fmt_num(r.right),
                fmt_num(r.bottom)
            ),
        ));
        if b.params.contains_key(OPAQUE_INPUTS) || b.params.contains_key(OPAQUE_OUTPUTS) {
            let mut pc = XmlElement::new("PortCounts");
            if let Some(n) = b.params.get(OPAQUE_INPUTS) {
                pc.set_attr("in", n);
            }
            if let Some(n) = b.params.get(OPAQUE_OUTPUTS) {
                pc.set_attr("out", n);
            }
            pc.self_closing = true;
            e.push(pc);
        }
        let (rotation, mirror) = orientation_to_slx(b.orientation);
        if let Some(rotation) = rotation {
            e.push(p_el("BlockRotation", rotation));
        }
        if mirror {
            e.push(p_el("BlockMirror", "on"));
        }
        if extra {
            e.push(p_el(
                "LibrarySourceBlock",
                "simulink/Continuous/PID Controller",
            ));
            e.push(p_el("SourceBlock", "slpidlib/PID Controller"));
            e.push(p_el("SourceType", "PID 1dof"));
            let mut inst = XmlElement::new("InstanceData");
            for k in ["P", "I", "D", "N", "Controller", "Form", "TimeDomain"] {
                if let Some(v) = b.params.get(k) {
                    inst.push(p_el(k, v));
                }
            }
            e.push(inst);
        } else if repeating {
            e.push(p_el("SourceBlock", REPEATING_SOURCE));
            e.push(p_el("SourceType", "Repeating Sequence"));
            let mut inst = XmlElement::new("InstanceData");
            for k in REPEATING_PARAMS
                .into_iter()
                .chain(["SampleTime", "OutDataTypeStr"])
            {
                if let Some(v) = b.params.get(k) {
                    inst.push(p_el(k, v));
                }
            }
            e.push(inst);
        } else if ramp {
            e.push(p_el("SourceBlock", RAMP_SOURCE));
            e.push(p_el("SourceType", "Ramp"));
            let mut inst = XmlElement::new("InstanceData");
            for k in RAMP_PARAMS {
                if let Some(v) = b.params.get(k) {
                    inst.push(p_el(k, v));
                }
            }
            e.push(inst);
        }
        if extra || ramp || repeating {
            if let Some(v) = b.params.get("Commented") {
                e.push(p_el("Commented", v));
            }
        } else {
            for (k, v) in &b.params {
                if !k.starts_with("__") {
                    e.push(p_el(k, v));
                }
            }
        }
        if let Some(c) = &b.system {
            let child = system_el(c, split, parts, sid_map);
            if split {
                let r = format!("system_{}", b.sid.0);
                parts.push((format!("simulink/systems/{r}.xml"), child));
                let mut refe = XmlElement::new("System");
                refe.set_attr("Ref", &r);
                refe.self_closing = true;
                e.push(refe);
            } else {
                e.push(child);
            }
        }
        s.push(e);
    }
    for l in &sys.lines {
        let mut e = XmlElement::new("Line");
        if !l.name.is_empty() {
            e.push(p_el("Name", &l.name));
        }
        e.push(p_el(
            "Src",
            &format!("{}#out:{}", sid_text(l.src.block, sid_map), l.src.port),
        ));
        let start = output_port_point(sys, l.src);
        if let (Some(start), false) = (start, l.points.is_empty()) {
            e.push(p_el("Points", &points_text(start, &l.points)));
        }
        let branch_start = l.points.last().copied().or(start);
        for c in branch_el(l.dst, &l.branches, sid_map, branch_start) {
            e.push(c);
        }
        s.push(e);
    }
    s
}

pub(crate) fn doc(root: XmlElement) -> Vec<u8> {
    let d = XmlDocument {
        nodes: vec![
            XmlNode::Decl("xml version=\"1.0\" encoding=\"utf-8\"".into()),
            XmlNode::Text("\n".into()),
            XmlNode::Element(root),
        ],
    };
    write_xml(&d)
}

/// Serializes a model to SLX bytes. With `preserved`, unknown parts of the original package are kept.
pub fn write_slx_bytes(
    model: &Model,
    preserved: Option<&PreservedData>,
) -> Result<Vec<u8>, SlxError> {
    if preserved.is_none() && contains_nested_selector(&model.root) {
        return Err(SlxError::Unsupported(
            "cannot write unsupported nested Selector XML without its original SLX package".into(),
        ));
    }
    if preserved.is_none() && contains_unsupported_repeating(&model.root) {
        return Err(SlxError::Unsupported(
            "cannot export unsupported Repeating Sequence XML without original package".into(),
        ));
    }
    if let Some(preserved) = preserved {
        if contains_assertion(&model.root) {
            require_local_assert_control(&preserved.package)?;
        }
        let mut package = crate::patch::patch_package(model, preserved)?;
        patch_orientations(&mut package, model, preserved)?;
        patch_solver_settings(&mut package, model, preserved)?;
        return write_package(&package);
    }
    write_package(&crate::create::create_package(
        model,
        &crate::create::utc_now(),
    ))
}

pub(crate) fn contains_nested_selector(system: &System) -> bool {
    system.blocks.iter().any(|block| {
        sim_core::library::selector_has_nested_xml(block)
            || block.system.as_ref().is_some_and(contains_nested_selector)
    })
}

pub(crate) fn unsupported_repeating(block: &Block) -> bool {
    block.block_type == "RepeatingSequence"
        && block.params.contains_key("__repeating_unsupported_xml")
}
pub(crate) fn contains_unsupported_repeating(system: &System) -> bool {
    system.blocks.iter().any(|block| {
        unsupported_repeating(block)
            || block
                .system
                .as_ref()
                .is_some_and(contains_unsupported_repeating)
    })
}

/// Writes an SLX file (never overwrites an existing file).
pub fn write_slx(
    model: &Model,
    preserved: Option<&PreservedData>,
    path: &Path,
) -> Result<(), SlxError> {
    if path.exists() {
        return Err(SlxError::Io(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!(
                "{} exists; simpylink never overwrites SLX files",
                path.display()
            ),
        )));
    }
    std::fs::write(path, write_slx_bytes(model, preserved)?)?;
    Ok(())
}
