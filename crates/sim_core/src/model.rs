//! Model data structures (JSON format v1, see DES-02).
use crate::geom::{Point, Rect};
use crate::ids::{BlockId, LineId};
use crate::path::SystemPath;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Format marker written to every model file.
pub const MODEL_FORMAT: &str = "simpylink-model";
/// Oldest model format version written; files that use no v2 feature are still written as v1.
pub const MODEL_FORMAT_VERSION: u32 = 1;
/// Newest model format version this build reads and writes (adds `variables`,
/// fixed-step solvers and `SimConfig::fixed_step`, see #94/#99).
pub const MODEL_FORMAT_VERSION_MAX: u32 = 2;

/// A complete model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// Format name; always `simpylink-model`.
    pub format: String,
    /// Format version (1 or 2).
    pub format_version: u32,
    /// Model name.
    pub name: String,
    /// Simulation settings.
    pub config: SimConfig,
    /// Next unused block SID.
    pub next_sid: u32,
    /// Next unused line id.
    pub next_line_id: u32,
    /// Top-level system.
    pub root: System,
    /// Model variables: name → expression (format v2, #94). Empty in v1 files.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variables: BTreeMap<String, String>,
}

/// Simulation settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimConfig {
    /// Start time in seconds.
    pub start_time: f64,
    /// Stop time in seconds; greater than `start_time`.
    pub stop_time: f64,
    /// ODE solver.
    pub solver: SolverKind,
    /// Relative tolerance (variable-step solvers).
    pub rel_tol: f64,
    /// Absolute tolerance (variable-step solvers).
    pub abs_tol: f64,
    /// Largest step in seconds; `None` = automatic.
    pub max_step: Option<f64>,
    /// Interval between logged samples in seconds.
    pub output_step: f64,
    /// Fixed step size for fixed-step solvers; `None` = auto (#99). Format v2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed_step: Option<f64>,
    /// Locate zero crossings with the variable-step solver (#165). Format v2 when off.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub zero_crossing: bool,
}

fn default_true() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

impl Default for SimConfig {
    fn default() -> Self {
        SimConfig {
            start_time: 0.0,
            stop_time: 10.0,
            solver: SolverKind::Auto,
            rel_tol: 1e-3,
            abs_tol: 1e-6,
            max_step: None,
            output_step: 0.01,
            fixed_step: None,
            zero_crossing: true,
        }
    }
}

/// Solver selection. Variable-step solvers map to SciPy methods; fixed-step solvers
/// (format v2, #99) are integrated by the generated runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SolverKind {
    /// Automatic; currently the same as `Ode45`.
    Auto,
    /// Dormand–Prince 4(5) (SciPy `RK45`).
    Ode45,
    /// Bogacki–Shampine 2(3) (SciPy `RK23`).
    Ode23,
    /// Stiff solver (SciPy `BDF`).
    Ode15s,
    /// Fixed-step, no continuous states allowed (Simulink "discrete (no continuous states)").
    FixedDiscrete,
    /// Fixed-step Euler.
    Ode1,
    /// Fixed-step Heun.
    Ode2,
    /// Fixed-step Bogacki-Shampine.
    Ode3,
    /// Fixed-step classic Runge-Kutta.
    Ode4,
    /// Fixed-step Dormand-Prince.
    Ode5,
}

impl SolverKind {
    /// All solvers in UI order.
    pub const ALL: [SolverKind; 10] = [
        SolverKind::Auto,
        SolverKind::Ode45,
        SolverKind::Ode23,
        SolverKind::Ode15s,
        SolverKind::FixedDiscrete,
        SolverKind::Ode1,
        SolverKind::Ode2,
        SolverKind::Ode3,
        SolverKind::Ode4,
        SolverKind::Ode5,
    ];
    /// Display label.
    pub fn label(&self) -> &'static str {
        match self {
            SolverKind::Auto => "auto (RK45)",
            SolverKind::Ode45 => "ode45 (RK45)",
            SolverKind::Ode23 => "ode23 (RK23)",
            SolverKind::Ode15s => "ode15s (BDF)",
            SolverKind::FixedDiscrete => "discrete (fixed-step, no continuous states)",
            SolverKind::Ode1 => "ode1 (Euler, fixed-step)",
            SolverKind::Ode2 => "ode2 (Heun, fixed-step)",
            SolverKind::Ode3 => "ode3 (Bogacki-Shampine, fixed-step)",
            SolverKind::Ode4 => "ode4 (Runge-Kutta, fixed-step)",
            SolverKind::Ode5 => "ode5 (Dormand-Prince, fixed-step)",
        }
    }
    /// Simulink `SolverName` value for this solver.
    pub fn simulink_name(&self) -> &'static str {
        match self {
            SolverKind::Auto => "VariableStepAuto",
            SolverKind::Ode45 => "ode45",
            SolverKind::Ode23 => "ode23",
            SolverKind::Ode15s => "ode15s",
            SolverKind::FixedDiscrete => "FixedStepDiscrete",
            SolverKind::Ode1 => "ode1",
            SolverKind::Ode2 => "ode2",
            SolverKind::Ode3 => "ode3",
            SolverKind::Ode4 => "ode4",
            SolverKind::Ode5 => "ode5",
        }
    }
    /// True for fixed-step solvers.
    pub fn is_fixed_step(&self) -> bool {
        !matches!(
            self,
            SolverKind::Auto | SolverKind::Ode45 | SolverKind::Ode23 | SolverKind::Ode15s
        )
    }
}

