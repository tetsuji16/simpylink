//! Block library: specs, parameters, port counts and default names.
use crate::expr::{parse_value, parse_value_in, Value};
use crate::geom::{Point, Rect};
use crate::ids::BlockId;
use crate::model::{Block, Orientation, System};
use crate::workspace::Workspace;
use std::collections::{BTreeMap, BTreeSet};

/// How a parameter string is validated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    /// A numeric expression.
    Expr {
        /// Expected shape of the value.
        shape: Shape,
    },
    /// A sample time: `-1`, `0`, `inf`, `Ts` or `[Ts offset]`.
    SampleTime,
    /// Sum signs such as `+-` or `|+-`.
    SumSigns,
    /// Product operators such as `*/`, or a number of inputs.
    ProductOps,
    /// One of the listed strings.
    Enum(&'static [&'static str]),
    /// An integer of at least 1.
    PositiveInt,
    /// An arbitrary text value.
    Text,
}

/// Expected value shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// A single number.
    Scalar,
    /// A scalar or a vector.
    Vector,
    /// A scalar, vector or matrix.
    Matrix,
}

/// One parameter definition.
#[derive(Debug, Clone, Copy)]
pub struct ParamSpec {
    /// Simulink parameter name, e.g. `Gain`.
    pub name: &'static str,
    /// Label shown in the parameter dialog.
    pub label: &'static str,
    /// Value given to new blocks.
    pub default: &'static str,
    /// How the value is validated.
    pub kind: ParamKind,
}

/// Number of input and output ports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortCounts {
    /// Number of input ports.
    pub inputs: u32,
    /// Number of output ports.
    pub outputs: u32,
}

/// Reserved input-port count parameter for opaque imported blocks.
pub const OPAQUE_INPUTS: &str = "__opaque_inputs";
/// Reserved output-port count parameter for opaque imported blocks.
pub const OPAQUE_OUTPUTS: &str = "__opaque_outputs";

/// Port count function.
pub type PortsFn = fn(&BTreeMap<String, String>) -> Result<PortCounts, String>;

/// One block type.
pub struct BlockSpec {
    /// Simulink BlockType, e.g. `Gain`.
    pub block_type: &'static str,
    /// Name shown in the Library Browser.
    pub display_name: &'static str,
    /// Library Browser group, e.g. `Math Operations`.
    pub library: &'static str,
    /// Width and height of a new block in model units.
    pub default_size: (f64, f64),
    /// Parameters, in dialog order.
    pub params: &'static [ParamSpec],
    /// Computes the port counts from the parameters.
    pub ports: PortsFn,
    /// Base of new block names (`Gain`, `Gain1`, …).
    pub base_name: &'static str,
    /// One-line description for the Library Browser.
    pub description: &'static str,
}

/// Library headings in display order.
pub const LIBRARIES: [&str; 12] = [
    "Sources",
    "Sinks",
    "Math Operations",
    "Continuous",
    "Discrete",
    "Discontinuities",
    "Logic and Bit Operations",
    "Ports & Subsystems",
    "Signal Routing",
    "Signal Attributes",
    "Lookup Tables",
    "Model Verification",
];

const fn p(
    name: &'static str,
    label: &'static str,
    default: &'static str,
    kind: ParamKind,
) -> ParamSpec {
    ParamSpec {
        name,
        label,
        default,
        kind,
    }
}
const SCALAR: ParamKind = ParamKind::Expr {
    shape: Shape::Scalar,
};
const VECTOR: ParamKind = ParamKind::Expr {
    shape: Shape::Vector,
};
const MATRIX: ParamKind = ParamKind::Expr {
    shape: Shape::Matrix,
};
const ST: ParamKind = ParamKind::SampleTime;

fn ports_0_1(_: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    Ok(PortCounts {
        inputs: 0,
        outputs: 1,
    })
}
fn ports_1_1(_: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    Ok(PortCounts {
        inputs: 1,
        outputs: 1,
    })
}
fn ports_1_0(_: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    Ok(PortCounts {
        inputs: 1,
        outputs: 0,
    })
}
fn ports_0_0(_: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    Ok(PortCounts {
        inputs: 0,
        outputs: 0,
    })
}
fn ports_3_1(_: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    Ok(PortCounts {
        inputs: 3,
        outputs: 1,
    })
}

/// Signs of a Sum block's Inputs parameter (+1 / -1 per input port).
pub fn sum_signs(inputs: &str) -> Result<Vec<i8>, String> {
    let s = inputs.trim();
    let bad = || "Inputs must be like '++', '+-', '|+-' or a number of inputs".to_string();
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) {
        let n: usize = s.parse().map_err(|_| bad())?;
        if n == 0 || n > 64 {
            return Err(bad());
        }
        return Ok(vec![1; n]);
    }
    let mut v = vec![];
    for c in s.chars() {
        match c {
            '+' => v.push(1),
            '-' => v.push(-1),
            '|' => {}
            _ => return Err(bad()),
        }
    }
    if v.is_empty() {
        return Err(bad());
    }
    Ok(v)
}

/// Operations of a Product block's Inputs parameter ('*' multiply / '/' divide).
pub fn product_ops(inputs: &str) -> Result<Vec<char>, String> {
    let s = inputs.trim();
    let bad = || "Number of inputs must be like '**', '*/' or a number".to_string();
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) {
        let n: usize = s.parse().map_err(|_| bad())?;
        if n == 0 || n > 64 {
            return Err(bad());
        }
        return Ok(vec!['*'; n]);
    }
    let v: Vec<char> = s.chars().collect();
    if v.is_empty() || v.iter().any(|c| *c != '*' && *c != '/') {
        return Err(bad());
    }
    Ok(v)
}

fn sum_ports(p: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    let s = p.get("Inputs").map(String::as_str).unwrap_or("|++");
    Ok(PortCounts {
        inputs: sum_signs(s)?.len() as u32,
        outputs: 1,
    })
}
fn product_ports(p: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    let s = p.get("Inputs").map(String::as_str).unwrap_or("2");
    Ok(PortCounts {
        inputs: product_ops(s)?.len() as u32,
        outputs: 1,
    })
}
fn math_ports(p: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    let op = p.get("Operator").map(String::as_str).unwrap_or("exp");
    Ok(PortCounts {
        inputs: if matches!(op, "pow" | "hypot" | "rem" | "mod") {
            2
        } else {
            1
        },
        outputs: 1,
    })
}

fn trig_ports(p: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    let op = p.get("Operator").map(String::as_str).unwrap_or("sin");
    Ok(PortCounts {
        inputs: if op == "atan2" { 2 } else { 1 },
        outputs: 1,
    })
}

/// Largest number of ports a variable-port block (Mux, Demux, MinMax, Scope) may have.
///
/// Validation, drawing and code generation loop over every port, so an unbounded
/// count (`Inputs = 4000000000`) would hang the application.
pub const MAX_PORTS: u32 = 256;

