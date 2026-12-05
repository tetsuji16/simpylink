//! Simulation IR types.
use sim_core::expr::Matrix;
use sim_core::ids::BlockId;
use sim_core::model::PortRef;

/// Signal identifier (one per output port).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SignalId(pub u32);

/// Resolved sample time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SampleTime {
    Constant,
    Continuous,
    Discrete { period: f64, offset: f64 },
}

/// The compiled model.
#[derive(Debug, Clone, PartialEq)]
pub struct SimIr {
    pub model_name: String,
    pub config: IrConfig,
    pub blocks: Vec<IrBlock>,
    pub signals: Vec<IrSignal>,
    pub num_cont_states: usize,
    pub num_disc_states: usize,
    pub discrete_rates: Vec<(f64, f64)>,
    pub breakpoints: Vec<f64>,
    pub logs: Vec<IrLog>,
    /// Zero crossings located by the variable-step solver, in execution order (#165).
    pub zero_crossings: Vec<IrZeroCrossing>,
    /// Evaluated model variables in name order (informational, #156).
    pub variables: Vec<IrVariable>,
}

/// One evaluated model variable (informational in generated code).
#[derive(Debug, Clone, PartialEq)]
pub struct IrVariable {
    /// Variable name as written in `Model::variables` (may contain dots).
    pub name: String,
    /// Expression text as written by the user.
    pub expr: String,
    /// Evaluated value.
    pub value: sim_core::expr::Value,
}

/// Solver configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct IrConfig {
    pub start_time: f64,
    pub stop_time: f64,
    pub output_step: f64,
    pub solver_method: String,
    pub rel_tol: f64,
    pub abs_tol: f64,
    pub max_step: Option<f64>,
    /// Fixed step size (fixed-step solvers only, #99). `None` = auto or variable-step.
    pub fixed_step: Option<f64>,
    /// Zero-crossing detection enabled in the model settings (#165).
    pub zero_crossing: bool,
}

/// One zero-crossing quantity of a block (#165).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IrZeroCrossing {
    pub block_sid: BlockId,
    /// Number of the quantity within the block, from 0.
    pub index: u32,
}

/// One signal.
#[derive(Debug, Clone, PartialEq)]
pub struct IrSignal {
    pub id: SignalId,
    pub source: PortRef,
    pub var_name: String,
    /// Number of elements (1 = scalar). Always 1 until vector signals land (#92).
    pub width: usize,
}

/// One non-virtual block in execution order.
#[derive(Debug, Clone, PartialEq)]
pub struct IrBlock {
    pub sid: BlockId,
    pub name: String,
    pub block_type: String,
    pub var_base: String,
    pub kind: IrBlockKind,
    pub inputs: Vec<Option<SignalId>>,
    pub outputs: Vec<SignalId>,
    pub sample_time: SampleTime,
    pub cont_state: Option<std::ops::Range<usize>>,
    pub disc_state: Option<std::ops::Range<usize>>,
    pub rate_index: Option<usize>,
    /// Width of the output signal (of input 1 for blocks without outputs), #162.
    pub width: usize,
}