/// A (sub)system: blocks and lines. Invariants: blocks sorted by sid, lines by id.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct System {
    /// Blocks, sorted by SID.
    pub blocks: Vec<Block>,
    /// Lines, sorted by id.
    pub lines: Vec<Line>,
}

/// A block instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    /// Unique block id across the whole model.
    pub sid: BlockId,
    /// Simulink BlockType, e.g. `Gain`.
    pub block_type: String,
    /// Name, unique within its system.
    pub name: String,
    /// Rectangle in model units.
    pub position: Rect,
    #[serde(default)]
    /// Rotation and mirroring.
    pub orientation: Orientation,
    /// Parameters as Simulink-style strings, by name.
    pub params: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Contents of a subsystem; `None` for other blocks.
    pub system: Option<System>,
}

/// Whether a block is commented out (#179), from its `Commented` parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Commented {
    /// Simulated normally.
    No,
    /// `on`: treated as absent; its outputs are unconnected.
    Out,
    /// `through`: each input passes to the output of the same number.
    Through,
}

impl Block {
    /// Comment-out state from the `Commented` parameter (`on` or `through`).
    pub fn commented(&self) -> Commented {
        match self.params.get("Commented").map(|v| v.trim()) {
            Some("on") => Commented::Out,
            Some("through") => Commented::Through,
            _ => Commented::No,
        }
    }
}

/// Block orientation (only Right is drawn in v0.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    #[default]
    /// Inputs on the left, outputs on the right (default).
    Right,
    /// Inputs on the right, outputs on the left.
    Left,
    /// Inputs at the bottom, outputs at the top.
    Up,
    /// Inputs at the top, outputs at the bottom.
    Down,
}

impl Orientation {
    /// Ctrl+R: clockwise rotation.
    pub fn rotated_cw(self) -> Self {
        match self {
            Orientation::Right => Orientation::Down,
            Orientation::Down => Orientation::Left,
            Orientation::Left => Orientation::Up,
            Orientation::Up => Orientation::Right,
        }
    }
    /// Ctrl+Shift+R: counter-clockwise rotation.
    pub fn rotated_ccw(self) -> Self {
        self.rotated_cw().rotated_cw().rotated_cw()
    }
    /// Ctrl+I: flip.
    pub fn flipped(self) -> Self {
        match self {
            Orientation::Right => Orientation::Left,
            Orientation::Left => Orientation::Right,
            Orientation::Up => Orientation::Down,
            Orientation::Down => Orientation::Up,
        }
    }
}

/// Port reference; port numbers start at 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PortRef {
    /// The block.
    pub block: BlockId,
    /// Port number, from 1.
    pub port: u32,
}

/// Branch tap position on the parent polyline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TapPoint {
    /// Index of the polyline segment, from 0.
    pub segment: u32,
    /// Position along the segment, 0.0 (start) to 1.0 (end).
    pub t: f64,
}

/// A signal line from one output port.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// Unique line id across the whole model.
    pub id: LineId,
    /// Output port the line starts at.
    pub src: PortRef,
    #[serde(default)]
    /// Bend points; empty for automatic routing.
    pub points: Vec<Point>,
    #[serde(default)]
    /// Input port the line ends at; `None` for a dangling line.
    pub dst: Option<PortRef>,
    #[serde(default)]
    /// Branches tapped off this line.
    pub branches: Vec<Branch>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    /// Signal name; empty when unnamed.
    pub name: String,
}

/// A branch of a line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Branch {
    /// Where the branch leaves its parent.
    pub tap: TapPoint,
    #[serde(default)]
    /// Bend points; empty for automatic routing.
    pub points: Vec<Point>,
    #[serde(default)]
    /// Input port the branch ends at; `None` if dangling.
    pub dst: Option<PortRef>,
    #[serde(default)]
    /// Sub-branches.
    pub branches: Vec<Branch>,
}

impl Model {
    /// Locate a globally unique SID in its containing system.
    pub fn block_path(&self, sid: BlockId) -> Option<SystemPath> {
        let mut todo = vec![(&self.root, SystemPath::root())];
        while let Some((system, path)) = todo.pop() {
            if system.block(sid).is_some() {
                return Some(path);
            }
            for block in system.blocks.iter().rev() {
                if let Some(child) = &block.system {
                    todo.push((child, path.child(block.sid)));
                }
            }
        }
        None
    }