/// Parses a port-count parameter: an integer in `1..=MAX_PORTS`, or `default` when absent.
fn port_count(raw: Option<&String>, default: u32) -> Result<u32, String> {
    let Some(s) = raw else { return Ok(default) };
    let n = s
        .trim()
        .parse::<u32>()
        .map_err(|_| "must be a positive integer".to_string())?;
    if n == 0 {
        return Err("must be a positive integer".into());
    }
    if n > MAX_PORTS {
        return Err(format!("must be at most {MAX_PORTS}"));
    }
    Ok(n)
}

fn mux_ports(p: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    let n = port_count(p.get("Inputs"), 2)?;
    Ok(PortCounts {
        inputs: n,
        outputs: 1,
    })
}

/// `Inputs` of MinMax; the default is 1, not 2 (#169).
fn minmax_ports(p: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    let n = port_count(p.get("Inputs"), 1)?;
    Ok(PortCounts {
        inputs: n,
        outputs: 1,
    })
}

/// Inputs of Relational Operator: the type checks take one input (#170).
fn relational_ports(p: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    let op = p.get("Operator").map(String::as_str).unwrap_or(">=");
    Ok(PortCounts {
        inputs: if matches!(op, "isInf" | "isNaN" | "isFinite") {
            1
        } else {
            2
        },
        outputs: 1,
    })
}

/// Inputs of Logical Operator: NOT takes one, everything else `Inputs` (#170).
fn logic_ports(p: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    let op = p.get("Operator").map(String::as_str).unwrap_or("AND");
    if op == "NOT" {
        return Ok(PortCounts {
            inputs: 1,
            outputs: 1,
        });
    }
    let n = port_count(p.get("Inputs"), 2)?;
    Ok(PortCounts {
        inputs: n,
        outputs: 1,
    })
}

/// Output widths of a Demux: a scalar `Outputs` gives that many equal parts.
pub fn demux_widths(outputs: &str) -> Result<Vec<usize>, String> {
    let bad = || {
        "parameter Outputs must be a positive integer or a vector of positive integers".to_string()
    };
    let v = parse_value(outputs).map_err(|_| bad())?;
    let widths: Vec<usize> = match (v.as_scalar(), v.as_vector()) {
        (Some(p), _) => {
            if p < 1.0 || p.fract() != 0.0 {
                return Err(bad());
            }
            vec![p as usize]
        }
        (None, Some(items)) => items
            .iter()
            .map(|x| {
                if *x < 1.0 || x.fract() != 0.0 {
                    Err(bad())
                } else {
                    Ok(*x as usize)
                }
            })
            .collect::<Result<Vec<usize>, String>>()?,
        _ => return Err(bad()),
    };
    if widths.is_empty() {
        return Err(bad());
    }
    Ok(widths)
}

fn demux_ports(p: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    let raw = p.get("Outputs").map(String::as_str).unwrap_or("2");
    let widths = demux_widths(raw)?;
    // A scalar `Outputs` is the number of equal outputs; a vector lists each width.
    let outputs = match parse_value(raw) {
        Ok(v) => match v.as_scalar() {
            Some(n) => n,
            None => widths.len() as f64,
        },
        Err(_) => return Err("parameter Outputs must be a positive integer or a vector".into()),
    };
    if outputs > f64::from(MAX_PORTS) {
        return Err(format!("parameter Outputs must be at most {MAX_PORTS}"));
    }
    let outputs = outputs as u32;
    Ok(PortCounts { inputs: 1, outputs })
}

fn scope_ports(p: &BTreeMap<String, String>) -> Result<PortCounts, String> {
    let n = port_count(p.get("NumInputPorts"), 1)?;
    Ok(PortCounts {
        inputs: n,
        outputs: 0,
    })
}