/// Block semantics.
#[derive(Debug, Clone, PartialEq)]
pub enum IrBlockKind {
    Constant {
        value: f64,
    },
    /// Constant with two or more elements (vector signals, #161).
    ConstantVector {
        values: Vec<f64>,
    },
    Step {
        time: f64,
        before: f64,
        after: f64,
    },
    Gain {
        gain: f64,
    },
    /// Gain with two or more elements (vector gains, #161).
    GainVector {
        gains: Vec<f64>,
    },
    /// Signal routing: one output built from all inputs (#161).
    Mux {
        widths: Vec<usize>,
    },
    /// Signal routing: one input split into several outputs (#161).
    Demux {
        widths: Vec<usize>,
    },
    Sum {
        signs: Vec<i8>,
    },
    Product {
        ops: Vec<char>,
    },
    Abs,
    /// Trigonometric or hyperbolic function (#167).
    Trig {
        op: TrigOp,
    },
    /// Sign of the input (#167).
    Signum,
    /// Math Function operator (#168).
    MathFn {
        op: MathOp,
    },
    /// Sqrt block operator (#168).
    Sqrt {
        op: SqrtOp,
    },
    /// Minimum or maximum of `inputs` signals (#169).
    MinMax {
        is_max: bool,
        inputs: u32,
    },
    /// Dead Zone with `lower` and `upper` bounds (#169).
    DeadZone {
        lower: f64,
        upper: f64,
    },
    /// Relational operator (#170).
    Relational {
        op: RelOp,
    },
    /// Logical operator on `inputs` signals (#170).
    Logic {
        op: LogicOp,
        inputs: u32,
    },
    Bias {
        bias: f64,
    },
    Saturate {
        upper: f64,
        lower: f64,
    },
    /// criteria: 0 = u2 >= T, 1 = u2 > T, 2 = u2 != 0
    Switch {
        criteria: u8,
        threshold: f64,
    },
    Scope,
    /// Delay by `n` samples (#174); `n == 0` passes the input through.
    Delay {
        n: usize,
        x0: f64,
    },
    /// Discrete transfer function realised in controllable canonical form (#174).
    DiscreteTransferFcn {
        a: Matrix,
        b: Vec<f64>,
        c: Vec<f64>,
        d: f64,
        x0: Vec<f64>,
    },
    /// 1-D Lookup Table (#173).
    Lookup1D {
        bp: Vec<f64>,
        table: Vec<f64>,
        interp: Interp1,
        extrap: Extrap1,
    },
    /// Display sink, logged as a channel (#172).
    Display,
    /// To Workspace sink, logged as a channel named `variable` (#172).
    ToWorkspace {
        variable: String,
    },
    /// Data Type Conversion computed in double (#172).
    DataTypeConversion {
        conv: DtcConv,
    },
    /// Consume an input signal without producing an output.
    Terminator,
    Outport {
        port: u32,
    },
    Integrator {
        x0: f64,
        /// Per-element initial condition when it has two or more elements (#162).
        x0_vec: Option<Vec<f64>>,
    },
    TransferFcn {
        a: Matrix,
        b: Vec<f64>,
        c: Vec<f64>,
        d: f64,
    },
    StateSpace {
        a: Matrix,
        b: Vec<f64>,
        c: Vec<f64>,
        d: f64,
        x0: Vec<f64>,
    },
    UnitDelay {
        x0: f64,
        /// Per-element initial condition when it has two or more elements (#162).
        x0_vec: Option<Vec<f64>>,
    },
    /// Sample the input at the sample time and hold it (#166).
    ZeroOrderHold,
    DiscreteIntegrator {
        gain: f64,
        x0: f64,
        /// Per-element initial condition when it has two or more elements (#162).
        x0_vec: Option<Vec<f64>>,
    },
    Pid {
        p: f64,
        i: f64,
        d: f64,
        n: f64,
    },
    SineWave {
        amplitude: f64,
        bias: f64,
        frequency: f64,
        phase: f64,
    },
    Clock,
    /// Time-based Pulse Generator (#171): `amplitude` for `width_frac` of each period.
    Pulse {
        amplitude: f64,
        period: f64,
        width_frac: f64,
        delay: f64,
    },
    /// Ramp (#171): `x0` until `start`, then rising at `slope`.
    Ramp {
        slope: f64,
        start: f64,
        x0: f64,
    },
}

