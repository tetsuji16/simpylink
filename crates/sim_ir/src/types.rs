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
    /// Computed once; never changes during the run.
    Constant,
    /// Updated by the ODE solver at every step.
    Continuous,
    /// Updated every `period` seconds, starting at `offset`.
    Discrete {
        /// Sample period in seconds, greater than 0.
        period: f64,
        /// Offset in seconds, in `[0, period)`.
        offset: f64,
    },
}

/// The compiled model.
#[derive(Debug, Clone, PartialEq)]
pub struct SimIr {
    /// Model name, used for the generated file and results.
    pub model_name: String,
    /// Solver settings.
    pub config: IrConfig,
    /// Non-virtual blocks in execution order.
    pub blocks: Vec<IrBlock>,
    /// All signals, indexed by `SignalId`.
    pub signals: Vec<IrSignal>,
    /// Total number of continuous states.
    pub num_cont_states: usize,
    /// Total mathematical discrete states (excludes output caches).
    pub num_disc_states: usize,
    /// Additional held-output slots appended to the recurrence state storage.
    pub num_held_outputs: usize,
    /// Distinct discrete rates as (period, offset) in seconds.
    pub discrete_rates: Vec<(f64, f64)>,
    /// Times in seconds where the solver must stop and restart (e.g. Step edges), sorted.
    pub breakpoints: Vec<f64>,
    /// Exact decimal identities for workspace knots and scheduled periodic source knots or edges.
    /// Empty for models using the legacy ordinary breakpoint list.
    pub precise_breakpoints: Vec<String>,
    /// Initial state and transition times by Pulse block SID.
    pub pulse_schedules: std::collections::BTreeMap<BlockId, IrPulseSchedule>,
    /// Logged channels in output column order.
    pub logs: Vec<IrLog>,
    /// Zero crossings located by the variable-step solver, in execution order (#165).
    pub zero_crossings: Vec<IrZeroCrossing>,
    /// Evaluated model variables in name order (informational, #156).
    pub variables: Vec<IrVariable>,
}

/// Authoritative right-continuous pulse state inside the simulation horizon.
#[derive(Debug, Clone, PartialEq)]
pub struct IrPulseSchedule {
    /// Whether the pulse is high at the exact configured start time.
    pub initial_high: bool,
    /// Ordered float times of alternating state transitions after start.
    pub transitions: Vec<f64>,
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
    /// Start time in seconds.
    pub start_time: f64,
    /// Stop time in seconds.
    pub stop_time: f64,
    /// Interval between logged samples in seconds.
    pub output_step: f64,
    /// SciPy solver name (e.g. `RK45`) or a fixed-step method name.
    pub solver_method: String,
    /// Relative tolerance of variable-step solvers.
    pub rel_tol: f64,
    /// Absolute tolerance of variable-step solvers.
    pub abs_tol: f64,
    /// Largest solver step in seconds; `None` lets the solver choose.
    pub max_step: Option<f64>,
    /// Fixed step size (fixed-step solvers only, #99). `None` = auto or variable-step.
    pub fixed_step: Option<f64>,
    /// No explicit step or rate: partition the exact configured span into 50.
    pub auto_span_step: bool,
    /// Zero-crossing detection enabled in the model settings (#165).
    pub zero_crossing: bool,
}

/// One zero-crossing quantity of a block (#165).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IrZeroCrossing {
    /// SID of the block that owns the quantity.
    pub block_sid: BlockId,
    /// Number of the quantity within the block, from 0.
    pub index: u32,
}

/// One signal.
#[derive(Debug, Clone, PartialEq)]
pub struct IrSignal {
    /// Identifier, equal to the index in `SimIr::signals`.
    pub id: SignalId,
    /// Output port that drives the signal.
    pub source: PortRef,
    /// Python variable name in the generated code.
    pub var_name: String,
    /// Number of elements (1 = scalar). Always 1 until vector signals land (#92).
    pub width: usize,
}