static REGISTRY: &[BlockSpec] = &[
    BlockSpec {
        block_type: "Constant",
        display_name: "Constant",
        library: "Sources",
        default_size: (30.0, 30.0),
        params: &[
            p("Value", "Constant value", "1", MATRIX),
            p("SampleTime", "Sample time", "inf", ST),
        ],
        ports: ports_0_1,
        base_name: "Constant",
        description: "Output a constant value",
    },
    BlockSpec {
        block_type: "Step",
        display_name: "Step",
        library: "Sources",
        default_size: (30.0, 30.0),
        params: &[
            p("Time", "Step time", "1", SCALAR),
            p("Before", "Initial value", "0", SCALAR),
            p("After", "Final value", "1", SCALAR),
            p("SampleTime", "Sample time", "0", ST),
        ],
        ports: ports_0_1,
        base_name: "Step",
        description: "Step from initial to final value at step time",
    },
    BlockSpec {
        block_type: "Gain",
        display_name: "Gain",
        library: "Math Operations",
        default_size: (30.0, 30.0),
        params: &[
            p("Gain", "Gain", "1", MATRIX),
            p("SampleTime", "Sample time (-1 for inherited)", "-1", ST),
        ],
        ports: ports_1_1,
        base_name: "Gain",
        description: "Multiply the input by a constant",
    },
    BlockSpec {
        block_type: "Sum",
        display_name: "Sum",
        library: "Math Operations",
        default_size: (20.0, 20.0),
        params: &[
            p("Inputs", "List of signs", "|++", ParamKind::SumSigns),
            p(
                "IconShape",
                "Icon shape",
                "round",
                ParamKind::Enum(&["round", "rectangular"]),
            ),
            p("SampleTime", "Sample time (-1 for inherited)", "-1", ST),
        ],
        ports: sum_ports,
        base_name: "Sum",
        description: "Add or subtract inputs",
    },
    BlockSpec {
        block_type: "Scope",
        display_name: "Scope",
        library: "Sinks",
        default_size: (30.0, 32.0),
        params: &[p(
            "NumInputPorts",
            "Number of input ports",
            "1",
            ParamKind::PositiveInt,
        )],
        ports: scope_ports,
        base_name: "Scope",
        description: "Display signals",
    },
    BlockSpec {
        block_type: "Inport",
        display_name: "In1",
        library: "Ports & Subsystems",
        default_size: (30.0, 14.0),
        params: &[p("Port", "Port number", "1", ParamKind::PositiveInt)],
        ports: ports_0_1,
        base_name: "In",
        description: "Input port",
    },
    BlockSpec {
        block_type: "Outport",
        display_name: "Out1",
        library: "Ports & Subsystems",
        default_size: (30.0, 14.0),
        params: &[p("Port", "Port number", "1", ParamKind::PositiveInt)],
        ports: ports_1_0,
        base_name: "Out",
        description: "Output port (logged at the root level)",
    },
    BlockSpec {
        block_type: "SubSystem",
        display_name: "Subsystem",
        library: "Ports & Subsystems",
        default_size: (60.0, 40.0),
        params: &[p(
            "TreatAsAtomicUnit",
            "Treat as atomic unit",
            "off",
            ParamKind::Enum(&["on", "off"]),
        )],
        ports: ports_0_0,
        base_name: "Subsystem",
        description: "Virtual subsystem (ports follow its In/Out blocks)",
    },
    BlockSpec {
        block_type: "Integrator",
        display_name: "Integrator",
        library: "Continuous",
        default_size: (30.0, 32.0),
        params: &[p("InitialCondition", "Initial condition", "0", VECTOR)],
        ports: ports_1_1,
        base_name: "Integrator",
        description: "Continuous-time integration",
    },
    BlockSpec {
        block_type: "TransportDelay",
        display_name: "Transport Delay",
        library: "Continuous",
        default_size: (40.0, 32.0),
        params: &[
            p("DelayTime", "Time delay", "1", SCALAR),
            p("InitialOutput", "Initial output", "0", VECTOR),
        ],
        ports: ports_1_1,
        base_name: "Transport Delay",
        description: "Delay the input by a given time",
    },
    BlockSpec {
        block_type: "TransferFcn",
        display_name: "Transfer Fcn",
        library: "Continuous",
        default_size: (50.0, 40.0),
        params: &[
            p("Numerator", "Numerator coefficients", "[1]", VECTOR),
            p("Denominator", "Denominator coefficients", "[1 1]", VECTOR),
        ],
        ports: ports_1_1,
        base_name: "Transfer Fcn",
        description: "Transfer function num(s)/den(s)",
    },
    BlockSpec {
        block_type: "StateSpace",
        display_name: "State-Space",
        library: "Continuous",
        default_size: (50.0, 40.0),
        params: &[
            p("A", "A", "1", MATRIX),
            p("B", "B", "1", MATRIX),
            p("C", "C", "1", MATRIX),
            p("D", "D", "1", MATRIX),
            p("InitialCondition", "Initial conditions", "0", MATRIX),
        ],
        ports: ports_1_1,
        base_name: "State-Space",
        description: "dx/dt = Ax + Bu, y = Cx + Du",
    },
    BlockSpec {
        block_type: "UnitDelay",
        display_name: "Unit Delay",
        library: "Discrete",
        default_size: (30.0, 30.0),
        params: &[
            p("InitialCondition", "Initial condition", "0", VECTOR),
            p("SampleTime", "Sample time (-1 for inherited)", "-1", ST),
        ],
        ports: ports_1_1,
        base_name: "Unit Delay",
        description: "Delay the input by one sample",
    },
    BlockSpec {
        block_type: "Sin",
        display_name: "Sine Wave",
        library: "Sources",
        default_size: (30.0, 30.0),
        params: &[
            p(
                "SineType",
                "Sine type",
                "Time based",
                ParamKind::Enum(&["Time based", "Sample based"]),
            ),
            p("Amplitude", "Amplitude", "1", SCALAR),
            p("Bias", "Bias", "0", SCALAR),
            p("Frequency", "Frequency (rad/sec)", "1", SCALAR),
            p("Phase", "Phase (rad)", "0", SCALAR),
            p("SampleTime", "Sample time", "0", ST),
        ],
        ports: ports_0_1,
        base_name: "Sine Wave",
        description: "Amplitude*sin(Frequency*t+Phase)+Bias",
    },
    BlockSpec {
        block_type: "Clock",
        display_name: "Clock",
        library: "Sources",
        default_size: (30.0, 30.0),
        params: &[],
        ports: ports_0_1,
        base_name: "Clock",
        description: "Output the simulation time",
    },
    BlockSpec {
        block_type: "DiscretePulseGenerator",
        display_name: "Pulse Generator",
        library: "Sources",
        default_size: (30.0, 30.0),
        params: &[
            p(
                "PulseType",
                "Pulse type",
                "Time based",
                ParamKind::Enum(&["Time based", "Sample based"]),
            ),
            p(
                "TimeSource",
                "Time (t)",
                "Use simulation time",
                ParamKind::Enum(&["Use simulation time", "Use external signal"]),
            ),
            p("Amplitude", "Amplitude", "1", SCALAR),
            p("Period", "Period (secs)", "10", SCALAR),
            p("PulseWidth", "Pulse width (% of period)", "5", SCALAR),
            p("PhaseDelay", "Phase delay (secs)", "0", SCALAR),
            p("SampleTime", "Sample time (sample based only)", "1", ST),
        ],
        ports: ports_0_1,
        base_name: "Pulse Generator",
        description: "Rectangular pulses at regular intervals",
    },
    BlockSpec {
        block_type: "Ramp",
        display_name: "Ramp",
        library: "Sources",
        default_size: (30.0, 30.0),
        params: &[
            p("slope", "Slope", "1", SCALAR),
            p("start", "Start time", "0", SCALAR),
            p("InitialOutput", "Initial output", "0", SCALAR),
        ],
        ports: ports_0_1,
        base_name: "Ramp",
        description: "Signal that rises at a constant slope from the start time",
    },
    BlockSpec {
        block_type: "FromWorkspace",
        display_name: "From Workspace",
        library: "Sources",
        default_size: (60.0, 30.0),
        params: &[
            p("VariableName", "Data (finite [time value] matrix)", "simin", MATRIX),
            p("SampleTime", "Sample time (continuous 0 only)", "0", ST),
            p("Interpolate", "Interpolate data (on only)", "on", ParamKind::Enum(&["on", "off"])),
            p("OutputAfterFinalValue", "Output after final value", "Extrapolation", ParamKind::Enum(&["Extrapolation", "Holding final value", "Setting to zero", "Cyclic repetition"])),
            p("OutDataTypeStr", "Output data type (double only)", "Inherit: auto", ParamKind::Text),
            p("ZeroCross", "Zero-crossing detection", "on", ParamKind::Enum(&["on", "off"])),
        ],
        ports: ports_0_1,
        base_name: "From Workspace",
        description: "Read a finite scalar signal table from the model workspace",
    },
    BlockSpec {
        block_type: "RepeatingSequence",
        display_name: "Repeating Sequence",
        library: "Sources",
        default_size: (30.0, 30.0),
        params: &[
            p("rep_seq_t", "Time values", "[0 2]", VECTOR),
            p("rep_seq_y", "Output values", "[0 2]", VECTOR),
        ],
        ports: ports_0_1,
        base_name: "Repeating Sequence",
        description: "Periodic scalar piecewise linear signal",
    },
    BlockSpec {
        block_type: "DiscreteIntegrator",
        display_name: "Discrete-Time Integrator",
        library: "Discrete",
        default_size: (35.0, 30.0),
        params: &[
            p(
                "IntegratorMethod",
                "Integrator method",
                "Integration: Forward Euler",
                ParamKind::Enum(&[
                    "Integration: Forward Euler",
                    "Integration: Backward Euler",
                    "Integration: Trapezoidal",
                ]),
            ),
            p("gainval", "Gain value", "1.0", SCALAR),
            p("InitialCondition", "Initial condition", "0", VECTOR),
            p("SampleTime", "Sample time (-1 for inherited)", "1", ST),
        ],
        ports: ports_1_1,
        base_name: "Discrete-Time Integrator",
        description: "Discrete-time integration",
    },
    BlockSpec {
        block_type: "PIDController",
        display_name: "PID Controller",
        library: "Continuous",
        default_size: (50.0, 40.0),
        params: &[
            p(
                "Controller",
                "Controller",
                "PID",
                ParamKind::Enum(&["PID", "PI", "PD", "P", "I"]),
            ),
            p(
                "Form",
                "Form",
                "Parallel",
                ParamKind::Enum(&["Parallel", "Ideal"]),
            ),
            p(
                "TimeDomain",
                "Time domain",
                "Continuous-time",
                ParamKind::Enum(&["Continuous-time", "Discrete-time"]),
            ),
            p("P", "Proportional (P)", "1", SCALAR),
            p("I", "Integral (I)", "1", SCALAR),
            p("D", "Derivative (D)", "0", SCALAR),
            p("N", "Filter coefficient (N)", "100", SCALAR),
        ],
        ports: ports_1_1,
        base_name: "PID Controller",
        description: "Continuous PID controller (parallel form)",
    },
    BlockSpec {
        block_type: "Product",
        display_name: "Product",
        library: "Math Operations",
        default_size: (30.0, 30.0),
        params: &[
            p("Inputs", "Number of inputs", "2", ParamKind::ProductOps),
            p("SampleTime", "Sample time (-1 for inherited)", "-1", ST),
        ],
        ports: product_ports,
        base_name: "Product",
        description: "Multiply or divide inputs",
    },
    BlockSpec {
        block_type: "Abs",
        display_name: "Abs",
        library: "Math Operations",
        default_size: (30.0, 30.0),
        params: &[p("SampleTime", "Sample time (-1 for inherited)", "-1", ST)],
        ports: ports_1_1,
        base_name: "Abs",
        description: "Absolute value",
    },
    BlockSpec {
        block_type: "Bias",
        display_name: "Bias",
        library: "Math Operations",
        default_size: (30.0, 30.0),
        params: &[p("Bias", "Bias", "0", SCALAR)],
        ports: ports_1_1,
        base_name: "Bias",
        description: "Add a bias to the input",
    },
    BlockSpec {
        block_type: "Saturate",
        display_name: "Saturation",
        library: "Math Operations",
        default_size: (30.0, 30.0),
        params: &[
            p("UpperLimit", "Upper limit", "0.5", SCALAR),
            p("LowerLimit", "Lower limit", "-0.5", SCALAR),
        ],
        ports: ports_1_1,
        base_name: "Saturation",
        description: "Limit the input (no zero-crossing detection)",
    },
    BlockSpec {
        block_type: "Switch",
        display_name: "Switch",
        library: "Math Operations",
        default_size: (30.0, 40.0),
        params: &[
            p(
                "Criteria",
                "Criteria for passing first input",
                "u2 >= Threshold",
                ParamKind::Enum(&["u2 >= Threshold", "u2 > Threshold", "u2 ~= 0"]),
            ),
            p("Threshold", "Threshold", "0", SCALAR),
        ],
        ports: ports_3_1,
        base_name: "Switch",
        description: "Pass input 1 or input 3 depending on input 2 (no zero-crossing detection)",
    },
    BlockSpec {
        block_type: "Ground",
        display_name: "Ground",
        library: "Sources",
        default_size: (20.0, 20.0),
        params: &[],
        ports: ports_0_1,
        base_name: "Ground",
        description: "Output a constant zero",
    },
    BlockSpec {
        block_type: "Terminator",
        display_name: "Terminator",
        library: "Sinks",
        default_size: (20.0, 20.0),
        params: &[],
        ports: ports_1_0,
        base_name: "Terminator",
        description: "Terminate an unused signal",
    },
    BlockSpec {
        block_type: "Assertion",
        display_name: "Assertion",
        library: "Model Verification",
        default_size: (35.0, 30.0),
        params: &[
            p("enabled", "Enable assertion", "on", ParamKind::Enum(&["on", "off"])),
            p("stopWhenAssertionFail", "Stop simulation when assertion fails", "on", ParamKind::Enum(&["on", "off"])),
            p("AssertionFailFcn", "MATLAB callback (unsupported)", "", ParamKind::Text),
            p("SampleTime", "Sample time", "-1", ParamKind::SampleTime),
        ],
        ports: ports_1_0,
        base_name: "Assertion",
        description: "Check for zero at scheduled sample times",
    },
    BlockSpec {
        block_type: "ZeroOrderHold",
        display_name: "Zero-Order Hold",
        library: "Discrete",
        default_size: (35.0, 34.0),
        params: &[p("SampleTime", "Sample time (-1 for inherited)", "-1", ST)],
        ports: ports_1_1,
        base_name: "Zero-Order Hold",
        description: "Sample the input at the sample time and hold it",
    },
    BlockSpec {
        block_type: "Trigonometry",
        display_name: "Trigonometric Function",
        library: "Math Operations",
        default_size: (30.0, 30.0),
        params: &[
            p(
                "Operator",
                "Function",
                "sin",
                ParamKind::Enum(&[
                    "sin",
                    "cos",
                    "tan",
                    "asin",
                    "acos",
                    "atan",
                    "atan2",
                    "sinh",
                    "cosh",
                    "tanh",
                    "asinh",
                    "acosh",
                    "atanh",
                    "sincos",
                    "cos + jsin",
                ]),
            ),
            p(
                "ApproximationMethod",
                "Approximation method",
                "None",
                ParamKind::Enum(&["None", "CORDIC"]),
            ),
        ],
        ports: trig_ports,
        base_name: "Trigonometric Function",
        description: "Trigonometric and hyperbolic functions",
    },
    BlockSpec {
        block_type: "Signum",
        display_name: "Sign",
        library: "Math Operations",
        default_size: (30.0, 30.0),
        params: &[],
        ports: ports_1_1,
        base_name: "Sign",
        description: "Sign of the input (-1, 0 or 1)",
    },
    BlockSpec {
        block_type: "Math",
        display_name: "Math Function",
        library: "Math Operations",
        default_size: (30.0, 30.0),
        params: &[p(
            "Operator",
            "Function",
            "exp",
            ParamKind::Enum(&[
                "exp",
                "log",
                "10^u",
                "log10",
                "magnitude^2",
                "square",
                "sqrt",
                "pow",
                "conj",
                "reciprocal",
                "hypot",
                "rem",
                "mod",
                "transpose",
                "hermitian",
            ]),
        )],
        ports: math_ports,
        base_name: "Math Function",
        description: "Mathematical functions",
    },
    BlockSpec {
        block_type: "Sqrt",
        display_name: "Sqrt",
        library: "Math Operations",
        default_size: (30.0, 30.0),
        params: &[p(
            "Operator",
            "Function",
            "sqrt",
            ParamKind::Enum(&["sqrt", "signedSqrt", "rSqrt"]),
        )],
        ports: ports_1_1,
        base_name: "Sqrt",
        description: "Square root (also signed and reciprocal)",
    },
    BlockSpec {
        block_type: "MinMax",
        display_name: "MinMax",
        library: "Math Operations",
        default_size: (30.0, 40.0),
        params: &[
            p(
                "Function",
                "Function",
                "min",
                ParamKind::Enum(&["min", "max"]),
            ),
            p(
                "Inputs",
                "Number of input ports",
                "1",
                ParamKind::PositiveInt,
            ),
        ],
        ports: minmax_ports,
        base_name: "MinMax",
        description: "Minimum or maximum of the inputs",
    },
    BlockSpec {
        block_type: "DeadZone",
        display_name: "Dead Zone",
        library: "Discontinuities",
        default_size: (30.0, 30.0),
        params: &[
            p("LowerValue", "Start of dead zone", "-0.5", SCALAR),
            p("UpperValue", "End of dead zone", "0.5", SCALAR),
        ],
        ports: ports_1_1,
        base_name: "Dead Zone",
        description: "Zero output inside the dead zone (no zero-crossing detection)",
    },
    BlockSpec {
        block_type: "Relay",
        display_name: "Relay",
        library: "Discontinuities",
        default_size: (30.0, 30.0),
        params: &[
            p("OnSwitchValue", "Switch on point", "eps", SCALAR),
            p("OffSwitchValue", "Switch off point", "eps", SCALAR),
            p("OnOutputValue", "Output when on", "1", SCALAR),
            p("OffOutputValue", "Output when off", "0", SCALAR),
        ],
        ports: ports_1_1,
        base_name: "Relay",
        description: "Switch between two values with hysteresis (no zero-crossing detection)",
    },
    BlockSpec {
        block_type: "RelationalOperator",
        display_name: "Relational Operator",
        library: "Logic and Bit Operations",
        default_size: (30.0, 32.0),
        params: &[p(
            "Operator",
            "Relational operator",
            ">=",
            ParamKind::Enum(&[
                "==", "~=", "<", "<=", ">=", ">", "isInf", "isNaN", "isFinite",
            ]),
        )],
        ports: relational_ports,
        base_name: "Relational Operator",
        description: "Compare two signals; the output is 1.0 or 0.0",
    },
    BlockSpec {
        block_type: "Logic",
        display_name: "Logical Operator",
        library: "Logic and Bit Operations",
        default_size: (30.0, 31.0),
        params: &[
            p(
                "Operator",
                "Operator",
                "AND",
                ParamKind::Enum(&["AND", "OR", "NAND", "NOR", "XOR", "NXOR", "NOT"]),
            ),
            p(
                "Inputs",
                "Number of input ports",
                "2",
                ParamKind::PositiveInt,
            ),
        ],
        ports: logic_ports,
        base_name: "Logical Operator",
        description: "Logical operation on the inputs; the output is 1.0 or 0.0",
    },
    BlockSpec {
        block_type: "Selector",
        display_name: "Selector",
        library: "Signal Routing",
        default_size: (40.0, 40.0),
        params: &[
            p("NumberOfDimensions", "Input dimensions (1 only)", "1", SCALAR),
            p("IndexMode", "Index mode", "One-based", ParamKind::Enum(&["One-based", "Zero-based"])),
            p("IndexOptions", "Index method (static dialog only)", "Index vector (dialog)", ParamKind::Text),
            p("Indices", "Index vector", "[1 3]", VECTOR),
            p("InputPortWidth", "Input width (-1 inherited)", "3", SCALAR),
            p("OutputSizes", "Output size (inactive in dialog vector mode)", "1", SCALAR),
            p("SampleTime", "Sample time (inherited only)", "-1", ST),
        ],
        ports: ports_1_1,
        base_name: "Selector",
        description: "Select fixed vector elements in the specified order",
    },
    BlockSpec {
        block_type: "Mux",
        display_name: "Mux",
        library: "Signal Routing",
        default_size: (5.0, 40.0),
        params: &[p("Inputs", "Number of inputs", "2", ParamKind::PositiveInt)],
        ports: mux_ports,
        base_name: "Mux",
        description: "Combine inputs into one vector",
    },
    BlockSpec {
        block_type: "Demux",
        display_name: "Demux",
        library: "Signal Routing",
        default_size: (5.0, 40.0),
        params: &[p("Outputs", "Number of outputs", "2", VECTOR)],
        ports: demux_ports,
        base_name: "Demux",
        description: "Split a vector into several outputs",
    },
    BlockSpec {
        block_type: "Goto",
        display_name: "Goto",
        library: "Signal Routing",
        default_size: (40.0, 20.0),
        params: &[
            p("GotoTag", "Tag", "A", ParamKind::Text),
            p(
                "TagVisibility",
                "Tag visibility",
                "local",
                ParamKind::Enum(&["local", "scoped", "global"]),
            ),
        ],
        ports: ports_1_0,
        base_name: "Goto",
        description: "Route a signal using a tag",
    },
    BlockSpec {
        block_type: "From",
        display_name: "From",
        library: "Signal Routing",
        default_size: (40.0, 20.0),
        params: &[p("GotoTag", "Goto tag", "A", ParamKind::Text)],
        ports: ports_0_1,
        base_name: "From",
        description: "Receive a signal using a tag",
    },
    BlockSpec {
        block_type: "GotoTagVisibility",
        display_name: "Goto Tag Visibility",
        library: "Signal Routing",
        default_size: (40.0, 20.0),
        params: &[p("GotoTag", "Goto tag", "A", ParamKind::Text)],
        ports: ports_0_0,
        base_name: "Goto Tag Visibility",
        description: "Define the scope of a Goto tag",
    },
    BlockSpec {
        block_type: "Display",
        display_name: "Display",
        library: "Sinks",
        default_size: (90.0, 30.0),
        params: &[
            p("Format", "Format", "short", ParamKind::Text),
            p("Decimation", "Decimation", "1", ParamKind::Text),
        ],
        ports: ports_1_0,
        base_name: "Display",
        description: "Show the last value of the input (logged as a channel)",
    },
    BlockSpec {
        block_type: "ToWorkspace",
        display_name: "To Workspace",
        library: "Sinks",
        default_size: (60.0, 30.0),
        params: &[
            p("VariableName", "Variable name", "simout", ParamKind::Text),
            p("SaveFormat", "Save format", "Timeseries", ParamKind::Text),
            p("SampleTime", "Sample time (-1 for inherited)", "-1", ST),
        ],
        ports: ports_1_0,
        base_name: "To Workspace",
        description: "Log the input as a channel named after the variable",
    },
    BlockSpec {
        block_type: "DataTypeConversion",
        display_name: "Data Type Conversion",
        library: "Signal Attributes",
        default_size: (40.0, 30.0),
        params: &[
            p(
                "OutDataTypeStr",
                "Output data type",
                "Inherit: Inherit via back propagation",
                ParamKind::Text,
            ),
            p(
                "RndMeth",
                "Integer rounding mode",
                "Zero",
                ParamKind::Enum(&[
                    "Zero",
                    "Floor",
                    "Ceiling",
                    "Nearest",
                    "Round",
                    "Convergent",
                    "Simplest",
                ]),
            ),
            p(
                "SaturateOnIntegerOverflow",
                "Saturate on integer overflow",
                "off",
                ParamKind::Enum(&["on", "off"]),
            ),
        ],
        ports: ports_1_1,
        base_name: "Data Type Conversion",
        description: "Convert the input to another data type (computed in double)",
    },
    BlockSpec {
        block_type: "Lookup_n-D",
        display_name: "1-D Lookup Table",
        library: "Lookup Tables",
        default_size: (50.0, 40.0),
        params: &[
            p("NumberOfTableDimensions", "Number of table dimensions", "1", SCALAR),
            p(
                "Table",
                "Table data",
                "[-0.9999092042625951 -0.999329299739067 -0.9950547536867305 -0.9640275800758169 -0.7615941559557649 0 0.7615941559557649 0.9640275800758169 0.9950547536867305 0.999329299739067 0.9999092042625951]",
                VECTOR,
            ),
            p(
                "BreakpointsForDimension1",
                "Breakpoints 1",
                "[-5 -4 -3 -2 -1 0 1 2 3 4 5]",
                VECTOR,
            ),
            p(
                "InterpMethod",
                "Interpolation method",
                "Linear point-slope",
                ParamKind::Enum(&[
                    "Linear point-slope",
                    "Linear Lagrange",
                    "Flat",
                    "Nearest",
                    "Above",
                    "Cubic spline",
                    "Akima spline",
                ]),
            ),
            p(
                "ExtrapMethod",
                "Extrapolation method",
                "Linear",
                ParamKind::Enum(&["Linear", "Clip", "Cubic spline", "Akima spline"]),
            ),
            p("SampleTime", "Sample time (-1 for inherited)", "-1", ST),
        ],
        ports: ports_1_1,
        base_name: "1-D Lookup Table",
        description: "Linear interpolation in a 1-D table",
    },
    BlockSpec {
        block_type: "Delay",
        display_name: "Delay",
        library: "Discrete",
        default_size: (35.0, 34.0),
        params: &[
            p("DelayLength", "Delay length", "2", SCALAR),
            p("InitialCondition", "Initial condition", "0.0", SCALAR),
            p("SampleTime", "Sample time (-1 for inherited)", "-1", ST),
            p(
                "DelayLengthSource",
                "Delay length source",
                "Dialog",
                ParamKind::Enum(&["Dialog", "Input port"]),
            ),
            p(
                "InitialConditionSource",
                "Initial condition source",
                "Dialog",
                ParamKind::Enum(&["Dialog", "Input port"]),
            ),
        ],
        ports: ports_1_1,
        base_name: "Delay",
        description: "Delay the input by a fixed number of samples",
    },
    BlockSpec {
        block_type: "DiscreteTransferFcn",
        display_name: "Discrete Transfer Fcn",
        library: "Discrete",
        default_size: (65.0, 40.0),
        params: &[
            p("Numerator", "Numerator", "[1]", VECTOR),
            p("Denominator", "Denominator", "[1 0.5]", VECTOR),
            p("InitialStates", "Initial states", "0", VECTOR),
            p("SampleTime", "Sample time (-1 for inherited)", "-1", ST),
        ],
        ports: ports_1_1,
        base_name: "Discrete Transfer Fcn",
        description: "Discrete transfer function num(z)/den(z)",
    },
];