impl IrBlockKind {
    /// True if inputs are needed to compute outputs at the same time.
    pub fn direct_feedthrough(&self) -> bool {
        // Every kind is listed so that a new block kind must decide here (#205).
        match self {
            IrBlockKind::TransferFcn { d, .. }
            | IrBlockKind::StateSpace { d, .. }
            | IrBlockKind::DiscreteTransferFcn { d, .. } => *d != 0.0,
            IrBlockKind::Delay { n, .. } => *n == 0,
            // Output = P*u + I-state + D*N*(u - filter state): without P and D the
            // input does not reach the output in the same step (#205, unverified
            // against Simulink).
            IrBlockKind::Pid { p, d, .. } => *p != 0.0 || *d != 0.0,
            IrBlockKind::Constant { .. }
            | IrBlockKind::ConstantVector { .. }
            | IrBlockKind::Step { .. }
            | IrBlockKind::Integrator { .. }
            | IrBlockKind::UnitDelay { .. }
            | IrBlockKind::DiscreteIntegrator { .. }
            | IrBlockKind::SineWave { .. }
            | IrBlockKind::Clock
            | IrBlockKind::Pulse { .. }
            | IrBlockKind::Ramp { .. } => false,
            IrBlockKind::Gain { .. }
            | IrBlockKind::GainVector { .. }
            | IrBlockKind::Mux { .. }
            | IrBlockKind::Demux { .. }
            | IrBlockKind::Sum { .. }
            | IrBlockKind::Product { .. }
            | IrBlockKind::Abs
            | IrBlockKind::Trig { .. }
            | IrBlockKind::Signum
            | IrBlockKind::MathFn { .. }
            | IrBlockKind::Sqrt { .. }
            | IrBlockKind::MinMax { .. }
            | IrBlockKind::DeadZone { .. }
            | IrBlockKind::Relational { .. }
            | IrBlockKind::Logic { .. }
            | IrBlockKind::Bias { .. }
            | IrBlockKind::Saturate { .. }
            | IrBlockKind::Switch { .. }
            | IrBlockKind::Scope
            | IrBlockKind::Display
            | IrBlockKind::ToWorkspace { .. }
            | IrBlockKind::DataTypeConversion { .. }
            | IrBlockKind::Lookup1D { .. }
            | IrBlockKind::Terminator
            | IrBlockKind::Outport { .. }
            | IrBlockKind::ZeroOrderHold => true,
        }
    }
    /// Number of elements of a vector initial condition (1 for a scalar or none).
    pub fn initial_width(&self) -> usize {
        match self {
            IrBlockKind::Integrator { x0_vec, .. }
            | IrBlockKind::UnitDelay { x0_vec, .. }
            | IrBlockKind::DiscreteIntegrator { x0_vec, .. } => x0_vec.as_ref().map_or(1, Vec::len),
            _ => 1,
        }
    }
    /// Number of zero-crossing quantities of a scalar continuous block (#165).
    pub fn num_zero_crossings(&self) -> u32 {
        match self {
            IrBlockKind::Saturate { .. } => 2,
            IrBlockKind::Switch { .. } | IrBlockKind::Abs => 1,
            _ => 0,
        }
    }
    /// True for blocks whose state count equals their signal width (#162).
    pub fn state_per_element(&self) -> bool {
        matches!(
            self,
            IrBlockKind::Integrator { .. }
                | IrBlockKind::UnitDelay { .. }
                | IrBlockKind::DiscreteIntegrator { .. }
                | IrBlockKind::ZeroOrderHold
        )
    }
    /// Number of continuous states.
    pub fn num_cont_states(&self) -> usize {
        match self {
            IrBlockKind::Integrator { .. } => 1,
            IrBlockKind::TransferFcn { a, .. } | IrBlockKind::StateSpace { a, .. } => a.rows,
            IrBlockKind::Pid { .. } => 2,
            _ => 0,
        }
    }
    /// Number of discrete states.
    pub fn num_disc_states(&self) -> usize {
        match self {
            IrBlockKind::UnitDelay { .. }
            | IrBlockKind::DiscreteIntegrator { .. }
            | IrBlockKind::ZeroOrderHold => 1,
            IrBlockKind::Delay { n, .. } => *n,
            IrBlockKind::DiscreteTransferFcn { a, .. } => a.rows,
            _ => 0,
        }
    }
    /// True if the block requires a discrete sample time.
    pub fn needs_discrete(&self) -> bool {
        match self {
            // A Zero-Order Hold that inherits a continuous or constant sample time
            // passes its input through (DES-07 §5, #166).
            IrBlockKind::ZeroOrderHold => false,
            _ => self.num_disc_states() > 0,
        }
    }
}

/// Trigonometric function operators (#167).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrigOp {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Sinh,
    Cosh,
    Tanh,
    Asinh,
    Acosh,
    Atanh,
}