/// One non-virtual block in execution order.
#[derive(Debug, Clone, PartialEq)]
pub struct IrBlock {
    /// Block SID in the model.
    pub sid: BlockId,
    /// Block name in the model.
    pub name: String,
    /// Simulink block type, e.g. `Gain`.
    pub block_type: String,
    /// Prefix for this block's Python names.
    pub var_base: String,
    /// What the block computes.
    pub kind: IrBlockKind,
    /// Input signals by port; `None` for an unconnected input (reads 0).
    pub inputs: Vec<Option<SignalId>>,
    /// Output signals by port.
    pub outputs: Vec<SignalId>,
    /// Resolved sample time.
    pub sample_time: SampleTime,
    /// Indices of this block's continuous states; `None` if it has none.
    pub cont_state: Option<std::ops::Range<usize>>,
    /// Indices of this block's pending recurrence state; `None` if it has none.
    pub disc_state: Option<std::ops::Range<usize>>,
    /// Last output exposed at this block's own sample hit, held at other times.
    /// Stored in the same simulation-local discrete vector, apart from recurrence.
    pub held_output: Option<std::ops::Range<usize>>,
    /// Index into `SimIr::discrete_rates` for discrete blocks; `None` otherwise.
    pub rate_index: Option<usize>,
    /// Width of the output signal (of input 1 for blocks without outputs), #162.
    pub width: usize,
}