/// All block specs.
pub fn registry() -> &'static [BlockSpec] {
    REGISTRY
}

/// Spec by block type.
pub fn spec(block_type: &str) -> Option<&'static BlockSpec> {
    REGISTRY.iter().find(|s| s.block_type == block_type)
}

/// Port counts of a block.
pub fn port_counts(block: &Block) -> Result<PortCounts, String> {
    let Some(s) = spec(&block.block_type) else {
        let input = block
            .params
            .get(OPAQUE_INPUTS)
            .map(|v| {
                v.parse::<u32>()
                    .map_err(|_| format!("{OPAQUE_INPUTS} must be a non-negative integer"))
            })
            .transpose()?;
        let output = block
            .params
            .get(OPAQUE_OUTPUTS)
            .map(|v| {
                v.parse::<u32>()
                    .map_err(|_| format!("{OPAQUE_OUTPUTS} must be a non-negative integer"))
            })
            .transpose()?;
        if input.is_some() || output.is_some() {
            return Ok(PortCounts {
                inputs: input.unwrap_or(0),
                outputs: output.unwrap_or(0),
            });
        }
        return Err(format!("unknown block type '{}'", block.block_type));
    };
    if let Some(sys) = &block.system {
        let n = |t: &str| sys.blocks.iter().filter(|b| b.block_type == t).count() as u32;
        return Ok(PortCounts {
            inputs: n("Inport"),
            outputs: n("Outport"),
        });
    }
    (s.ports)(&block.params)
}