impl TrigOp {
    /// Name of the `math` function (atan2 is handled separately).
    pub fn py_name(&self) -> &'static str {
        match self {
            TrigOp::Sin => "sin",
            TrigOp::Cos => "cos",
            TrigOp::Tan => "tan",
            TrigOp::Asin => "asin",
            TrigOp::Acos => "acos",
            TrigOp::Atan => "atan",
            TrigOp::Atan2 => "atan2",
            TrigOp::Sinh => "sinh",
            TrigOp::Cosh => "cosh",
            TrigOp::Tanh => "tanh",
            TrigOp::Asinh => "asinh",
            TrigOp::Acosh => "acosh",
            TrigOp::Atanh => "atanh",
        }
    }
}

/// Math Function operators (#168).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathOp {
    Exp,
    Log,
    TenToU,
    Log10,
    MagnitudeSquared,
    Square,
    Sqrt,
    Pow,
    Conj,
    Reciprocal,
    Hypot,
    Rem,
    Mod,
    Transpose,
    Hermitian,
}

/// Sqrt block operators (#168).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SqrtOp {
    Sqrt,
    SignedSqrt,
    RSqrt,
}

/// Relational operators (#170).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelOp {
    Eq,
    Ne,
    Lt,
    Le,
    Ge,
    Gt,
    IsInf,
    IsNaN,
    IsFinite,
}

impl RelOp {
    /// The Python comparison operator, or `None` for the type checks.
    pub fn py_operator(self) -> Option<&'static str> {
        match self {
            RelOp::Eq => Some("=="),
            RelOp::Ne => Some("!="),
            RelOp::Lt => Some("<"),
            RelOp::Le => Some("<="),
            RelOp::Ge => Some(">="),
            RelOp::Gt => Some(">"),
            RelOp::IsInf | RelOp::IsNaN | RelOp::IsFinite => None,
        }
    }
}

/// Logical operators (#170).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicOp {
    And,
    Or,
    Nand,
    Nor,
    Xor,
    Nxor,
    Not,
}

/// Interpolation of a 1-D Lookup Table (#173).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interp1 {
    Linear,
    Flat,
    Nearest,
    Above,
}

/// Extrapolation of a 1-D Lookup Table (#173).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extrap1 {
    Linear,
    Clip,
}

impl Interp1 {
    /// Name passed to the generated `_lookup1d` helper.
    pub fn py_name(self) -> &'static str {
        match self {
            Interp1::Linear => "linear",
            Interp1::Flat => "flat",
            Interp1::Nearest => "nearest",
            Interp1::Above => "above",
        }
    }
}

impl Extrap1 {
    /// Name passed to the generated `_lookup1d` helper.
    pub fn py_name(self) -> &'static str {
        match self {
            Extrap1::Linear => "linear",
            Extrap1::Clip => "clip",
        }
    }
}

/// What a Data Type Conversion computes (#172).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DtcConv {
    /// double, single and inherited types: the input unchanged.
    PassThrough,
    /// boolean: 1.0 for a nonzero input, else 0.0.
    Boolean,
    /// int8 … uint32: rounded, then saturated or wrapped to the range.
    Int {
        bits: u32,
        signed: bool,
        round: DtcRound,
        saturate: bool,
    },
}

/// Integer rounding mode of a Data Type Conversion (#172).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DtcRound {
    /// Toward zero (also used for Simplest).
    Zero,
    Floor,
    Ceiling,
    /// Toward +inf at halves: floor(u + 0.5).
    Nearest,
    /// Away from zero at halves.
    Round,
    /// To even at halves.
    Convergent,
}

impl DtcRound {
    /// Name passed to the generated `_to_int` helper.
    pub fn py_name(self) -> &'static str {
        match self {
            DtcRound::Zero => "zero",
            DtcRound::Floor => "floor",
            DtcRound::Ceiling => "ceiling",
            DtcRound::Nearest => "nearest",
            DtcRound::Round => "round",
            DtcRound::Convergent => "convergent",
        }
    }
}

/// One logged channel.
#[derive(Debug, Clone, PartialEq)]
pub struct IrLog {
    pub name: String,
    pub block_sid: BlockId,
    pub port: u32,
    pub signal: Option<SignalId>,
    /// 1-based element of a vector signal, `None` for a scalar (#164).
    pub element: Option<u32>,
}