/// Block semantics.
#[derive(Debug, Clone, PartialEq)]
pub enum IrBlockKind {
    /// Constant output.
    Constant {
        /// Output value.
        value: f64,
    },
    /// Constant with two or more elements (vector signals, #161).
    ConstantVector {
        /// Output elements.
        values: Vec<f64>,
    },
    /// Step from `before` to `after` at `time`.
    Step {
        /// Step time in seconds.
        time: f64,
        /// Output before the step time.
        before: f64,
        /// Output from the step time on.
        after: f64,
    },
    /// Scalar gain: `y = gain * u`.
    Gain {
        /// Gain factor.
        gain: f64,
    },
    /// Gain with two or more elements (vector gains, #161).
    GainVector {
        /// Per-element gain factors.
        gains: Vec<f64>,
    },
    /// Signal routing: one output built from all inputs (#161).
    Mux {
        /// Width of each input, in port order.
        widths: Vec<usize>,
    },
    /// Signal routing: one input split into several outputs (#161).
    Demux {
        /// Width of each output, in port order.
        widths: Vec<usize>,
    },
    /// Sum of the inputs with signs.
    Sum {
        /// Sign of each input: +1 or -1.
        signs: Vec<i8>,
    },
    /// Product or quotient of the inputs.
    Product {
        /// Operation of each input: `*` or `/`.
        ops: Vec<char>,
    },
    /// Absolute value.
    Abs,
    /// Trigonometric or hyperbolic function (#167).
    Trig {
        /// The function.
        op: TrigOp,
    },
    /// Sign of the input (#167).
    Signum,
    /// Math Function operator (#168).
    MathFn {
        /// The function.
        op: MathOp,
    },
    /// Sqrt block operator (#168).
    Sqrt {
        /// The function.
        op: SqrtOp,
    },
    /// Minimum or maximum of `inputs` signals (#169).
    MinMax {
        /// True for maximum, false for minimum.
        is_max: bool,
        /// Number of inputs.
        inputs: u32,
    },
    /// Dead Zone with `lower` and `upper` bounds (#169).
    DeadZone {
        /// Start of the dead zone.
        lower: f64,
        /// End of the dead zone.
        upper: f64,
    },
    /// Relay with hysteresis (#236). The on/off mode is block memory kept by the
    /// generated code, changed only at major time steps.
    Relay {
        /// The relay turns on when the input is at or above this value.
        on_switch: f64,
        /// The relay turns off when the input is at or below this value.
        off_switch: f64,
        /// Output while on.
        on_output: f64,
        /// Output while off.
        off_output: f64,
    },
    /// Relational operator (#170).
    Relational {
        /// The comparison.
        op: RelOp,
    },
    /// Logical operator on `inputs` signals (#170).
    Logic {
        /// The operator.
        op: LogicOp,
        /// Number of inputs.
        inputs: u32,
    },
    /// Adds a constant: `y = u + bias`.
    Bias {
        /// Added value.
        bias: f64,
    },
    /// Limits the input to `[lower, upper]`.
    Saturate {
        /// Upper limit.
        upper: f64,
        /// Lower limit.
        lower: f64,
    },
    /// criteria: 0 = u2 >= T, 1 = u2 > T, 2 = u2 != 0
    Switch {
        /// Pass criterion for input 1 (see the variant doc).
        criteria: u8,
        /// Threshold `T` compared with the control input.
        threshold: f64,
    },
    /// Scope sink, logged as one channel per input.
    Scope,
    /// Assertion sink: check its input at accepted scheduler sample times.
    Assertion {
        /// Whether the local assertion is enabled.
        enabled: bool,
        /// Stop with an error rather than warn and continue.
        stop_on_failure: bool,
    },
    /// Delay by `n` samples (#174); `n == 0` passes the input through.
    Delay {
        /// Number of samples of delay.
        n: usize,
        /// Initial output during the first `n` samples.
        x0: f64,
    },
    /// Discrete transfer function realised in controllable canonical form (#174).
    DiscreteTransferFcn {
        /// State matrix.
        a: Matrix,
        /// Input vector.
        b: Vec<f64>,
        /// Output vector.
        c: Vec<f64>,
        /// Direct feedthrough term.
        d: f64,
        /// Initial states.
        x0: Vec<f64>,
    },
    /// Static flat-vector Selector, normalized to zero-based indices.
    Selector {
        /// Selected elements in output order (duplicate indices allowed).
        indices: Vec<usize>,
        /// Optional configured input width; otherwise inherit the driver width.
        input_width: Option<usize>,
    },
    /// 1-D Lookup Table (#173).
    Lookup1D {
        /// Breakpoints, strictly increasing.
        bp: Vec<f64>,
        /// Table values, one per breakpoint.
        table: Vec<f64>,
        /// Interpolation between breakpoints.
        interp: Interp1,
        /// Extrapolation outside the breakpoints.
        extrap: Extrap1,
    },
    /// Display sink, logged as a channel (#172).
    Display,
    /// To Workspace sink, logged as a channel named `variable` (#172).
    ToWorkspace {
        /// Channel name.
        variable: String,
    },
    /// Data Type Conversion computed in double (#172).
    DataTypeConversion {
        /// The conversion.
        conv: DtcConv,
    },
    /// Consume an input signal without producing an output.
    Terminator,
    /// Root-level Outport, logged as a channel.
    Outport {
        /// Port number (1-based).
        port: u32,
    },
    /// Transport Delay (#237): the input `delay` seconds ago, interpolated in a
    /// history recorded at major time steps; `initial` before the delay has passed.
    TransportDelay {
        /// Delay in seconds, non-negative; 0 passes the input through.
        delay: f64,
        /// Output while `t - delay` is before the start time.
        initial: f64,
        /// Per-element initial output when it has two or more elements.
        initial_vec: Option<Vec<f64>>,
    },
    /// Continuous integrator: `dx/dt = u`, `y = x`.
    Integrator {
        /// Initial state.
        x0: f64,
        /// Per-element initial condition when it has two or more elements (#162).
        x0_vec: Option<Vec<f64>>,
    },
    /// Continuous transfer function in controllable canonical form.
    TransferFcn {
        /// State matrix.
        a: Matrix,
        /// Input vector.
        b: Vec<f64>,
        /// Output vector.
        c: Vec<f64>,
        /// Direct feedthrough term.
        d: f64,
    },
    /// Continuous state-space system with one input and one output.
    StateSpace {
        /// State matrix.
        a: Matrix,
        /// Input vector.
        b: Vec<f64>,
        /// Output vector.
        c: Vec<f64>,
        /// Direct feedthrough term.
        d: f64,
        /// Initial states.
        x0: Vec<f64>,
    },
    /// One-sample delay: `y[k] = u[k-1]`.
    UnitDelay {
        /// Initial output.
        x0: f64,
        /// Per-element initial condition when it has two or more elements (#162).
        x0_vec: Option<Vec<f64>>,
    },
    /// Sample the input at the sample time and hold it (#166).
    ZeroOrderHold,
    /// Forward Euler discrete integrator.
    DiscreteIntegrator {
        /// Gain applied to the input before integrating.
        gain: f64,
        /// Initial state.
        x0: f64,
        /// Per-element initial condition when it has two or more elements (#162).
        x0_vec: Option<Vec<f64>>,
    },
    /// Continuous parallel PID controller with a derivative filter.
    Pid {
        /// Proportional gain.
        p: f64,
        /// Integral gain.
        i: f64,
        /// Derivative gain.
        d: f64,
        /// Derivative filter coefficient (rad/s).
        n: f64,
    },
    /// Time-based sine: `amplitude * sin(frequency * t + phase) + bias`.
    SineWave {
        /// Peak amplitude.
        amplitude: f64,
        /// Offset added to the sine.
        bias: f64,
        /// Frequency in rad/s.
        frequency: f64,
        /// Phase in radians.
        phase: f64,
    },
    /// Outputs the simulation time.
    Clock,
    /// Time-based Pulse Generator (#171): `amplitude` for `width_percent` percent of each period.
    Pulse {
        /// Pulse height.
        amplitude: f64,
        /// Period in seconds.
        period: f64,
        /// Percent of the period that is high, strictly between 0 and 100.
        width_percent: f64,
        /// Phase delay in seconds before the first pulse.
        delay: f64,
    },
    /// From Workspace: finite scalar real-double samples, linear interpolation.
    FromWorkspace {
        /// Strictly increasing timestamps.
        times: Vec<f64>,
        /// Sample values.
        values: Vec<f64>,
        /// True to hold the last value; false to linearly extrapolate.
        hold_final: bool,
    },
    /// Continuous periodic scalar piecewise-linear source.
    RepeatingSequence {
        /// Vector of knot times within one period.
        times: Vec<f64>,
        /// Values at each knot, including the left limit at the end.
        values: Vec<f64>,
        /// Compiled absolute knot times (including zero and one following knot if needed).
        knots: Vec<(f64, String)>,
    },
    /// Ramp (#171): `x0` until `start`, then rising at `slope`.
    Ramp {
        /// Slope in units per second.
        slope: f64,
        /// Start time in seconds.
        start: f64,
        /// Output before the start time.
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
            // A positive delay reads only recorded history (#237).
            IrBlockKind::TransportDelay { delay, .. } => *delay == 0.0,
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
            | IrBlockKind::RepeatingSequence { .. }
            | IrBlockKind::Ramp { .. }
            | IrBlockKind::FromWorkspace { .. }
            | IrBlockKind::Assertion { .. } => false,
            IrBlockKind::Gain { .. }
            | IrBlockKind::GainVector { .. }
            | IrBlockKind::Mux { .. }
            | IrBlockKind::Demux { .. }
            | IrBlockKind::Selector { .. }
            | IrBlockKind::Sum { .. }
            | IrBlockKind::Product { .. }
            | IrBlockKind::Abs
            | IrBlockKind::Trig { .. }
            | IrBlockKind::Signum
            | IrBlockKind::MathFn { .. }
            | IrBlockKind::Sqrt { .. }
            | IrBlockKind::MinMax { .. }
            | IrBlockKind::DeadZone { .. }
            | IrBlockKind::Relay { .. }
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
            IrBlockKind::TransportDelay { initial_vec, .. } => {
                initial_vec.as_ref().map_or(1, Vec::len)
            }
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
    /// A discrete recurrence may advance at a hit while its output must hold
    /// the value calculated before that advance for the entire sample interval.
    pub fn has_held_output(&self) -> bool {
        match self {
            IrBlockKind::UnitDelay { .. } | IrBlockKind::DiscreteIntegrator { .. } => true,
            IrBlockKind::Delay { n, .. } => *n > 0,
            IrBlockKind::DiscreteTransferFcn { a, .. } => a.rows > 0,
            _ => false,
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

    /// True for a stateless block whose output is sampled at its own explicit
    /// discrete hits and held between them (#330). Inherited discrete outputs
    /// stay constant through their already-held discrete inputs; stateful and
    /// Zero-Order Hold paths keep their own storage.
    pub fn stateless_output_hold(&self) -> bool {
        match self {
            IrBlockKind::Constant { .. }
            | IrBlockKind::ConstantVector { .. }
            | IrBlockKind::Step { .. }
            | IrBlockKind::Gain { .. }
            | IrBlockKind::GainVector { .. }
            | IrBlockKind::Sum { .. }
            | IrBlockKind::Product { .. }
            | IrBlockKind::Abs
            | IrBlockKind::Signum
            | IrBlockKind::MathFn { .. }
            | IrBlockKind::Sqrt { .. }
            | IrBlockKind::MinMax { .. }
            | IrBlockKind::DeadZone { .. }
            | IrBlockKind::Relay { .. }
            | IrBlockKind::Relational { .. }
            | IrBlockKind::Logic { .. }
            | IrBlockKind::Trig { .. }
            | IrBlockKind::Lookup1D { .. }
            | IrBlockKind::DataTypeConversion { .. } => true,
            IrBlockKind::Delay { n, .. } => *n == 0,
            IrBlockKind::DiscreteTransferFcn { a, .. } => a.rows == 0,
            _ => false,
        }
    }
}

/// Trigonometric function operators (#167).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrigOp {
    /// `sin(u)`.
    Sin,
    /// `cos(u)`.
    Cos,
    /// `tan(u)`.
    Tan,
    /// `asin(u)`.
    Asin,
    /// `acos(u)`.
    Acos,
    /// `atan(u)`.
    Atan,
    /// `atan2(u1, u2)` (two inputs).
    Atan2,
    /// `sinh(u)`.
    Sinh,
    /// `cosh(u)`.
    Cosh,
    /// `tanh(u)`.
    Tanh,
    /// `asinh(u)`.
    Asinh,
    /// `acosh(u)`.
    Acosh,
    /// `atanh(u)`.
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
    /// `e^u`.
    Exp,
    /// Natural logarithm.
    Log,
    /// `10^u`.
    TenToU,
    /// Base-10 logarithm.
    Log10,
    /// `|u|^2`.
    MagnitudeSquared,
    /// `u^2`.
    Square,
    /// Square root.
    Sqrt,
    /// `u1^u2` (two inputs).
    Pow,
    /// Complex conjugate (identity for real signals).
    Conj,
    /// `1/u`.
    Reciprocal,
    /// `sqrt(u1^2 + u2^2)` (two inputs).
    Hypot,
    /// Remainder with the sign of `u1` (two inputs).
    Rem,
    /// Modulus with the sign of `u2` (two inputs).
    Mod,
    /// Transpose (identity for scalars).
    Transpose,
    /// Conjugate transpose (identity for real scalars).
    Hermitian,
}

/// Sqrt block operators (#168).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SqrtOp {
    /// `sqrt(u)`.
    Sqrt,
    /// `sign(u) * sqrt(|u|)`.
    SignedSqrt,
    /// `1 / sqrt(u)`.
    RSqrt,
}

/// Relational operators (#170).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelOp {
    /// `u1 == u2`.
    Eq,
    /// `u1 != u2`.
    Ne,
    /// `u1 < u2`.
    Lt,
    /// `u1 <= u2`.
    Le,
    /// `u1 >= u2`.
    Ge,
    /// `u1 > u2`.
    Gt,
    /// 1 when the single input is infinite.
    IsInf,
    /// 1 when the single input is NaN.
    IsNaN,
    /// 1 when the single input is finite.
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
    /// All inputs nonzero.
    And,
    /// Any input nonzero.
    Or,
    /// Not all inputs nonzero.
    Nand,
    /// No input nonzero.
    Nor,
    /// An odd number of inputs nonzero.
    Xor,
    /// An even number of inputs nonzero.
    Nxor,
    /// The single input is zero.
    Not,
}