/// Validates a parameter string (no model variables).
pub fn validate_param(kind: ParamKind, value: &str) -> Result<(), String> {
    validate_param_in(kind, value, &Workspace::new())
}

/// Validates a parameter string; identifiers are looked up in `ws` (#155).
pub fn validate_param_in(kind: ParamKind, value: &str, ws: &Workspace) -> Result<(), String> {
    match kind {
        ParamKind::Text => Ok(()),
        ParamKind::Expr { shape } => {
            let v = parse_value_in(value, ws).map_err(|e| e.to_string())?;
            match shape {
                Shape::Scalar if v.as_scalar().is_none() => Err("expected a scalar".into()),
                Shape::Vector if v.as_vector().map(|x| x.is_empty()).unwrap_or(true) => {
                    Err("expected a vector".into())
                }
                _ => Ok(()),
            }
        }
        ParamKind::SampleTime => parse_sample_time_value_in(value, ws).map(|_| ()),
        ParamKind::SumSigns => sum_signs(value).map(|_| ()),
        ParamKind::ProductOps => product_ops(value).map(|_| ()),
        ParamKind::Enum(list) => {
            if list.contains(&value) {
                Ok(())
            } else {
                Err(format!("must be one of: {}", list.join(", ")))
            }
        }
        ParamKind::PositiveInt => match value.trim().parse::<u32>() {
            Ok(n) if n >= 1 => Ok(()),
            _ => Err("must be a positive integer".into()),
        },
    }
}