    /// Lowest format version that can represent this model (1 unless a v2 feature is used).
    pub fn required_format_version(&self) -> u32 {
        if !self.variables.is_empty()
            || self.config.solver.is_fixed_step()
            || self.config.fixed_step.is_some()
            || !self.config.zero_crossing
        {
            2
        } else {
            MODEL_FORMAT_VERSION
        }
    }
    /// Empty model with default configuration.
    pub fn new(name: &str) -> Model {
        Model {
            format: MODEL_FORMAT.to_string(),
            format_version: MODEL_FORMAT_VERSION,
            name: name.to_string(),
            config: SimConfig::default(),
            next_sid: 1,
            next_line_id: 1,
            root: System::default(),
            variables: BTreeMap::new(),
        }
    }
    /// Allocates a new SID.
    pub fn alloc_sid(&mut self) -> BlockId {
        let id = BlockId(self.next_sid);
        self.next_sid += 1;
        id
    }
    /// Allocates a new line id.
    pub fn alloc_line_id(&mut self) -> LineId {
        let id = LineId(self.next_line_id);
        self.next_line_id += 1;
        id
    }
    /// System at `path`.
    pub fn system(&self, path: &SystemPath) -> Option<&System> {
        let mut sys = &self.root;
        for sid in &path.0 {
            sys = sys.block(*sid)?.system.as_ref()?;
        }
        Some(sys)
    }
    /// Whether two systems lie within the same nearest atomic subsystem boundary.
    /// The root and its virtual descendants form one scope; a nested atomic
    /// subsystem starts another. Invalid paths never share a scope.
    pub fn same_atomic_scope(&self, a: &SystemPath, b: &SystemPath) -> bool {
        self.atomic_scope(a)
            .is_some_and(|owner| self.atomic_scope(b) == Some(owner))
    }

    fn atomic_scope<'p>(&self, path: &'p SystemPath) -> Option<&'p [BlockId]> {
        let mut system = &self.root;
        let mut owner_len = 0;
        for (index, sid) in path.0.iter().enumerate() {
            let block = system.block(*sid)?;
            system = block.system.as_ref()?;
            if block
                .params
                .get("TreatAsAtomicUnit")
                .is_some_and(|v| v == "on")
            {
                owner_len = index + 1;
            }
        }
        Some(&path.0[..owner_len])
    }

    /// Mutable system at `path`.
    pub fn system_mut(&mut self, path: &SystemPath) -> Option<&mut System> {
        let mut sys = &mut self.root;
        for sid in &path.0 {
            sys = sys.block_mut(*sid)?.system.as_mut()?;
        }
        Some(sys)
    }
    /// Largest SID in all levels (0 if none).
    pub fn max_sid(&self) -> u32 {
        fn rec(s: &System) -> u32 {
            s.blocks
                .iter()
                .map(|b| b.sid.0.max(b.system.as_ref().map(rec).unwrap_or(0)))
                .max()
                .unwrap_or(0)
        }
        rec(&self.root)
    }
    /// Largest line id in all levels (0 if none).
    pub fn max_line_id(&self) -> u32 {
        fn rec(s: &System) -> u32 {
            let l = s.lines.iter().map(|l| l.id.0).max().unwrap_or(0);
            let b = s
                .blocks
                .iter()
                .filter_map(|b| b.system.as_ref().map(rec))
                .max()
                .unwrap_or(0);
            l.max(b)
        }
        rec(&self.root)
    }
}

impl System {
    /// Block by sid.
    pub fn block(&self, sid: BlockId) -> Option<&Block> {
        self.blocks.iter().find(|b| b.sid == sid)
    }
    /// Mutable block by sid.
    pub fn block_mut(&mut self, sid: BlockId) -> Option<&mut Block> {
        self.blocks.iter_mut().find(|b| b.sid == sid)
    }
    /// Line by id.
    pub fn line(&self, id: LineId) -> Option<&Line> {
        self.lines.iter().find(|l| l.id == id)
    }
    /// Mutable line by id.
    pub fn line_mut(&mut self, id: LineId) -> Option<&mut Line> {
        self.lines.iter_mut().find(|l| l.id == id)
    }
    /// Inserts keeping sid order.
    pub fn insert_block_sorted(&mut self, b: Block) {
        let idx = self.blocks.partition_point(|x| x.sid <= b.sid);
        self.blocks.insert(idx, b);
    }
    /// Inserts keeping id order.
    pub fn insert_line_sorted(&mut self, l: Line) {
        let idx = self.lines.partition_point(|x| x.id <= l.id);
        self.lines.insert(idx, l);
    }
    /// Block by exact name.
    pub fn block_by_name(&self, name: &str) -> Option<&Block> {
        self.blocks.iter().find(|b| b.name == name)
    }
}

impl Line {
    /// All destinations (depth first, declaration order).
    pub fn destinations(&self) -> Vec<PortRef> {
        fn rec(bs: &[Branch], out: &mut Vec<PortRef>) {
            for b in bs {
                if let Some(d) = b.dst {
                    out.push(d);
                }
                rec(&b.branches, out);
            }
        }
        let mut out = vec![];
        if let Some(d) = self.dst {
            out.push(d);
        }
        rec(&self.branches, &mut out);
        out
    }
}