/// Interpolation of a 1-D Lookup Table (#173).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interp1 {
    /// Linear interpolation.
    Linear,
    /// Value of the breakpoint at or below the input.
    Flat,
    /// Value of the nearest breakpoint.
    Nearest,
    /// Value of the breakpoint at or above the input.
    Above,
}

/// Extrapolation of a 1-D Lookup Table (#173).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extrap1 {
    /// Continue the end segments linearly.
    Linear,
    /// Hold the end values.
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
        /// Number of bits: 8, 16 or 32.
        bits: u32,
        /// True for intN, false for uintN.
        signed: bool,
        /// Rounding mode.
        round: DtcRound,
        /// True to saturate on overflow, false to wrap.
        saturate: bool,
    },
}

/// Integer rounding mode of a Data Type Conversion (#172).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DtcRound {
    /// Toward zero (also used for Simplest).
    Zero,
    /// Toward negative infinity.
    Floor,
    /// Toward positive infinity.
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
    /// Channel name in the results.
    pub name: String,
    /// SID of the logging block.
    pub block_sid: BlockId,
    /// Input port of the logging block (1-based).
    pub port: u32,
    /// Logged signal; `None` for an unconnected input (logs 0).
    pub signal: Option<SignalId>,
    /// 1-based element of a vector signal, `None` for a scalar (#164).
    pub element: Option<u32>,
}