/// Parsed sample time parameter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SampleTimeParam {
    /// `-1`: inherited from the drivers.
    Inherited,
    /// `0`: continuous.
    Continuous,
    /// `inf`: constant.
    Constant,
    /// `Ts` or `[Ts offset]`: discrete, in seconds.
    Discrete {
        /// Sample period in seconds, greater than 0.
        period: f64,
        /// Offset in seconds, in `[0, period)`.
        offset: f64,
    },
}

/// Parses "-1", "0", "inf", "Ts" or "[Ts, offset]" (no model variables).
pub fn parse_sample_time_value(src: &str) -> Result<SampleTimeParam, String> {
    parse_sample_time_value_in(src, &Workspace::new())
}

/// Parses a sample time; identifiers such as `Ts` are looked up in `ws` (#155).
pub fn parse_sample_time_value_in(src: &str, ws: &Workspace) -> Result<SampleTimeParam, String> {
    let bad = || "invalid sample time: use -1, 0, inf, Ts or [Ts, offset]".to_string();
    let v = parse_value_in(src, ws).map_err(|_| bad())?;
    if let Some(x) = v.as_scalar() {
        if x == -1.0 {
            return Ok(SampleTimeParam::Inherited);
        }
        if x == 0.0 {
            return Ok(SampleTimeParam::Continuous);
        }
        if x == f64::INFINITY {
            return Ok(SampleTimeParam::Constant);
        }
        if x > 0.0 && x.is_finite() {
            return Ok(SampleTimeParam::Discrete {
                period: x,
                offset: 0.0,
            });
        }
        return Err(bad());
    }
    if let Value::Matrix(m) = &v {
        if m.rows == 1 && m.cols == 2 {
            let (ts, off) = (m.data[0], m.data[1]);
            if ts > 0.0 && ts.is_finite() && off >= 0.0 && off < ts {
                return Ok(SampleTimeParam::Discrete {
                    period: ts,
                    offset: off,
                });
            }
        }
    }
    Err(bad())
}

