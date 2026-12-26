//! Block lowering: parameter evaluation into IrBlockKind.
use crate::realize::tf_to_ss;
use crate::types::{
    DtcConv, DtcRound, Extrap1, Interp1, IrBlockKind, LogicOp, MathOp, RelOp, SampleTime, SqrtOp,
    TrigOp,
};
use sim_core::diag::{codes::*, Diagnostic, Location};
use sim_core::expr::{parse_value_in, Matrix};
use sim_core::library::{
    demux_widths, parse_sample_time_value_in, product_ops, sum_signs, SampleTimeParam,
};
use sim_core::model::Block;
use sim_core::path::SystemPath;
use sim_core::workspace::Workspace;

/// Lowered block.
#[derive(Debug, Clone, PartialEq)]
pub struct Lowered {
    /// What the block computes.
    pub kind: IrBlockKind,
    /// None = inherited (-1).
    pub sample_time: Option<SampleTime>,
}

/// Parses a sample time parameter.
pub fn parse_sample_time(src: &str) -> Result<Option<SampleTime>, String> {
    parse_sample_time_in(src, &Workspace::new())
}

/// Parses a sample time parameter; identifiers are looked up in `ws` (#155).
pub fn parse_sample_time_in(src: &str, ws: &Workspace) -> Result<Option<SampleTime>, String> {
    match parse_sample_time_value_in(src, ws).map_err(|_| format!("invalid sample time '{src}'"))? {
        SampleTimeParam::Inherited => Ok(None),
        SampleTimeParam::Continuous => Ok(Some(SampleTime::Continuous)),
        SampleTimeParam::Constant => Ok(Some(SampleTime::Constant)),
        SampleTimeParam::Discrete { period, offset } => {
            Ok(Some(SampleTime::Discrete { period, offset }))
        }
    }
}

struct L<'a> {
    b: &'a Block,
    loc: Location,
    ws: &'a Workspace,
}

impl L<'_> {
    /// `InitialCondition` as (first element, all elements when there are two or more).
    fn initial_condition(&self) -> Result<(f64, Option<Vec<f64>>), Diagnostic> {
        let v = parse_value_in(self.raw("InitialCondition")?, self.ws)
            .map_err(|e| self.eval_err("InitialCondition", e))?;
        if let Some(s) = v.as_scalar() {
            if !s.is_finite() {
                return Err(self.domain("InitialCondition must be finite"));
            }
            return Ok((s, None));
        }
        match v.as_vector() {
            Some(xs) if !xs.is_empty() && xs.iter().all(|x| x.is_finite()) => Ok((xs[0], Some(xs))),
            _ => Err(self.domain("InitialCondition must be a finite scalar or vector")),
        }
    }
    fn raw(&self, name: &str) -> Result<&str, Diagnostic> {
        self.b.params.get(name).map(String::as_str).ok_or_else(|| {
            Diagnostic::error(
                E_PARAM_EVAL,
                format!("parameter '{name}' of '{}' is missing", self.b.name),
                self.loc.clone(),
            )
        })
    }
    fn eval_err(&self, name: &str, e: impl std::fmt::Display) -> Diagnostic {
        Diagnostic::error(
            E_PARAM_EVAL,
            format!("parameter '{name}' of '{}': {e}", self.b.name),
            self.loc.clone(),
        )
    }
    fn domain(&self, msg: impl std::fmt::Display) -> Diagnostic {
        Diagnostic::error(
            E_PARAM_DOMAIN,
            format!("'{}': {msg}", self.b.name),
            self.loc.clone(),
        )
    }
    fn unsupported(&self, msg: impl Into<String>) -> Diagnostic {
        Diagnostic::error(E_UNSUPPORTED_FEATURE, msg, self.loc.clone())
    }
    fn scalar(&self, name: &str) -> Result<f64, Diagnostic> {
        let v = parse_value_in(self.raw(name)?, self.ws).map_err(|e| self.eval_err(name, e))?;
        v.as_scalar()
            .ok_or_else(|| self.eval_err(name, "expected a scalar"))
    }
    fn vector(&self, name: &str) -> Result<Vec<f64>, Diagnostic> {
        let v = parse_value_in(self.raw(name)?, self.ws).map_err(|e| self.eval_err(name, e))?;
        v.as_vector()
            .ok_or_else(|| self.eval_err(name, "expected a vector"))
    }
    fn matrix(&self, name: &str) -> Result<Matrix, Diagnostic> {
        let v = parse_value_in(self.raw(name)?, self.ws).map_err(|e| self.eval_err(name, e))?;
        Ok(v.as_matrix())
    }
    /// Elements of a scalar-or-vector parameter; matrices are rejected (#161).
    fn elements(&self, name: &str) -> Result<Vec<f64>, Diagnostic> {
        let v = parse_value_in(self.raw(name)?, self.ws).map_err(|e| self.eval_err(name, e))?;
        let m = v.as_matrix();
        if m.rows > 1 && m.cols > 1 {
            return Err(self.unsupported("matrix signals are not supported"));
        }
        let items = v.as_vector().unwrap_or_default();
        if items.is_empty() {
            return Err(self.eval_err(name, "expected a scalar or vector"));
        }
        Ok(items)
    }
    fn st(&self) -> Result<Option<SampleTime>, Diagnostic> {
        match self.b.params.get("SampleTime") {
            None => Ok(None),
            Some(s) => parse_sample_time_in(s, self.ws).map_err(|e| self.eval_err("SampleTime", e)),
        }
    }
    fn text(&self, name: &str) -> Result<&str, Diagnostic> {
        self.raw(name)
    }

    /// Resolve the two documented Selector parameter spellings without
    /// silently choosing a conflicting or malformed cell representation.
    fn selector_text(&self, name: &str, alias: &str) -> Result<String, Diagnostic> {
        let canonical = self.b.params.get(name).map(|s| s.trim());
        let alternate = self
            .b
            .params
            .get(alias)
            .map(|raw| {
                sim_core::library::selector_single_cell(raw).ok_or_else(|| {
                    self.unsupported(format!("Selector {alias} must be one plain string cell"))
                })
            })
            .transpose()?;
        match (canonical, alternate) {
            (Some(a), Some(b)) if a != b => Err(self.unsupported(format!(
                "conflicting Selector parameters {name} and {alias}"
            ))),
            (Some(a), _) => Ok(a.to_owned()),
            (_, Some(a)) => Ok(a),
            (None, None) => Err(self.eval_err(name, "parameter is missing")),
        }
    }
}