/// Documented scalar-string versus single-cell aliases for static Selector parameters.
pub const SELECTOR_PARAM_ALIASES: [(&str, &str); 3] = [
    ("IndexOptions", "IndexOptionArray"),
    ("Indices", "IndexParamArray"),
    ("OutputSizes", "OutputSizeArray"),
];

/// Marker retained with a Selector imported from unsupported nested XML
/// property content. The original XML remains in the preserved SLX package.
pub const SELECTOR_NESTED_PREFIX: &str = "__selector_nested_";

/// A single cell containing a plain character vector, not an executable MATLAB
/// cell expression. Decode only the usual doubled apostrophes; reject nested
/// cells and multiple entries.
pub fn selector_single_cell(raw: &str) -> Option<String> {
    let inner = raw.trim().strip_prefix('{')?.strip_suffix('}')?.trim();
    let value = inner.strip_prefix('\'')?.strip_suffix('\'')?;
    let mut result = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' => return None,
            '\'' if chars.next() != Some('\'') => return None,
            other => result.push(other),
        }
    }
    Some(result.trim().to_owned())
}

/// Selector contains unsupported nested property XML (retained, never flattened).
pub fn selector_has_nested_xml(block: &Block) -> bool {
    block.block_type == "Selector"
        && block
            .params
            .keys()
            .any(|key| key.starts_with(SELECTOR_NESTED_PREFIX))
}

/// Normalize only unambiguous, valid representation aliases before filling
/// defaults. This is shared by native JSON/GUI loading and SLX import.
fn normalize_selector_aliases(block: &mut Block) {
    if block.block_type != "Selector" {
        return;
    }
    for (canonical, alias) in SELECTOR_PARAM_ALIASES {
        if block
            .params
            .contains_key(&format!("{SELECTOR_NESTED_PREFIX}{canonical}"))
            || block
                .params
                .contains_key(&format!("{SELECTOR_NESTED_PREFIX}{alias}"))
        {
            continue;
        }
        let Some(value) = block
            .params
            .get(alias)
            .and_then(|raw| selector_single_cell(raw))
        else {
            continue;
        };
        if block
            .params
            .get(canonical)
            .is_none_or(|current| current.trim() == value)
        {
            block.params.insert(canonical.into(), value);
            block.params.remove(alias);
        }
    }
}

/// Inserts missing parameters with their defaults.
pub fn fill_default_params(block: &mut Block) {
    normalize_selector_aliases(block);
    if let Some(s) = spec(&block.block_type) {
        for ps in s.params {
            block
                .params
                .entry(ps.name.to_string())
                .or_insert_with(|| ps.default.to_string());
        }
    }
}

/// "Gain", "Gain1", "Gain2", ...
pub fn unique_block_name(system: &System, base: &str) -> String {
    unique_name_with(|n| system.block_by_name(n).is_some(), base)
}

/// Unique name given a predicate telling whether a name is taken.
pub fn unique_name_with(taken: impl Fn(&str) -> bool, base: &str) -> String {
    if !taken(base) {
        return base.to_string();
    }
    (1..)
        .map(|n| format!("{base}{n}"))
        .find(|c| !taken(c))
        .unwrap_or_else(|| base.to_string())
}

/// Default name for a new block of `spec` in `system`.
pub fn default_name(system: &System, s: &BlockSpec) -> String {
    if s.block_type == "Inport" || s.block_type == "Outport" {
        let base = s.base_name;
        return (1..)
            .map(|n| format!("{base}{n}"))
            .find(|c| system.block_by_name(c).is_none())
            .unwrap_or_default();
    }
    unique_block_name(system, s.base_name)
}

/// Smallest positive port number not used by blocks of `block_type` in `sys`.
///
/// Port numbers of a subsystem must stay `1..=count` without gaps, so a new Inport or
/// Outport takes the lowest free number instead of "number of blocks + 1" (#196).
fn free_port_number(sys: &System, block_type: &str) -> u32 {
    let used: BTreeSet<u32> = sys
        .blocks
        .iter()
        .filter(|b| b.block_type == block_type)
        .filter_map(|b| b.params.get("Port"))
        .filter_map(|v| v.trim().parse::<u32>().ok())
        .filter(|n| *n > 0)
        .collect();
    let mut next = 1;
    for n in used {
        if n > next {
            break;
        }
        next = next.saturating_add(1);
    }
    next
}

/// New block with default parameters at `top_left`.
pub fn new_block(
    system: &System,
    block_type: &str,
    sid: BlockId,
    top_left: Point,
) -> Result<Block, String> {
    let s = spec(block_type).ok_or_else(|| format!("unknown block type '{block_type}'"))?;
    let params = s
        .params
        .iter()
        .map(|p| (p.name.to_string(), p.default.to_string()))
        .collect();
    let mut b = Block {
        sid,
        block_type: block_type.to_string(),
        name: default_name(system, s),
        position: Rect::from_min_size(top_left, s.default_size.0, s.default_size.1),
        orientation: Orientation::Right,
        params,
        system: None,
    };
    if block_type == "Inport" || block_type == "Outport" {
        let n = free_port_number(system, block_type);
        b.params.insert("Port".into(), n.to_string());
    }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blk(t: &str, params: &[(&str, &str)]) -> Block {
        Block {
            sid: BlockId(1),
            block_type: t.into(),
            name: "b".into(),
            position: Rect::new(0.0, 0.0, 1.0, 1.0),
            orientation: Orientation::Right,
            params: params
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            system: None,
        }
    }
    #[test]
    fn registry_and_new_block() {
        assert_eq!(registry()[0].block_type, "Constant");
        assert!(registry().iter().all(|s| LIBRARIES.contains(&s.library)));
        assert_eq!(spec("Gain").unwrap().default_size, (30.0, 30.0));
        let mut sys = System::default();
        let g = new_block(&sys, "Gain", BlockId(1), Point::new(100.0, 40.0)).unwrap();
        assert_eq!(g.name, "Gain");
        assert_eq!(g.position, Rect::new(100.0, 40.0, 130.0, 70.0));
        assert_eq!(g.params.get("Gain").map(String::as_str), Some("1"));
        assert_eq!(g.params.get("SampleTime").map(String::as_str), Some("-1"));
        sys.insert_block_sorted(g);
        let g2 = new_block(&sys, "Gain", BlockId(2), Point::new(0.0, 0.0)).unwrap();
        assert_eq!(g2.name, "Gain1");
        sys.insert_block_sorted(g2);
        assert_eq!(unique_block_name(&sys, "Gain"), "Gain2");
        let i1 = new_block(&sys, "Inport", BlockId(3), Point::new(0.0, 0.0)).unwrap();
        assert_eq!(i1.name, "In1");
        sys.insert_block_sorted(i1);
        assert_eq!(
            new_block(&sys, "Inport", BlockId(4), Point::new(0.0, 0.0))
                .unwrap()
                .name,
            "In2"
        );
        assert!(new_block(&sys, "Nope", BlockId(5), Point::default()).is_err());
    }
    #[test]
    fn ports() {
        let pc = |b: Block| port_counts(&b).map(|p| (p.inputs, p.outputs));
        assert_eq!(pc(blk("Sum", &[("Inputs", "|++")])), Ok((2, 1)));
        assert_eq!(pc(blk("Sum", &[("Inputs", "+-")])), Ok((2, 1)));
        assert_eq!(pc(blk("Sum", &[("Inputs", "+-+")])), Ok((3, 1)));
        assert_eq!(pc(blk("Sum", &[("Inputs", "3")])), Ok((3, 1)));
        assert_eq!(pc(blk("Sum", &[])), Ok((2, 1)));
        assert_eq!(pc(blk("Scope", &[("NumInputPorts", "3")])), Ok((3, 0)));
        assert_eq!(pc(blk("Constant", &[])), Ok((0, 1)));
        assert_eq!(pc(blk("Outport", &[])), Ok((1, 0)));
        assert!(pc(blk("Sum", &[("Inputs", "+*")])).is_err());
        assert!(pc(blk("Scope", &[("NumInputPorts", "0")])).is_err());
        assert_eq!(
            pc(blk("Nope", &[])),
            Err("unknown block type 'Nope'".into())
        );
    }

    #[test]
    fn port_counts_are_limited() {
        let pc = |b: Block| port_counts(&b).map(|p| (p.inputs, p.outputs));
        assert_eq!(pc(blk("Mux", &[("Inputs", "256")])), Ok((256, 1)));
        for (ty, key) in [
            ("Mux", "Inputs"),
            ("MinMax", "Inputs"),
            ("Scope", "NumInputPorts"),
        ] {
            for raw in ["257", "4000000000"] {
                assert_eq!(
                    pc(blk(ty, &[(key, raw)])),
                    Err("must be at most 256".into()),
                    "{ty} {key}={raw}"
                );
            }
        }
        assert_eq!(pc(blk("Demux", &[("Outputs", "256")])), Ok((1, 256)));
        for raw in ["257", "1e9"] {
            assert_eq!(
                pc(blk("Demux", &[("Outputs", raw)])),
                Err("parameter Outputs must be at most 256".into())
            );
        }
    }

    #[test]
    fn ground_and_terminator_specs() {
        let pc = |b: Block| port_counts(&b).map(|p| (p.inputs, p.outputs));
        let ground = spec("Ground").unwrap();
        assert_eq!(ground.library, "Sources");
        assert_eq!(ground.default_size, (20.0, 20.0));
        assert!(ground.params.is_empty());
        assert_eq!(ground.base_name, "Ground");
        assert_eq!(pc(blk("Ground", &[])), Ok((0, 1)));

        let terminator = spec("Terminator").unwrap();
        assert_eq!(terminator.library, "Sinks");
        assert_eq!(terminator.default_size, (20.0, 20.0));
        assert!(terminator.params.is_empty());
        assert_eq!(terminator.base_name, "Terminator");
        assert_eq!(pc(blk("Terminator", &[])), Ok((1, 0)));
    }
    #[test]
    fn params() {
        let ok = |k, v| validate_param(k, v).is_ok();
        assert!(ok(SCALAR, "2.5"));
        assert_eq!(
            validate_param(SCALAR, "[1 2]"),
            Err("expected a scalar".into())
        );
        assert!(ok(VECTOR, "[1 2 1]"));
        for v in ["-1", "0", "inf", "0.1", "[0.5, 0.1]"] {
            assert!(ok(ST, v), "{v}");
        }
        for v in ["-2", "[0.5, 0.5]", "[0, 0]", "abc"] {
            assert!(!ok(ST, v), "{v}");
        }
        for v in ["|+-", "++", "2"] {
            assert!(ok(ParamKind::SumSigns, v));
        }
        for v in ["", "|", "+*", "0", "65"] {
            assert!(!ok(ParamKind::SumSigns, v), "{v}");
        }
        let e = ParamKind::Enum(&["round", "rectangular"]);
        assert!(ok(e, "round"));
        assert_eq!(
            validate_param(e, "Round"),
            Err("must be one of: round, rectangular".into())
        );
        assert!(ok(ParamKind::PositiveInt, "1"));
        assert!(!ok(ParamKind::PositiveInt, "0"));
        assert!(!ok(ParamKind::PositiveInt, "1.5"));
        let mut g = blk("Gain", &[("Gain", "5")]);
        fill_default_params(&mut g);
        assert_eq!(g.params.len(), 2);
        assert_eq!(g.params["Gain"], "5");
        assert_eq!(g.params["SampleTime"], "-1");
    }
}

#[cfg(test)]
mod logic_port_limits {
    use super::*;

    /// Variable input counts respect the allocation bound; NOT always has one input.
    #[test]
    fn logic_uses_bounded_input_counts_except_for_not() {
        let mut p = BTreeMap::new();
        assert_eq!(logic_ports(&p).unwrap().inputs, 2);
        for op in ["AND", "OR", "NAND", "NOR", "XOR", "NXOR"] {
            p.insert("Operator".into(), op.into());
            p.insert("Inputs".into(), MAX_PORTS.to_string());
            assert_eq!(logic_ports(&p).unwrap().inputs, MAX_PORTS);
            for bad in ["257", "4294967295", "0", "1.5", "bad"] {
                p.insert("Inputs".into(), bad.into());
                assert!(logic_ports(&p).is_err(), "{op}: {bad}");
            }
        }
        p.insert("Operator".into(), "NOT".into());
        p.insert("Inputs".into(), "4294967295".into());
        assert_eq!(logic_ports(&p).unwrap().inputs, 1);
    }
}