/// The conversion for an `OutDataTypeStr`, or `None` for a type computed as double
/// with a warning (fixdt, int64, buses, names, …) (#172).
pub fn dtc_conv(ty: &str, rnd: &str, saturate: bool) -> Option<DtcConv> {
    let ty = ty.trim();
    if ty.starts_with("Inherit:") || ty == "double" || ty == "single" {
        return Some(DtcConv::PassThrough);
    }
    if ty == "boolean" {
        return Some(DtcConv::Boolean);
    }
    let (signed, bits) = match ty {
        "int8" => (true, 8),
        "int16" => (true, 16),
        "int32" => (true, 32),
        "uint8" => (false, 8),
        "uint16" => (false, 16),
        "uint32" => (false, 32),
        _ => return None,
    };
    let round = match rnd {
        "Floor" => DtcRound::Floor,
        "Ceiling" => DtcRound::Ceiling,
        "Nearest" => DtcRound::Nearest,
        "Round" => DtcRound::Round,
        "Convergent" => DtcRound::Convergent,
        _ => DtcRound::Zero,
    };
    Some(DtcConv::Int {
        bits,
        signed,
        round,
        saturate,
    })
}

fn dims(m: &Matrix) -> String {
    format!("{}x{}", m.rows, m.cols)
}

/// Lowers one non-virtual block (no model variables).
pub fn lower_block(block: &Block, is_root: bool, path: &SystemPath) -> Result<Lowered, Diagnostic> {
    lower_block_in(block, is_root, path, &Workspace::new())
}

/// Lowers one non-virtual block; parameter expressions may use model variables in `ws` (#94).
pub fn lower_block_in(
    block: &Block,
    is_root: bool,
    path: &SystemPath,
    ws: &Workspace,
) -> Result<Lowered, Diagnostic> {
    let l = L {
        b: block,
        loc: Location::block(path, block.sid),
        ws,
    };
    let cont = Some(SampleTime::Continuous);
    let (kind, st) = match block.block_type.as_str() {
        "Constant" => {
            let v = l.elements("Value")?;
            let kind = if v.len() == 1 {
                IrBlockKind::Constant { value: v[0] }
            } else {
                IrBlockKind::ConstantVector { values: v }
            };
            (kind, l.st()?)
        }
        "FromWorkspace" => {
            if l.st()? != cont {
                return Err(l.unsupported("From Workspace requires continuous SampleTime=0"));
            }
            if l.text("Interpolate")? != "on" {
                return Err(l.unsupported("From Workspace currently requires Interpolate=on"));
            }
            if !matches!(l.text("OutDataTypeStr")?, "Inherit: auto" | "double") {
                return Err(
                    l.unsupported("From Workspace currently supports only real double data")
                );
            }
            if !matches!(l.text("ZeroCross")?, "on" | "off") {
                return Err(l.eval_err("ZeroCross", "expected on or off"));
            }
            let hold_final = match l.text("OutputAfterFinalValue")? {
                "Extrapolation" => false,
                "Holding final value" => true,
                other => {
                    return Err(l.unsupported(format!(
                        "From Workspace output after final value '{other}' is not supported"
                    )))
                }
            };
            let data = l.matrix("VariableName")?;
            if data.cols != 2 || data.rows < 2 || data.data.len() != data.rows.saturating_mul(2) {
                return Err(l.domain("From Workspace data must be an N-by-2 [time value] matrix with at least two rows"));
            }
            if !data.data.iter().all(|x| x.is_finite()) {
                return Err(l.domain(
                    "From Workspace timestamps and values must be finite in the supported subset",
                ));
            }
            let (rows, _) = data.data.as_chunks::<2>();
            let times: Vec<_> = rows.iter().map(|row| row[0]).collect();
            let values: Vec<_> = rows.iter().map(|row| row[1]).collect();
            if times
                .windows(2)
                .any(|w| w[1] <= w[0] || !(w[1] - w[0]).is_finite())
            {
                return Err(l.domain("From Workspace timestamps must be strictly increasing with finite positive intervals"));
            }
            (
                IrBlockKind::FromWorkspace {
                    times,
                    values,
                    hold_final,
                },
                cont,
            )
        }
        "Ground" => (
            IrBlockKind::Constant { value: 0.0 },
            Some(SampleTime::Constant),
        ),
        "Step" => (
            IrBlockKind::Step {
                time: l.scalar("Time")?,
                before: l.scalar("Before")?,
                after: l.scalar("After")?,
            },
            l.st()?,
        ),
        "Gain" => {
            let g = l.elements("Gain")?;
            let kind = if g.len() == 1 {
                IrBlockKind::Gain { gain: g[0] }
            } else {
                IrBlockKind::GainVector { gains: g }
            };
            (kind, l.st()?)
        }
        "ZeroOrderHold" => (IrBlockKind::ZeroOrderHold, l.st()?),
        "Selector" => {
            if sim_core::library::selector_has_nested_xml(block) {
                return Err(l.unsupported("Selector nested XML parameter content is not supported"));
            }
            if l.scalar("NumberOfDimensions")? != 1.0 {
                return Err(l.unsupported("Selector currently supports one input dimension only"));
            }
            if l.st()?.is_some() {
                return Err(l.unsupported("Selector currently requires inherited SampleTime=-1"));
            }
            if l.selector_text("IndexOptions", "IndexOptionArray")? != "Index vector (dialog)" {
                return Err(l.unsupported("Selector currently supports Index vector (dialog) only"));
            }
            let base = match l.text("IndexMode")? {
                "One-based" => 1,
                "Zero-based" => 0,
                other => return Err(l.domain(format!("invalid Selector IndexMode '{other}'"))),
            };
            let input_width = match l.scalar("InputPortWidth")? {
                -1.0 => None,
                x if x.is_finite() && x.fract() == 0.0 && x >= 1.0 && x <= f64::from(u32::MAX) => {
                    Some(x as usize)
                }
                _ => {
                    return Err(l.domain("Selector InputPortWidth must be -1 or a positive integer"))
                }
            };
            // Output Size is inactive for Index vector (dialog), but require
            // a well-formed positive integer and retain it in the document.
            let size = parse_value_in(&l.selector_text("OutputSizes", "OutputSizeArray")?, ws)
                .map_err(|e| l.eval_err("OutputSizes", e))?
                .as_scalar();
            if !size.is_some_and(|x| {
                x.is_finite() && x.fract() == 0.0 && x >= 1.0 && x <= f64::from(u32::MAX)
            }) {
                return Err(l.domain("Selector OutputSizes must be a positive integer"));
            }
            let values = parse_value_in(&l.selector_text("Indices", "IndexParamArray")?, ws)
                .map_err(|e| l.eval_err("Indices", e))?
                .as_vector()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| l.domain("Selector Indices must be a nonempty vector"))?;
            let mut indices = Vec::with_capacity(values.len());
            for x in values {
                if !x.is_finite()
                    || x.fract() != 0.0
                    || x < f64::from(base)
                    || x > f64::from(u32::MAX)
                {
                    return Err(l.domain(
                        "Selector indices must be finite in-range integers for the index mode",
                    ));
                }
                indices.push((x as u32 - base) as usize);
            }
            (
                IrBlockKind::Selector {
                    indices,
                    input_width,
                },
                None,
            )
        }
        "Mux" => (IrBlockKind::Mux { widths: vec![] }, None),
        "Demux" => {
            let raw = l.raw("Outputs")?;
            let v = parse_value_in(raw, l.ws).map_err(|e| l.eval_err("Outputs", e))?;
            let specified = demux_widths(raw).map_err(|e| l.eval_err("Outputs", e))?;
            // A scalar `Outputs` only gives the port count; the widths follow from the input.
            let widths = if v.as_scalar().is_some() {
                vec![]
            } else {
                specified
            };
            (IrBlockKind::Demux { widths }, None)
        }
        "Sum" => {
            let signs = sum_signs(l.raw("Inputs")?).map_err(|e| l.eval_err("Inputs", e))?;
            (IrBlockKind::Sum { signs }, l.st()?)
        }
        "Product" => {
            let ops = product_ops(l.raw("Inputs")?).map_err(|e| l.eval_err("Inputs", e))?;
            (IrBlockKind::Product { ops }, l.st()?)
        }
        "Abs" => (IrBlockKind::Abs, l.st()?),
        "Signum" => (IrBlockKind::Signum, l.st()?),
        "Math" => {
            let op = match l.text("Operator")? {
                "exp" => MathOp::Exp,
                "log" => MathOp::Log,
                "10^u" => MathOp::TenToU,
                "log10" => MathOp::Log10,
                "magnitude^2" => MathOp::MagnitudeSquared,
                "square" => MathOp::Square,
                "sqrt" => MathOp::Sqrt,
                "pow" => MathOp::Pow,
                "conj" => MathOp::Conj,
                "reciprocal" => MathOp::Reciprocal,
                "hypot" => MathOp::Hypot,
                "rem" => MathOp::Rem,
                "mod" => MathOp::Mod,
                "transpose" => MathOp::Transpose,
                "hermitian" => MathOp::Hermitian,
                other => return Err(l.eval_err("Operator", format!("unknown operator '{other}'"))),
            };
            (IrBlockKind::MathFn { op }, l.st()?)
        }
        "Sqrt" => {
            let op = match l.text("Operator")? {
                "sqrt" => SqrtOp::Sqrt,
                "signedSqrt" => SqrtOp::SignedSqrt,
                "rSqrt" => SqrtOp::RSqrt,
                other => return Err(l.eval_err("Operator", format!("unknown operator '{other}'"))),
            };
            // The supported representation is exact, real double. Preserve
            // imported settings, but do not silently simulate an unsupported
            // algorithm or numeric representation as though it were exact.
            let require = |name: &str, supported: &[&str]| -> Result<(), Diagnostic> {
                if let Some(v) = block.params.get(name) {
                    if !supported.contains(&v.trim()) {
                        return Err(l.unsupported(format!(
                            "'{}': Sqrt parameter {name}={v:?} is not supported",
                            block.name
                        )));
                    }
                }
                Ok(())
            };
            require("OutputSignalType", &["auto", "real"])?;
            require(
                "OutDataTypeStr",
                &[
                    "Inherit: Same as first input",
                    "Inherit: Inherit via internal rule",
                    "double",
                ],
            )?;
            require("OutMin", &["[]"])?;
            require("OutMax", &["[]"])?;
            match op {
                SqrtOp::Sqrt => require("SqrtAlgorithmType", &["Exact"])?,
                SqrtOp::RSqrt => {
                    // The R2026b documentation uses both capitalizations.
                    // If both are present neither may request an approximation.
                    require("RSqrtAlgorithmType", &["Exact"])?;
                    require("RsqrtAlgorithmType", &["Exact"])?;
                }
                SqrtOp::SignedSqrt => {}
            }
            if op != SqrtOp::SignedSqrt {
                // Input/output-derived intermediate types are deliberately
                // unsupported until signal data types are tracked end to end.
                require(
                    "IntermediateResultsDataTypeStr",
                    &["Inherit: Inherit via internal rule", "double"],
                )?;
            }
            // Explicit discrete timing uses the shared stateless output hold
            // (#330). Constant timing is rejected by the compiler when a
            // direct-feedthrough block would otherwise be recomputed.
            (IrBlockKind::Sqrt { op }, l.st()?)
        }
        "MinMax" => {
            let is_max = match l.text("Function")? {
                "min" => false,
                "max" => true,
                other => return Err(l.eval_err("Function", format!("unknown function '{other}'"))),
            };
            let inputs = l
                .raw("Inputs")?
                .trim()
                .parse::<u32>()
                .map_err(|e| l.eval_err("Inputs", e))?;
            if inputs == 0 {
                return Err(l.eval_err("Inputs", "must be a positive integer"));
            }
            (IrBlockKind::MinMax { is_max, inputs }, l.st()?)
        }
        "DeadZone" => {
            let (lower, upper) = (l.scalar("LowerValue")?, l.scalar("UpperValue")?);
            if lower > upper {
                return Err(l.domain("lower value must not exceed upper value"));
            }
            (IrBlockKind::DeadZone { lower, upper }, l.st()?)
        }
        "Relay" => {
            let on_switch = l.scalar("OnSwitchValue")?;
            let off_switch = l.scalar("OffSwitchValue")?;
            let on_output = l.scalar("OnOutputValue")?;
            let off_output = l.scalar("OffOutputValue")?;
            if [on_switch, off_switch, on_output, off_output]
                .iter()
                .any(|v| v.is_nan())
            {
                return Err(l.domain("switch points and outputs must not be NaN"));
            }
            if !(on_output.is_finite() && off_output.is_finite()) {
                return Err(l.domain("outputs when on and off must be finite"));
            }
            if on_switch < off_switch {
                return Err(l.domain("switch on point must not be less than switch off point"));
            }
            (
                IrBlockKind::Relay {
                    on_switch,
                    off_switch,
                    on_output,
                    off_output,
                },
                l.st()?,
            )
        }
        "RelationalOperator" => {
            let op = match l.text("Operator")? {
                "==" => RelOp::Eq,
                "~=" => RelOp::Ne,
                "<" => RelOp::Lt,
                "<=" => RelOp::Le,
                ">=" => RelOp::Ge,
                ">" => RelOp::Gt,
                "isInf" => RelOp::IsInf,
                "isNaN" => RelOp::IsNaN,
                "isFinite" => RelOp::IsFinite,
                other => {
                    return Err(l.eval_err("Operator", format!("unknown operator '{other}'")));
                }
            };
            (IrBlockKind::Relational { op }, l.st()?)
        }
        "Logic" => {
            let op = match l.text("Operator")? {
                "AND" => LogicOp::And,
                "OR" => LogicOp::Or,
                "NAND" => LogicOp::Nand,
                "NOR" => LogicOp::Nor,
                "XOR" => LogicOp::Xor,
                "NXOR" => LogicOp::Nxor,
                "NOT" => LogicOp::Not,
                other => {
                    return Err(l.eval_err("Operator", format!("unknown operator '{other}'")));
                }
            };
            let inputs = if op == LogicOp::Not {
                1
            } else {
                let n = l
                    .raw("Inputs")?
                    .trim()
                    .parse::<u32>()
                    .map_err(|e| l.eval_err("Inputs", e))?;
                if n == 0 {
                    return Err(l.eval_err("Inputs", "must be a positive integer"));
                }
                n
            };
            (IrBlockKind::Logic { op, inputs }, l.st()?)
        }
        "Trigonometry" => {
            let op = match l.text("Operator")? {
                "sin" => TrigOp::Sin,
                "cos" => TrigOp::Cos,
                "tan" => TrigOp::Tan,
                "asin" => TrigOp::Asin,
                "acos" => TrigOp::Acos,
                "atan" => TrigOp::Atan,
                "atan2" => TrigOp::Atan2,
                "sinh" => TrigOp::Sinh,
                "cosh" => TrigOp::Cosh,
                "tanh" => TrigOp::Tanh,
                "asinh" => TrigOp::Asinh,
                "acosh" => TrigOp::Acosh,
                "atanh" => TrigOp::Atanh,
                other => {
                    return Err(l.unsupported(format!(
                        "Trigonometric Function '{}': operator '{other}' is not supported",
                        block.name
                    )))
                }
            };
            (IrBlockKind::Trig { op }, l.st()?)
        }
        "Bias" => (
            IrBlockKind::Bias {
                bias: l.scalar("Bias")?,
            },
            None,
        ),
        "Saturate" => {
            let (upper, lower) = (l.scalar("UpperLimit")?, l.scalar("LowerLimit")?);
            if lower > upper {
                return Err(l.domain("LowerLimit must not exceed UpperLimit"));
            }
            (IrBlockKind::Saturate { upper, lower }, None)
        }
        "Switch" => {
            let criteria = match l.text("Criteria")? {
                "u2 >= Threshold" => 0,
                "u2 > Threshold" => 1,
                "u2 ~= 0" => 2,
                other => return Err(l.eval_err("Criteria", format!("unknown criteria '{other}'"))),
            };
            (
                IrBlockKind::Switch {
                    criteria,
                    threshold: l.scalar("Threshold")?,
                },
                None,
            )
        }
        "Scope" => (IrBlockKind::Scope, None),
        "Assertion" => {
            let on_off = |name: &str| match l.text(name)? {
                "on" => Ok(true),
                "off" => Ok(false),
                _ => Err(l.eval_err(name, "expected on or off")),
            };
            let enabled = on_off("enabled")?;
            let stop_on_failure = on_off("stopWhenAssertionFail")?;
            if enabled && !l.text("AssertionFailFcn")?.trim().is_empty() {
                return Err(l.unsupported(
                    "AssertionFailFcn callbacks are not supported for enabled Assertion blocks",
                ));
            }
            // A disabled assertion must not introduce a new sample rate.
            let st = if enabled {
                l.st()?
            } else {
                Some(SampleTime::Constant)
            };
            (
                IrBlockKind::Assertion {
                    enabled,
                    stop_on_failure,
                },
                st,
            )
        }
        "Lookup_n-D" => {
            if l.scalar("NumberOfTableDimensions")? != 1.0 {
                return Err(l.unsupported("only 1-D lookup tables are supported"));
            }
            let interp = match l.text("InterpMethod")? {
                "Linear point-slope" | "Linear Lagrange" => Interp1::Linear,
                "Flat" => Interp1::Flat,
                "Nearest" => Interp1::Nearest,
                "Above" => Interp1::Above,
                other => {
                    return Err(
                        l.unsupported(format!("interpolation method '{other}' is not supported"))
                    )
                }
            };
            let extrap = match l.text("ExtrapMethod")? {
                "Linear" => Extrap1::Linear,
                "Clip" => Extrap1::Clip,
                other => {
                    return Err(
                        l.unsupported(format!("extrapolation method '{other}' is not supported"))
                    )
                }
            };
            let bp = l.vector("BreakpointsForDimension1")?;
            let table = l.vector("Table")?;
            if bp.len() != table.len() || bp.len() < 2 {
                return Err(
                    l.domain("breakpoints and table must have the same length of at least 2")
                );
            }
            if bp.iter().chain(&table).any(|v| !v.is_finite()) {
                return Err(l.domain("breakpoints and table must be finite"));
            }
            if bp.windows(2).any(|w| w[1] <= w[0]) {
                return Err(l.domain("breakpoints must be strictly increasing"));
            }
            (
                IrBlockKind::Lookup1D {
                    bp,
                    table,
                    interp,
                    extrap,
                },
                l.st()?,
            )
        }
        "Display" => (IrBlockKind::Display, None),
        "ToWorkspace" => {
            let variable = l.text("VariableName")?.trim().to_string();
            if variable.is_empty() {
                return Err(l.domain("variable name must not be empty"));
            }
            (IrBlockKind::ToWorkspace { variable }, None)
        }
        "DataTypeConversion" => {
            let conv = dtc_conv(
                l.text("OutDataTypeStr")?,
                l.text("RndMeth")?,
                l.text("SaturateOnIntegerOverflow")? == "on",
            );
            (
                IrBlockKind::DataTypeConversion {
                    conv: conv.unwrap_or(DtcConv::PassThrough),
                },
                l.st()?,
            )
        }
        "Terminator" => (IrBlockKind::Terminator, None),
        "Outport" if is_root => {
            let port = l
                .raw("Port")?
                .trim()
                .parse::<u32>()
                .map_err(|e| l.eval_err("Port", e))?;
            (IrBlockKind::Outport { port }, None)
        }
        "Inport" | "Outport" => {
            return Err(l.unsupported("root-level Inport (external inputs) is not supported yet"));
        }
        "Integrator" => (
            {
                let (x0, x0_vec) = l.initial_condition()?;
                IrBlockKind::Integrator { x0, x0_vec }
            },
            cont,
        ),
        "TransportDelay" => {
            let delay = l.scalar("DelayTime")?;
            if !(delay.is_finite() && delay >= 0.0) {
                return Err(l.domain("time delay must be a non-negative finite number"));
            }
            let items = l.elements("InitialOutput")?;
            if items.iter().any(|v| !v.is_finite()) {
                return Err(l.domain("initial output must be finite"));
            }
            let initial = items[0];
            let initial_vec = (items.len() > 1).then_some(items);
            (
                IrBlockKind::TransportDelay {
                    delay,
                    initial,
                    initial_vec,
                },
                cont,
            )
        }
        "TransferFcn" => {
            let (a, b, c, d) = tf_to_ss(&l.vector("Numerator")?, &l.vector("Denominator")?)
                .map_err(|e| l.domain(e))?;
            (IrBlockKind::TransferFcn { a, b, c, d }, cont)
        }
        "StateSpace" => {
            let a = l.matrix("A")?;
            let bm = l.matrix("B")?;
            let cm = l.matrix("C")?;
            let dm = l.matrix("D")?;
            let n = a.rows;
            if a.cols != n {
                return Err(l.domain("A must be square"));
            }
            if !(bm.rows == n && bm.cols == 1) && !(n == 0 && bm.data.is_empty()) {
                return Err(l.domain(format!("B must be {n}x1 (got {})", dims(&bm))));
            }
            if !(cm.rows == 1 && cm.cols == n) && !(n == 0 && cm.data.is_empty()) {
                return Err(l.domain(format!("C must be 1x{n} (got {})", dims(&cm))));
            }
            if !(dm.rows == 1 && dm.cols == 1) {
                return Err(l.domain(format!("D must be 1x1 (got {})", dims(&dm))));
            }
            let x0v = parse_value_in(l.raw("InitialCondition")?, l.ws)
                .map_err(|e| l.eval_err("InitialCondition", e))?;
            let x0 = match (x0v.as_scalar(), x0v.as_vector()) {
                (Some(s), _) => vec![s; n],
                (None, Some(v)) if v.len() == n => v,
                _ => return Err(l.domain("InitialCondition must be a scalar or have n elements")),
            };
            (
                IrBlockKind::StateSpace {
                    a,
                    b: bm.data,
                    c: cm.data,
                    d: dm.data[0],
                    x0,
                },
                cont,
            )
        }
        "UnitDelay" => (
            {
                let (x0, x0_vec) = l.initial_condition()?;
                IrBlockKind::UnitDelay { x0, x0_vec }
            },
            l.st()?,
        ),
        "Delay" => {
            if l.text("DelayLengthSource")? != "Dialog"
                || l.text("InitialConditionSource")? != "Dialog"
            {
                return Err(l.unsupported(
                    "Delay with a delay length or initial condition input port is not supported",
                ));
            }
            let len = l.scalar("DelayLength")?;
            if !(len.is_finite() && len >= 0.0 && len.fract() == 0.0) || len > 1e6 {
                return Err(l.domain("delay length must be a non-negative integer"));
            }
            let v = parse_value_in(l.raw("InitialCondition")?, l.ws)
                .map_err(|e| l.eval_err("InitialCondition", e))?;
            let Some(x0) = v.as_scalar() else {
                return Err(l.unsupported("vector initial conditions of Delay are not supported"));
            };
            if !x0.is_finite() {
                return Err(l.domain("InitialCondition must be finite"));
            }
            (
                IrBlockKind::Delay {
                    n: len as usize,
                    x0,
                },
                l.st()?,
            )
        }
        "DiscreteTransferFcn" => {
            let den = l.vector("Denominator")?;
            if den.first().is_none_or(|d| *d == 0.0) {
                return Err(l.domain("the leading denominator coefficient must not be zero"));
            }
            let (a, b, c, d) = tf_to_ss(&l.vector("Numerator")?, &den).map_err(|e| l.domain(e))?;
            let n = a.rows;
            let x0v = parse_value_in(l.raw("InitialStates")?, l.ws)
                .map_err(|e| l.eval_err("InitialStates", e))?;
            let x0 = match (x0v.as_scalar(), x0v.as_vector()) {
                (Some(s), _) => vec![s; n],
                (None, Some(v)) if v.len() == n => v,
                _ => {
                    return Err(Diagnostic::error(
                        E_DIMENSION,
                        format!(
                            "'{}': InitialStates must be a scalar or have {n} elements",
                            l.b.name
                        ),
                        l.loc.clone(),
                    ))
                }
            };
            (IrBlockKind::DiscreteTransferFcn { a, b, c, d, x0 }, l.st()?)
        }
        "DiscreteIntegrator" => {
            if l.text("IntegratorMethod")? != "Integration: Forward Euler" {
                return Err(l.unsupported("only 'Integration: Forward Euler' is supported yet"));
            }
            (
                {
                    let (x0, x0_vec) = l.initial_condition()?;
                    IrBlockKind::DiscreteIntegrator {
                        gain: l.scalar("gainval")?,
                        x0,
                        x0_vec,
                    }
                },
                l.st()?,
            )
        }
        "PIDController" => {
            if l.text("Form")? != "Parallel" {
                return Err(l.unsupported("only the Parallel PID form is supported yet"));
            }
            if l.text("TimeDomain")? != "Continuous-time" {
                return Err(l.unsupported("discrete-time PID is not supported yet"));
            }
            let (mut p, mut i, mut d, n) = (
                l.scalar("P")?,
                l.scalar("I")?,
                l.scalar("D")?,
                l.scalar("N")?,
            );
            if n <= 0.0 {
                return Err(l.domain("N must be positive"));
            }
            match l.text("Controller")? {
                "PI" => d = 0.0,
                "PD" => i = 0.0,
                "P" => {
                    i = 0.0;
                    d = 0.0
                }
                "I" => {
                    p = 0.0;
                    d = 0.0
                }
                _ => {}
            }
            (IrBlockKind::Pid { p, i, d, n }, cont)
        }
        "Sin" => {
            if l.text("SineType")? != "Time based" {
                return Err(l.unsupported("sample-based Sine Wave is not supported yet"));
            }
            if l.st()? != cont {
                return Err(l.unsupported("discrete Sine Wave is not supported yet"));
            }
            (
                IrBlockKind::SineWave {
                    amplitude: l.scalar("Amplitude")?,
                    bias: l.scalar("Bias")?,
                    frequency: l.scalar("Frequency")?,
                    phase: l.scalar("Phase")?,
                },
                cont,
            )
        }
        "Clock" => (IrBlockKind::Clock, cont),
        "DiscretePulseGenerator" => {
            if l.text("PulseType")? != "Time based" {
                return Err(l.unsupported("sample-based Pulse Generator is not supported yet"));
            }
            if l.text("TimeSource")? != "Use simulation time" {
                return Err(l.unsupported(
                    "Pulse Generator with an external time signal is not supported yet",
                ));
            }
            let period = l.scalar("Period")?;
            let width_percent = l.scalar("PulseWidth")?;
            let amplitude = l.scalar("Amplitude")?;
            let delay = l.scalar("PhaseDelay")?;
            if !(period.is_finite() && period > 0.0) {
                return Err(l.domain("period must be a positive finite number"));
            }
            if !(width_percent > 0.0 && width_percent < 100.0) {
                return Err(l.domain("pulse width must be between 0 and 100 percent (exclusive)"));
            }
            if !(amplitude.is_finite() && delay.is_finite()) {
                return Err(l.domain("amplitude and phase delay must be finite"));
            }
            (
                IrBlockKind::Pulse {
                    amplitude,
                    period,
                    width_percent,
                    delay,
                },
                cont,
            )
        }
        "RepeatingSequence" => {
            if l.b.params.contains_key("__repeating_unsupported_xml") {
                return Err(l.unsupported("unsupported Repeating Sequence masked XML"));
            }
            if l.b
                .params
                .get("OutDataTypeStr")
                .is_some_and(|v| v != "double")
            {
                return Err(l.unsupported("Repeating Sequence supports real double output only"));
            }
            if l.st()?.is_some_and(|st| Some(st) != cont) {
                return Err(
                    l.unsupported("Repeating Sequence supports continuous sample time only")
                );
            }
            let times = l.vector("rep_seq_t")?;
            let values = l.vector("rep_seq_y")?;
            if times.len() < 2
                || times.len() != values.len()
                || times[0] != 0.0
                || !times.iter().chain(&values).all(|v| v.is_finite())
                || times.windows(2).any(|w| w[0] >= w[1])
            {
                return Err(l.domain("Repeating Sequence requires equal finite vectors with at least two values, strictly increasing times starting at zero"));
            }
            (
                IrBlockKind::RepeatingSequence {
                    times,
                    values,
                    knots: Vec::new(),
                },
                cont,
            )
        }
        "Ramp" => {
            let (slope, start, x0) = (
                l.scalar("slope")?,
                l.scalar("start")?,
                l.scalar("InitialOutput")?,
            );
            if !(slope.is_finite() && start.is_finite() && x0.is_finite()) {
                return Err(l.domain("slope, start time and initial output must be finite"));
            }
            (IrBlockKind::Ramp { slope, start, x0 }, cont)
        }
        other => {
            return Err(Diagnostic::error(
                E_UNSUPPORTED_BLOCK,
                format!("block type '{other}' is not supported by the code generator yet"),
                l.loc.clone(),
            ))
        }
    };
    Ok(Lowered {
        kind,
        sample_time: st,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::ids::BlockId;

    fn block(sid: u32, name: &str, block_type: &str, params: &[(&str, &str)]) -> Block {
        Block {
            sid: BlockId(sid),
            name: name.into(),
            block_type: block_type.into(),
            position: sim_core::geom::Rect::new(0.0, 0.0, 30.0, 30.0),
            orientation: sim_core::model::Orientation::Right,
            params: params
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            system: None,
        }
    }

    #[test]
    fn parse_sample_time_cases() {
        assert_eq!(parse_sample_time("-1").unwrap(), None);
        assert_eq!(
            parse_sample_time("0").unwrap(),
            Some(SampleTime::Continuous)
        );
        assert_eq!(
            parse_sample_time("inf").unwrap(),
            Some(SampleTime::Constant)
        );
        assert_eq!(
            parse_sample_time("Inf").unwrap(),
            Some(SampleTime::Constant)
        );
        assert_eq!(
            parse_sample_time("0.1").unwrap(),
            Some(SampleTime::Discrete {
                period: 0.1,
                offset: 0.0
            })
        );
        assert_eq!(
            parse_sample_time("[0.5, 0.1]").unwrap(),
            Some(SampleTime::Discrete {
                period: 0.5,
                offset: 0.1
            })
        );

        // Invalid cases
        assert!(parse_sample_time("-2").is_err());
        assert!(parse_sample_time("[1, 1]").is_err());
        assert!(parse_sample_time("x").is_err());
    }

    #[test]
    fn direct_feedthrough_checks() {
        assert!(IrBlockKind::Gain { gain: 1.0 }.direct_feedthrough());
        assert!(IrBlockKind::Sum { signs: vec![1, -1] }.direct_feedthrough());
        assert!(IrBlockKind::Scope.direct_feedthrough());
        assert!(IrBlockKind::Outport { port: 1 }.direct_feedthrough());
        assert!(!IrBlockKind::Constant { value: 1.0 }.direct_feedthrough());
        assert!(!IrBlockKind::Step {
            time: 1.0,
            before: 0.0,
            after: 1.0
        }
        .direct_feedthrough());
    }

    #[test]
    fn lower_mvp_blocks() {
        let root = SystemPath::root();

        // Constant
        let b = block(
            1,
            "Const",
            "Constant",
            &[("Value", "2.5"), ("SampleTime", "inf")],
        );
        let l = lower_block(&b, true, &root).unwrap();
        assert_eq!(l.kind, IrBlockKind::Constant { value: 2.5 });
        assert_eq!(l.sample_time, Some(SampleTime::Constant));

        // Step
        let b = block(
            2,
            "Step",
            "Step",
            &[
                ("Time", "1"),
                ("Before", "0"),
                ("After", "2"),
                ("SampleTime", "0"),
            ],
        );
        let l = lower_block(&b, true, &root).unwrap();
        assert_eq!(
            l.kind,
            IrBlockKind::Step {
                time: 1.0,
                before: 0.0,
                after: 2.0
            }
        );
        assert_eq!(l.sample_time, Some(SampleTime::Continuous));

        // Gain scalar and expr
        let b = block(3, "Gain", "Gain", &[("Gain", "3"), ("SampleTime", "-1")]);
        let l = lower_block(&b, true, &root).unwrap();
        assert_eq!(l.kind, IrBlockKind::Gain { gain: 3.0 });
        assert_eq!(l.sample_time, None);

        let b = block(
            4,
            "GainPi",
            "Gain",
            &[("Gain", "2*pi"), ("SampleTime", "-1")],
        );
        let l = lower_block(&b, true, &root).unwrap();
        let IrBlockKind::Gain { gain } = l.kind else {
            panic!()
        };
        assert!((gain - 2.0 * std::f64::consts::PI).abs() < 1e-12);

        // Sum signs
        let b = block(5, "Sum1", "Sum", &[("Inputs", "|+-")]);
        let l = lower_block(&b, true, &root).unwrap();
        assert_eq!(l.kind, IrBlockKind::Sum { signs: vec![1, -1] });

        let b = block(6, "Sum2", "Sum", &[("Inputs", "+-+")]);
        let l = lower_block(&b, true, &root).unwrap();
        assert_eq!(
            l.kind,
            IrBlockKind::Sum {
                signs: vec![1, -1, 1]
            }
        );

        let b = block(7, "Sum3", "Sum", &[("Inputs", "3")]);
        let l = lower_block(&b, true, &root).unwrap();
        assert_eq!(
            l.kind,
            IrBlockKind::Sum {
                signs: vec![1, 1, 1]
            }
        );

        // Scope
        let b = block(8, "Scope", "Scope", &[]);
        let l = lower_block(&b, true, &root).unwrap();
        assert_eq!(l.kind, IrBlockKind::Scope);
        assert_eq!(l.sample_time, None);

        let b = block(9, "Ground", "Ground", &[]);
        let l = lower_block(&b, true, &root).unwrap();
        assert_eq!(l.kind, IrBlockKind::Constant { value: 0.0 });
        assert_eq!(l.sample_time, Some(SampleTime::Constant));

        let b = block(10, "Terminator", "Terminator", &[]);
        let l = lower_block(&b, true, &root).unwrap();
        assert_eq!(l.kind, IrBlockKind::Terminator);
        assert!(l.kind.direct_feedthrough());

        // Outport root
        let b = block(9, "Out1", "Outport", &[("Port", "2")]);
        let l = lower_block(&b, true, &root).unwrap();
        assert_eq!(l.kind, IrBlockKind::Outport { port: 2 });
    }

    #[test]
    fn lower_abnormal_cases() {
        let root = SystemPath::root();

        // Unknown identifier in Gain
        let b = block(1, "Gain", "Gain", &[("Gain", "K")]);
        let err = lower_block(&b, true, &root).unwrap_err();
        assert_eq!(err.code, E_PARAM_EVAL);
        assert!(err.message.contains("unknown identifier 'K'"));
        assert_eq!(err.location.block, Some(BlockId(1)));

        // Matrix gain (vector gains are supported since #161)
        let b = block(2, "Gain", "Gain", &[("Gain", "[1 2; 3 4]")]);
        let err = lower_block(&b, true, &root).unwrap_err();
        assert_eq!(err.code, E_UNSUPPORTED_FEATURE);
        assert!(err.message.contains("matrix signals are not supported"));

        // Missing param in Gain
        let b = block(3, "Gain", "Gain", &[]);
        let err = lower_block(&b, true, &root).unwrap_err();
        assert_eq!(err.code, E_PARAM_EVAL);
        assert!(err.message.contains("is missing"));

        // Inport root unsupported
        let b = block(4, "In1", "Inport", &[("Port", "1")]);
        let err = lower_block(&b, true, &root).unwrap_err();
        assert_eq!(err.code, E_UNSUPPORTED_FEATURE);

        // Unsupported block type
        let b = block(5, "Unknown", "NoSuchBlock", &[]);
        let err = lower_block(&b, true, &root).unwrap_err();
        assert_eq!(err.code, E_UNSUPPORTED_BLOCK);
    }
}
