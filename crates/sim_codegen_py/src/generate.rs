//! SimIr → Python source (DES-04 §2).
use crate::emit::{py_comment, py_float, py_matrix, py_str, py_vector, PyWriter};
use crate::runtime::RUNTIME_FORMAT1;
use crate::{CodegenError, CodegenOptions, GeneratedCode};
use sim_ir::naming::script_file_name;
use sim_ir::{
    DtcConv, IrBlock, IrBlockKind, LogicOp, MathOp, RelOp, SignalId, SimIr, SqrtOp, TrigOp,
};
use std::collections::BTreeMap;

type R<T> = Result<T, CodegenError>;

struct Ctx<'a> {
    names: BTreeMap<SignalId, &'a str>,
    widths: BTreeMap<SignalId, usize>,
}

impl Ctx<'_> {
    /// Width of input `i` (1 when unconnected).
    fn in_w(&self, b: &IrBlock, i: usize) -> usize {
        b.inputs
            .get(i)
            .copied()
            .flatten()
            .and_then(|s| self.widths.get(&s).copied())
            .unwrap_or(1)
    }
    /// True when the block's output or any input is a vector (#162).
    fn is_vector(&self, b: &IrBlock) -> bool {
        b.width > 1 || (0..b.inputs.len()).any(|i| self.in_w(b, i) > 1)
    }
    /// Input variable (or 0.0) inside compute_outputs.
    fn u(&self, b: &IrBlock, i: usize) -> String {
        b.inputs
            .get(i)
            .copied()
            .flatten()
            .and_then(|s| self.names.get(&s))
            .map(|n| n.to_string())
            // `generate` checked that every input signal is declared, so only an
            // unconnected input (`None`) reaches this default.
            .unwrap_or_else(|| "0.0".into())
    }
    /// Input as y["..."] (or 0.0) in derivatives/updates.
    fn uy(&self, b: &IrBlock, i: usize) -> String {
        b.inputs
            .get(i)
            .copied()
            .flatten()
            .and_then(|s| self.names.get(&s))
            .map(|n| format!("y[\"{n}\"]"))
            // See `u`: declared-ness was checked up front.
            .unwrap_or_else(|| "0.0".into())
    }
}

fn params(w: &mut PyWriter, b: &IrBlock) -> R<()> {
    let vb = b.var_base.to_uppercase();
    let mut items: Vec<(&str, String)> = vec![];
    match &b.kind {
        IrBlockKind::Constant { value } => items.push(("VALUE", py_float(*value)?)),
        IrBlockKind::ConstantVector { values } => items.push(("VALUE", py_vector(values)?)),
        IrBlockKind::GainVector { gains } => items.push(("GAIN", py_vector(gains)?)),
        IrBlockKind::Step {
            time,
            before,
            after,
        } => {
            items.push(("TIME", py_float(*time)?));
            items.push(("BEFORE", py_float(*before)?));
            items.push(("AFTER", py_float(*after)?));
        }
        IrBlockKind::Gain { gain } => items.push(("GAIN", py_float(*gain)?)),
        IrBlockKind::Bias { bias } => items.push(("BIAS", py_float(*bias)?)),
        IrBlockKind::Saturate { upper, lower } => {
            items.push(("UPPER_LIMIT", py_float(*upper)?));
            items.push(("LOWER_LIMIT", py_float(*lower)?));
        }
        IrBlockKind::Switch { threshold, .. } => items.push(("THRESHOLD", py_float(*threshold)?)),
        IrBlockKind::Relay {
            on_switch,
            off_switch,
            on_output,
            off_output,
        } => {
            items.push(("ON_SWITCH", py_float(*on_switch)?));
            items.push(("OFF_SWITCH", py_float(*off_switch)?));
            items.push(("ON_OUTPUT", py_float(*on_output)?));
            items.push(("OFF_OUTPUT", py_float(*off_output)?));
        }
        IrBlockKind::TransportDelay {
            delay,
            initial,
            initial_vec,
        } => {
            items.push(("DELAY", py_float(*delay)?));
            let init = match initial_vec {
                Some(v) => py_vector(v)?,
                None if b.width > 1 => format!("np.full({}, {})", b.width, py_float(*initial)?),
                None => py_float(*initial)?,
            };
            items.push(("INITIAL_OUTPUT", init));
        }
        IrBlockKind::DeadZone { lower, upper } => {
            items.push(("LOWER_VALUE", py_float(*lower)?));
            items.push(("UPPER_VALUE", py_float(*upper)?));
        }
        IrBlockKind::Integrator { x0, x0_vec } => {
            items.push(("INITIAL_CONDITION", initial_condition(*x0, x0_vec)?))
        }
        IrBlockKind::TransferFcn { a, b: bv, c, d } => {
            if a.rows > 0 {
                items.push(("A", py_matrix(a)?));
                items.push(("B", py_vector(bv)?));
                items.push(("C", py_vector(c)?));
            }
            items.push(("D", py_float(*d)?));
        }
        IrBlockKind::StateSpace { a, b: bv, c, d, x0 } => {
            if a.rows > 0 {
                items.push(("A", py_matrix(a)?));
                items.push(("B", py_vector(bv)?));
                items.push(("C", py_vector(c)?));
            }
            items.push(("D", py_float(*d)?));
            items.push(("X0", py_vector(x0)?));
        }
        IrBlockKind::UnitDelay { x0, x0_vec } => {
            items.push(("INITIAL_CONDITION", initial_condition(*x0, x0_vec)?));
            items.push(("SAMPLE_TIME", period(b)?));
        }
        IrBlockKind::DiscreteIntegrator { gain, x0, x0_vec } => {
            items.push(("GAIN_VALUE", py_float(*gain)?));
            items.push(("INITIAL_CONDITION", initial_condition(*x0, x0_vec)?));
            items.push(("SAMPLE_TIME", period(b)?));
        }
        IrBlockKind::Pid { p, i, d, n } => {
            items.push(("P", py_float(*p)?));
            items.push(("I", py_float(*i)?));
            items.push(("D", py_float(*d)?));
            items.push(("N", py_float(*n)?));
        }
        IrBlockKind::ZeroOrderHold => {
            if let sim_ir::SampleTime::Discrete { period, offset } = b.sample_time {
                items.push(("PERIOD", py_float(period)?));
                items.push(("OFFSET", py_float(offset)?));
            }
        }
        IrBlockKind::SineWave {
            amplitude,
            bias,
            frequency,
            phase,
        } => {
            items.push(("AMPLITUDE", py_float(*amplitude)?));
            items.push(("BIAS", py_float(*bias)?));
            items.push(("FREQUENCY", py_float(*frequency)?));
            items.push(("PHASE", py_float(*phase)?));
        }
        IrBlockKind::Pulse {
            amplitude,
            period,
            width_percent,
            delay,
        } => {
            items.push(("AMPLITUDE", py_float(*amplitude)?));
            items.push(("PERIOD", py_str(&period.to_string())));
            items.push(("WIDTH_PERCENT", py_str(&width_percent.to_string())));
            items.push(("DELAY", py_str(&delay.to_string())));
        }
        IrBlockKind::Delay { x0, .. } => items.push(("INITIAL_CONDITION", py_float(*x0)?)),
        IrBlockKind::DiscreteTransferFcn { a, b: bv, c, d, x0 } => {
            if a.rows > 0 {
                items.push(("A", py_matrix(a)?));
                items.push(("B", py_vector(bv)?));
                items.push(("C", py_vector(c)?));
            }
            items.push(("D", py_float(*d)?));
            if a.rows > 0 {
                items.push(("X0", py_vector(x0)?));
            }
        }
        IrBlockKind::FromWorkspace {
            times,
            values,
            hold_final,
        } => {
            items.push(("TIMES", py_list(times)?));
            items.push(("VALUES", py_list(values)?));
            items.push((
                "HOLD_FINAL",
                if *hold_final {
                    "True".into()
                } else {
                    "False".into()
                },
            ));
        }
        IrBlockKind::Lookup1D { bp, table, .. } => {
            items.push(("BP", py_list(bp)?));
            items.push(("TABLE", py_list(table)?));
        }
        IrBlockKind::RepeatingSequence { values, knots, .. } => {
            items.push(("VALUES", py_list(values)?));
            let knot_times = knots.iter().map(|(time, _)| *time).collect::<Vec<_>>();
            let knot_keys = knots.iter().map(|(_, key)| py_str(key)).collect::<Vec<_>>();
            items.push(("KNOTS", py_list(&knot_times)?));
            items.push(("KNOT_KEYS", format!("[{}]", knot_keys.join(", "))));
        }
        IrBlockKind::Ramp { slope, start, x0 } => {
            items.push(("SLOPE", py_float(*slope)?));
            items.push(("START", py_float(*start)?));
            items.push(("X0", py_float(*x0)?));
        }
        _ => {}
    }
    if items.is_empty() {
        return Ok(());
    }
    w.line(&format!("# {} (SID {})", py_comment(&b.name), b.sid.0));
    for (k, v) in items {
        w.line(&format!("{vb}_{k} = {v}"));
    }
    Ok(())
}

/// A scalar initial condition as a float, a vector one as an array (#162).
/// Call that updates a Relay's mode at major time steps and returns it (#236).
fn relay_mode(c: &Ctx, b: &IrBlock) -> String {
    let vb = b.var_base.to_uppercase();
    format!(
        "_relay_mode({vb}_MODE, {}, major, {vb}_ON_SWITCH, {vb}_OFF_SWITCH)",
        c.u(b, 0)
    )
}

/// True for blocks whose memory lives outside `x` and `d`: Relay modes (#236) and
/// Transport Delay histories (#237).
fn has_block_memory(b: &IrBlock) -> bool {
    match &b.kind {
        IrBlockKind::Relay { .. } => true,
        IrBlockKind::TransportDelay { delay, .. } => *delay > 0.0,
        _ => false,
    }
}

/// Pulse evaluation, emitted only when used.
const PULSE_HELPER: &str = r#"def _pulse_high(t, delay, period, width_percent, initial_high, transitions):
    """Use the compiled pulse transitions, never approximate a future edge."""
    if START_TIME <= t <= STOP_TIME:
        from bisect import bisect_right

        return initial_high != (bisect_right(transitions, t) % 2 == 1)
    # Direct callers outside the configured horizon have no scheduled edges.
    # Evaluate their decimal time against the exact mathematical phase.
    from fractions import Fraction

    q = Fraction(str(t))
    origin = Fraction(delay)
    step = Fraction(period)
    high = step * Fraction(width_percent) / 100
    return q >= origin and (q - origin) % step < high
"#;

/// Exact affine interpolation over canonical knots, sharing the runtime endpoint map.
const REPEATING_HELPER: &str = r#"# One scheduler endpoint map; the delay helper, when emitted, owns the same dict.
_REPEATING_TIME_KEYS = globals().setdefault("_DELAY_TIME_KEYS", {})


def _repeating_sequence(t, t_seg, knots, knot_keys, values):
    """Right-continuous exposed reset, left limit at the previous solver segment end."""
    from bisect import bisect_right
    from fractions import Fraction

    if not START_TIME <= t_seg <= t <= STOP_TIME:
        raise ValueError("Repeating Sequence requested outside its compiled horizon")
    i = bisect_right(knots, t_seg) - 1
    j = i % (len(values) - 1)
    a = values[j]
    if t == knots[i]:
        return a
    b = values[j + 1]
    if i + 1 >= len(knots) or t > knots[i + 1]:
        raise ValueError("Repeating Sequence evaluation crossed a scheduled knot")
    if t == knots[i + 1]:
        return b
    if a == b:
        return a
    # Major and solver endpoint times have an exact scheduler key. Direct
    # output calls recover that same identity from the scheduler; arbitrary
    # interior solver stages use the exact binary64 value actually evaluated.
    time_key = _REPEATING_TIME_KEYS.get(t)
    if time_key is None and not _REPEATING_TIME_KEYS and t == t_seg:
        points = major_time_points(t, exact=True)
        if points:
            time_key = points[0][3]
    if time_key is None:
        time_key = Fraction(float(t))
    left, right = Fraction(knot_keys[i]), Fraction(knot_keys[i + 1])
    if not left < time_key < right:
        raise ValueError("Repeating Sequence evaluation crossed an exact knot")
    q = (time_key - left) / (right - left)
    return float((1 - q) * Fraction(a) + q * Fraction(b))
"#;

/// Relay mode update (#236), emitted only when used.
const RELAY_HELPER: &str = r#"def _relay_mode(mode, u, major, on_switch, off_switch):
    """Relay on/off mode: changed only at major time steps, held during solver stages."""
    if major:
        u = np.asarray(u, dtype=float)
        mode[:] = np.where(u >= on_switch, True, np.where(u <= off_switch, False, mode))
    return mode"#;

/// Transport Delay history (#237), emitted only when used.
const TRANSPORT_DELAY_HELPER: &str = r#"import bisect
from fractions import Fraction

# Runtime fills this with just the two current segment endpoint identities.
_DELAY_TIME_KEYS = {}


def _delay_time(t):
    if _DELAY_TIME_KEYS:
        key = _DELAY_TIME_KEYS.get(t)
        if key is not None:
            return key
    elif START_TIME <= t <= STOP_TIME:
        # Direct callers do not have a current solver segment. The single-time
        # scheduler lookup is bounded and preserves the exact emitted tick.
        points = major_time_points(t, exact=True)
        if points:
            return points[0][3]
    # An unscheduled solver-stage time is the actual emitted float, expressed
    # as a shortest round-trip decimal without a broad time tolerance.
    return Fraction(str(t))


def _delay_duration(delay):
    # A duration is not a scheduler instant. Use the compiler's decimal
    # parameter identity, never the current segment's time keys.
    decimals = globals().get("SCHEDULE_TIME_DECIMALS", {})
    return Fraction(decimals.get(delay, str(delay)))


def _transport_delay(history, t, delay, initial):
    """Input at t - delay, interpolated linearly between recorded major time steps."""
    times, values = history
    tq = _delay_time(t) - _delay_duration(delay)
    if not times or tq < times[0]:
        return initial
    i = bisect.bisect_right(times, tq) - 1
    if i + 1 == len(times) or tq == times[i]:
        return values[i]
    w = float((tq - times[i]) / (times[i + 1] - times[i]))
    return values[i] + w * (values[i + 1] - values[i])


def _transport_delay_record(history, t, delay, u):
    """Record the input of a major time step and drop samples older than needed."""
    times, values = history
    t = _delay_time(t)
    if times and t < times[-1]:
        raise SimulationError("transport delay history time moved backwards")
    if times and t == times[-1]:
        values[-1] = u
    else:
        times.append(t)
        values.append(u)
    k = bisect.bisect_right(times, t - _delay_duration(delay)) - 1
    if k > 1024:
        del times[:k]
        del values[:k]"#;

fn initial_condition(x0: f64, x0_vec: &Option<Vec<f64>>) -> R<String> {
    match x0_vec {
        Some(v) => py_vector(v),
        None => py_float(x0),
    }
}

/// Initial state entries of an element-wise state block (#162).
fn initial_entries(b: &IrBlock, vb: &str) -> Vec<String> {
    if b.kind.initial_width() > 1 {
        vec![format!("*{vb}_INITIAL_CONDITION")]
    } else {
        std::iter::repeat_n(format!("{vb}_INITIAL_CONDITION"), b.width.max(1)).collect()
    }
}

/// MinMax of one vector is a scalar reduction; with multiple inputs it is
/// element-wise, with scalar expansion. fmin/fmax ignore NaN unless every
/// corresponding input is NaN (MathWorks MinMax, R2026b).
fn minmax_expr(c: &Ctx, b: &IrBlock, is_max: bool, inputs: u32) -> String {
    let op = if is_max { "fmax" } else { "fmin" };
    let expr = if inputs <= 1 {
        if c.in_w(b, 0) <= 1 {
            return c.u(b, 0);
        }
        format!("np.{op}.reduce({})", c.u(b, 0))
    } else {
        let args: Vec<String> = (0..inputs as usize).map(|i| c.u(b, i)).collect();
        format!(
            "np.{op}.reduce(np.broadcast_arrays({}), axis=0)",
            args.join(", ")
        )
    };
    if b.width <= 1 {
        format!("float({expr})")
    } else {
        expr
    }
}

/// Exact real-double square-root operations. NumPy follows IEEE arithmetic:
/// negative real sqrt gives NaN, and reciprocal sqrt of zero gives infinity.
/// Keep the scalar contract as a Python float and the vector shape unchanged.
fn sqrt_expr(c: &Ctx, b: &IrBlock, op: SqrtOp) -> String {
    let u = c.u(b, 0);
    let expr = match op {
        SqrtOp::Sqrt => format!("np.sqrt({u})"),
        SqrtOp::SignedSqrt => format!("np.copysign(np.sqrt(np.abs({u})), {u})"),
        SqrtOp::RSqrt => format!("np.divide(1.0, np.sqrt({u}))"),
    };
    if b.width <= 1 {
        format!("float({expr})")
    } else {
        expr
    }
}

/// Output expression for a block with vector signals (#162), or none when the
/// scalar expression already works element-wise through NumPy broadcasting.
fn vector_expr(c: &Ctx, b: &IrBlock) -> R<Option<String>> {
    let vb = b.var_base.to_uppercase();
    let unsupported = || CodegenError::UnsupportedBlock {
        name: b.name.clone(),
        block_type: b.block_type.clone(),
    };
    let slice = |r: &Option<std::ops::Range<usize>>, arr: &str| -> R<String> {
        r.as_ref()
            .map(|r| format!("{arr}[{}:{}].copy()", r.start, r.end))
            .ok_or_else(|| CodegenError::Internal(format!("'{}' has no state", b.name)))
    };
    Ok(match &b.kind {
        IrBlockKind::ConstantVector { .. } => Some(format!("{vb}_VALUE")),
        IrBlockKind::GainVector { .. } => Some(format!("{vb}_GAIN * {}", c.u(b, 0))),
        IrBlockKind::Gain { .. } | IrBlockKind::Bias { .. } => None,
        IrBlockKind::Sum { signs } if signs.len() == 1 => {
            let s = format!("float(np.sum({}))", c.u(b, 0));
            Some(if signs[0] > 0 { s } else { format!("-{s}") })
        }
        IrBlockKind::Product { ops } if ops.len() == 1 => {
            let s = format!("float(np.prod({}))", c.u(b, 0));
            Some(if ops[0] == '*' {
                s
            } else {
                format!("1.0 / {s}")
            })
        }
        IrBlockKind::Sum { .. } | IrBlockKind::Product { .. } => None,
        IrBlockKind::Abs => Some(format!("np.abs({})", c.u(b, 0))),
        IrBlockKind::Sqrt { op } => Some(sqrt_expr(c, b, *op)),
        IrBlockKind::MinMax { is_max, inputs } => Some(minmax_expr(c, b, *is_max, *inputs)),
        IrBlockKind::Saturate { .. } => Some(format!(
            "np.clip({}, {vb}_LOWER_LIMIT, {vb}_UPPER_LIMIT)",
            c.u(b, 0)
        )),
        IrBlockKind::Switch { criteria, .. } => {
            let cond = match criteria {
                0 => format!("{} >= {vb}_THRESHOLD", c.u(b, 1)),
                1 => format!("{} > {vb}_THRESHOLD", c.u(b, 1)),
                _ => format!("{} != 0.0", c.u(b, 1)),
            };
            Some(format!("np.where({cond}, {}, {})", c.u(b, 0), c.u(b, 2)))
        }
        IrBlockKind::Relay { .. } => Some(format!(
            "np.where({}, {vb}_ON_OUTPUT, {vb}_OFF_OUTPUT)",
            relay_mode(c, b)
        )),
        IrBlockKind::TransportDelay { delay, .. } if *delay == 0.0 => {
            Some(format!("np.array({}, dtype=float)", c.u(b, 0)))
        }
        IrBlockKind::TransportDelay { .. } => Some(format!(
            "np.array(_transport_delay({vb}_HISTORY, t, {vb}_DELAY, {vb}_INITIAL_OUTPUT), dtype=float)"
        )),
        IrBlockKind::Integrator { .. } => Some(slice(&b.cont_state, "x")?),
        IrBlockKind::UnitDelay { .. } | IrBlockKind::DiscreteIntegrator { .. } => {
            Some(slice(&b.disc_state, "d")?)
        }
        IrBlockKind::Scope
        | IrBlockKind::Display
        | IrBlockKind::Assertion { .. }
        | IrBlockKind::ToWorkspace { .. }
        | IrBlockKind::Terminator
        | IrBlockKind::Outport { .. } => None,
        _ => return Err(unsupported()),
    })
}

/// Mux output (#163): the inputs joined into one array, a scalar when it has one element.
fn mux_expr(c: &Ctx, b: &IrBlock, widths: &[usize]) -> String {
    if b.width <= 1 && widths.len() <= 1 {
        return c.u(b, 0);
    }
    let parts: Vec<String> = widths
        .iter()
        .enumerate()
        .map(|(i, w)| match b.inputs.get(i).copied().flatten() {
            Some(_) => format!("np.atleast_1d({})", c.u(b, i)),
            None => format!("np.zeros({w})"),
        })
        .collect();
    format!("np.concatenate([{}])", parts.join(", "))
}

/// Demux outputs (#163): one expression per output, slicing input 1.
fn demux_exprs(c: &Ctx, b: &IrBlock, widths: &[usize]) -> Vec<String> {
    let u = c.u(b, 0);
    if c.in_w(b, 0) <= 1 {
        return widths.iter().map(|_| u.clone()).collect();
    }
    let mut start = 0;
    widths
        .iter()
        .map(|w| {
            let e = if *w <= 1 {
                format!("float({u}[{start}])")
            } else {
                format!("{u}[{start}:{}].copy()", start + w)
            };
            start += w;
            e
        })
        .collect()
}

/// Writes `zero_crossing_signals` (#165): one quantity per zero crossing, whose sign
/// changes the solver locates.
fn zero_crossing_signals(w: &mut PyWriter, c: &Ctx, ir: &SimIr, zoh: bool) -> R<()> {
    w.line("def zero_crossing_signals(t, x, d, t_seg):");
    w.indent();
    w.line(
        "\"\"\"Return the zero-crossing quantities (sign changes are located by the solver).\"\"\"",
    );
    w.line(if zoh {
        "y = _compute_outputs(t, x, d, t_seg, False)"
    } else {
        "y = compute_outputs(t, x, d, t_seg)"
    });
    w.line("return [");
    for zc in &ir.zero_crossings {
        let b = ir
            .blocks
            .iter()
            .find(|b| b.sid == zc.block_sid)
            .ok_or_else(|| {
                CodegenError::Internal(format!("zero crossing of unknown block {:?}", zc.block_sid))
            })?;
        let vb = b.var_base.to_uppercase();
        let expr = match (&b.kind, zc.index) {
            (IrBlockKind::Saturate { .. }, 0) => format!("{} - {vb}_UPPER_LIMIT", c.uy(b, 0)),
            (IrBlockKind::Saturate { .. }, _) => format!("{} - {vb}_LOWER_LIMIT", c.uy(b, 0)),
            (
                IrBlockKind::Switch {
                    criteria: 0 | 1, ..
                },
                _,
            ) => {
                format!("{} - {vb}_THRESHOLD", c.uy(b, 1))
            }
            (IrBlockKind::Switch { .. }, _) | (IrBlockKind::Abs, _) => {
                let i = usize::from(matches!(b.kind, IrBlockKind::Switch { .. }));
                c.uy(b, i)
            }
            _ => {
                return Err(CodegenError::Internal(format!(
                    "'{}' has no zero crossing {}",
                    b.name, zc.index
                )))
            }
        };
        w.line(&format!(
            "    {expr},  # {} (SID {})",
            py_comment(&b.name),
            b.sid.0
        ));
    }
    w.line("]");
    w.dedent();
    w.blank();
    w.blank();
    Ok(())
}

/// Integer conversion of Data Type Conversion (#172), emitted only when used.
const TO_INT_HELPER: &str = r#"def _to_int(v, bits, signed, mode, saturate):
    """Round v to an integer type of the given width; the result stays a float."""
    lo = -(2 ** (bits - 1)) if signed else 0
    hi = lo + 2 ** bits - 1
    if math.isnan(v):
        return 0.0
    if math.isinf(v):
        return float(hi if v > 0 else lo)
    if mode == "floor":
        r = math.floor(v)
    elif mode == "ceiling":
        r = math.ceil(v)
    elif mode in ("nearest", "round"):
        # Compare the signed fractional part before rounding; adding 0.5 to
        # v can round a representable value just below a tie across the boundary.
        frac, _ = math.modf(v)
        r = math.trunc(v)
        if frac >= 0.5:
            r += 1
        elif frac < -0.5 or (mode == "round" and frac == -0.5):
            r -= 1
    elif mode == "convergent":
        r = round(v)
    else:
        r = math.trunc(v)
    if saturate:
        return float(min(max(r, lo), hi))
    return float((r - lo) % (2 ** bits) + lo)"#;

/// Shared cached exact affine coefficients for finite scalar sample segments.
const AFFINE_HELPER: &str = r#"from fractions import Fraction
from functools import lru_cache


@lru_cache(maxsize=4096)
def _affine_coefficients(x0, x1, y0, y1):
    """Cache exact affine coefficients of a binary64 sample segment."""
    start = Fraction(x0)
    first = Fraction(y0)
    slope = (Fraction(y1) - first) / (Fraction(x1) - start)
    intercept = first - slope * start
    denominator = math.lcm(slope.denominator, intercept.denominator)
    a = slope.numerator * (denominator // slope.denominator)
    b = intercept.numerator * (denominator // intercept.denominator)
    return a, b, denominator


def _affine_value(u, x0, x1, y0, y1):
    """Evaluate (a*u+b)/c exactly, then round the integer ratio once."""
    a, b, c = _affine_coefficients(x0, x1, y0, y1)
    n, d = u.as_integer_ratio()
    numerator = a * n + b * d
    try:
        # Fraction.__float__ uses this same long-integer true division.
        # No float intermediate or per-query rational reduction is needed.
        return numerator / (c * d)
    except OverflowError:
        return -math.inf if numerator < 0 else math.inf"#;

/// 1-D table lookup of Lookup_n-D (#173, #340), emitted only when used.
const LOOKUP1D_HELPER: &str = r#"import bisect


@lru_cache(maxsize=4096)
def _lookup1d_upper_threshold(x0, x1):
    """Least binary64 value at or above the exact midpoint."""
    exact = (Fraction(x0) + Fraction(x1)) / 2
    rounded = float(exact)
    return math.nextafter(rounded, math.inf) if Fraction(rounded) < exact else rounded


def _lookup1d_linear(u, x0, x1, y0, y1):
    if not math.isfinite(u):
        # Retain the existing non-finite input policy; the exact affine
        # contract below is for finite scalar binary64 values.
        return y0 + (u - x0) * (y1 - y0) / (x1 - x0)
    if u == x0:
        return y0
    if u == x1:
        return y1
    if y0 == y1:
        # An exact rational zero away from a knot rounds to +0.0.
        # Do not change the stored sign at an exact table knot.
        return 0.0 if y0 == 0.0 else y0
    # A genuinely out-of-range result retains its signed infinity.
    return _affine_value(u, x0, x1, y0, y1)


def _lookup1d(u, bp, table, interp, extrap):
    """1-D table lookup with Simulink's interpolation and extrapolation rules."""
    u = float(u)
    if math.isnan(u):
        return math.nan
    n = len(bp)
    if u < bp[0] or u > bp[-1]:
        if extrap == "linear" and interp == "linear":
            i = 0 if u < bp[0] else n - 2
            return _lookup1d_linear(u, bp[i], bp[i + 1], table[i], table[i + 1])
        return table[0] if u < bp[0] else table[-1]
    if u == bp[-1]:
        return table[-1]
    i = bisect.bisect_right(bp, u) - 1
    if u == bp[i] or interp == "flat":
        return table[i]
    if interp == "nearest":
        return table[i + 1] if u >= _lookup1d_upper_threshold(bp[i], bp[i + 1]) else table[i]
    if interp == "above":
        return table[i + 1]
    return _lookup1d_linear(u, bp[i], bp[i + 1], table[i], table[i + 1])"#;

/// Continuous finite scalar From Workspace table, emitted only when used.
const FROM_WORKSPACE_HELPER: &str = r#"from bisect import bisect_right


def _from_workspace(t, times, values, hold_final, block):
    """Linear interpolation and endpoint extrapolation of numeric data."""
    t = float(t)
    if not math.isfinite(t):
        raise SimulationError(f"From Workspace {block}: non-finite time")
    if t >= times[-1] and (hold_final or t == times[-1]):
        return values[-1]
    i = min(max(bisect_right(times, t) - 1, 0), len(times) - 2)
    if t == times[i] or values[i] == values[i + 1]:
        return values[i]
    # Independent rounded weights lose near-endpoint and subnormal values.
    # Compute the affine expression on exact binary64 rationals and round
    # once. Cache only scalar segment coefficients, with a bounded size.
    out = _affine_value(t, times[i], times[i + 1], values[i], values[i + 1])
    if not math.isfinite(out):
        raise SimulationError(f"From Workspace {block}: result outside finite double range")
    return out"#;

fn period(b: &IrBlock) -> R<String> {
    match b.sample_time {
        sim_ir::SampleTime::Discrete { period, .. } => py_float(period),
        _ => Ok("0.0".into()),
    }
}

/// Builds a block's Python output expression, or none for blocks without outputs.
fn output_expr(c: &Ctx, b: &IrBlock) -> R<Option<String>> {
    if let IrBlockKind::Selector { indices, .. } = &b.kind {
        let input = c.u(b, 0);
        let expr = match indices.as_slice() {
            [index] => format!("float(np.atleast_1d({input})[{index}])"),
            [] => {
                return Err(CodegenError::Internal(format!(
                    "Selector '{}' has no indices",
                    b.name
                )))
            }
            _ => format!("np.atleast_1d({input})[{indices:?}]"),
        };
        return Ok(Some(expr));
    }
    if let IrBlockKind::Mux { widths } = &b.kind {
        return Ok(Some(mux_expr(c, b, widths)));
    }
    if c.is_vector(b) {
        if let Some(e) = vector_expr(c, b)? {
            return Ok(Some(e));
        }
    }
    let vb = b.var_base.to_uppercase();
    let s0 = b.cont_state.as_ref().map(|r| r.start).unwrap_or(0);
    let range = b
        .cont_state
        .as_ref()
        .map(|r| format!("{}:{}", r.start, r.end))
        .unwrap_or_default();
    let d0 = b.disc_state.as_ref().map(|r| r.start).unwrap_or(0);
    Ok(Some(match &b.kind {
        IrBlockKind::Constant { .. } => format!("{vb}_VALUE"),
        IrBlockKind::Step { .. } => format!("{vb}_AFTER if t_seg >= {vb}_TIME else {vb}_BEFORE"),
        IrBlockKind::Gain { .. } => format!("{vb}_GAIN * {}", c.u(b, 0)),
        IrBlockKind::Sum { signs } => {
            let mut s = String::new();
            for (i, sg) in signs.iter().enumerate() {
                let u = c.u(b, i);
                if i == 0 {
                    s.push_str(&if *sg > 0 { u } else { format!("-{u}") });
                } else {
                    s.push_str(&format!(" {} {u}", if *sg > 0 { '+' } else { '-' }));
                }
            }
            s
        }
        IrBlockKind::Product { ops } => {
            let mut s = String::new();
            for (i, op) in ops.iter().enumerate() {
                let u = c.u(b, i);
                if i == 0 {
                    s.push_str(&if *op == '*' { u } else { format!("1.0 / {u}") });
                } else {
                    s.push_str(&format!(" {op} {u}"));
                }
            }
            s
        }
        IrBlockKind::Abs => format!("abs({})", c.u(b, 0)),
        IrBlockKind::Trig { op } => match op {
            TrigOp::Atan2 => format!("math.atan2({}, {})", c.u(b, 0), c.u(b, 1)),
            other => format!("math.{}({})", other.py_name(), c.u(b, 0)),
        },
        IrBlockKind::Signum => {
            let u = c.u(b, 0);
            format!("float(({u} > 0) - ({u} < 0))")
        }
        IrBlockKind::MathFn { op } => {
            let (u1, u2) = (c.u(b, 0), c.u(b, 1));
            match op {
                MathOp::Exp => format!("math.exp({u1})"),
                MathOp::Log => format!("math.log({u1})"),
                MathOp::TenToU => format!("10.0 ** {u1}"),
                MathOp::Log10 => format!("math.log10({u1})"),
                MathOp::MagnitudeSquared | MathOp::Square => format!("{u1} * {u1}"),
                MathOp::Sqrt => format!("math.sqrt({u1})"),
                MathOp::Pow => format!("{u1} ** {u2}"),
                MathOp::Conj | MathOp::Transpose | MathOp::Hermitian => u1,
                MathOp::Reciprocal => format!("1.0 / {u1}"),
                MathOp::Hypot => format!("math.hypot({u1}, {u2})"),
                MathOp::Rem => format!("({u1} if {u2} == 0.0 else math.fmod({u1}, {u2}))"),
                MathOp::Mod => {
                    format!("({u1} if {u2} == 0.0 else {u1} - math.floor({u1} / {u2}) * {u2})")
                }
            }
        }
        IrBlockKind::Sqrt { op } => sqrt_expr(c, b, *op),
        IrBlockKind::MinMax { is_max, inputs } => minmax_expr(c, b, *is_max, *inputs),
        IrBlockKind::Relay { .. } => format!(
            "{vb}_ON_OUTPUT if {}[0] else {vb}_OFF_OUTPUT",
            relay_mode(c, b)
        ),
        IrBlockKind::TransportDelay { delay, .. } if *delay == 0.0 => c.u(b, 0),
        IrBlockKind::TransportDelay { .. } => {
            format!("_transport_delay({vb}_HISTORY, t, {vb}_DELAY, {vb}_INITIAL_OUTPUT)")
        }
        IrBlockKind::DeadZone { .. } => format!(
            "({u} - {vb}_UPPER_VALUE) if {u} > {vb}_UPPER_VALUE else \
             (({u} - {vb}_LOWER_VALUE) if {u} < {vb}_LOWER_VALUE else 0.0)",
            u = c.u(b, 0)
        ),
        IrBlockKind::Relational { op } => match op.py_operator() {
            Some(py) => {
                let (u1, u2) = (c.u(b, 0), c.u(b, 1));
                format!("1.0 if {u1} {py} {u2} else 0.0")
            }
            None => {
                let u = c.u(b, 0);
                let f = match op {
                    RelOp::IsInf => "math.isinf",
                    RelOp::IsNaN => "math.isnan",
                    _ => "math.isfinite",
                };
                format!("1.0 if {f}({u}) else 0.0")
            }
        },
        IrBlockKind::Logic { op, inputs } => {
            let terms: Vec<String> = (0..*inputs as usize)
                .map(|i| format!("({} != 0.0)", c.u(b, i)))
                .collect();
            let cond = match op {
                LogicOp::And | LogicOp::Nand => terms.join(" and "),
                LogicOp::Or | LogicOp::Nor => terms.join(" or "),
                LogicOp::Xor => format!("(sum([{}]) % 2 == 1)", terms.join(", ")),
                LogicOp::Nxor => format!("(sum([{}]) % 2 == 0)", terms.join(", ")),
                LogicOp::Not => terms.first().cloned().unwrap_or_else(|| "False".into()),
            };
            let negated = matches!(op, LogicOp::Nand | LogicOp::Nor | LogicOp::Not);
            if negated {
                format!("0.0 if {cond} else 1.0")
            } else {
                format!("1.0 if {cond} else 0.0")
            }
        }
        IrBlockKind::Bias { .. } => format!("{} + {vb}_BIAS", c.u(b, 0)),
        IrBlockKind::Saturate { .. } => format!(
            "min(max({}, {vb}_LOWER_LIMIT), {vb}_UPPER_LIMIT)",
            c.u(b, 0)
        ),
        IrBlockKind::Switch { criteria, .. } => {
            let cond = match criteria {
                0 => format!("{} >= {vb}_THRESHOLD", c.u(b, 1)),
                1 => format!("{} > {vb}_THRESHOLD", c.u(b, 1)),
                _ => format!("{} != 0.0", c.u(b, 1)),
            };
            format!("{} if {cond} else {}", c.u(b, 0), c.u(b, 2))
        }
        IrBlockKind::Integrator { .. } => format!("x[{s0}]"),
        IrBlockKind::TransferFcn { a, d, .. } | IrBlockKind::StateSpace { a, d, .. } => {
            if a.rows == 0 {
                format!("{vb}_D * {}", c.u(b, 0))
            } else if *d == 0.0 {
                format!("float({vb}_C @ x[{range}])")
            } else {
                format!("float({vb}_C @ x[{range}]) + {vb}_D * {}", c.u(b, 0))
            }
        }
        IrBlockKind::UnitDelay { .. } | IrBlockKind::DiscreteIntegrator { .. } => {
            format!("d[{d0}]")
        }
        // Integral-only PID has no direct feedthrough (#205): its input may not be
        // computed yet, so the output must not mention it.
        IrBlockKind::Pid { p, d, .. } if *p == 0.0 && *d == 0.0 => format!("x[{s0}]"),
        IrBlockKind::Pid { .. } => {
            let u = c.u(b, 0);
            format!(
                "{vb}_P * {u} + x[{s0}] + {vb}_D * {vb}_N * ({u} - x[{}])",
                s0 + 1
            )
        }
        IrBlockKind::SineWave { .. } => {
            format!("{vb}_AMPLITUDE * math.sin({vb}_FREQUENCY * t + {vb}_PHASE) + {vb}_BIAS")
        }
        IrBlockKind::Clock => "t".into(),
        IrBlockKind::FromWorkspace { .. } => format!(
            "_from_workspace(t, {vb}_TIMES, {vb}_VALUES, {vb}_HOLD_FINAL, {})",
            py_str(&format!("{} (SID {})", b.name, b.sid.0))
        ),
        // Piecewise in time: evaluated at the interval start like Step (#171).
        IrBlockKind::Pulse { .. } => format!(
            "{vb}_AMPLITUDE if _pulse_high(t_seg, {vb}_DELAY, {vb}_PERIOD, {vb}_WIDTH_PERCENT, {vb}_INITIAL_HIGH, {vb}_TRANSITIONS) else 0.0"
        ),
        IrBlockKind::RepeatingSequence { .. } => format!(
            "_repeating_sequence(t, t_seg, {vb}_KNOTS, {vb}_KNOT_KEYS, {vb}_VALUES)"
        ),
        IrBlockKind::Ramp { .. } => {
            format!("{vb}_X0 + {vb}_SLOPE * (t - {vb}_START) if t >= {vb}_START else {vb}_X0")
        }
        IrBlockKind::ZeroOrderHold => match b.sample_time {
            // The runtime samples d before integrating the interval. Only major
            // outputs may pass the input through; solver stages use that hold,
            // including a stage at the next sample hit.
            sim_ir::SampleTime::Discrete { .. } => {
                let rate = b.rate_index.ok_or_else(|| {
                    CodegenError::Internal(format!("discrete ZOH '{}' has no rate index", b.name))
                })?;
                format!("{} if {rate} in hits else d[{d0}]", c.u(b, 0))
            }
            _ => c.u(b, 0),
        },
        IrBlockKind::Scope
        | IrBlockKind::Display
        | IrBlockKind::Assertion { .. }
        | IrBlockKind::ToWorkspace { .. }
        | IrBlockKind::Terminator
        | IrBlockKind::Outport { .. } => return Ok(None),
        IrBlockKind::Delay { n: 0, .. } => c.u(b, 0),
        IrBlockKind::Delay { .. } => format!("d[{d0}]"),
        IrBlockKind::DiscreteTransferFcn { a, d, .. } => {
            let dr = b
                .disc_state
                .as_ref()
                .map(|r| format!("{}:{}", r.start, r.end))
                .unwrap_or_default();
            if a.rows == 0 {
                format!("{vb}_D * {}", c.u(b, 0))
            } else if *d == 0.0 {
                format!("float({vb}_C @ d[{dr}])")
            } else {
                format!("float({vb}_C @ d[{dr}]) + {vb}_D * {}", c.u(b, 0))
            }
        }
        IrBlockKind::Lookup1D { interp, extrap, .. } => format!(
            "_lookup1d({}, {vb}_BP, {vb}_TABLE, \"{}\", \"{}\")",
            c.u(b, 0),
            interp.py_name(),
            extrap.py_name()
        ),
        IrBlockKind::DataTypeConversion { conv } => {
            let u = c.u(b, 0);
            match conv {
                DtcConv::PassThrough => u,
                DtcConv::Boolean => format!("1.0 if {u} != 0.0 else 0.0"),
                DtcConv::Int {
                    bits,
                    signed,
                    round,
                    saturate,
                } => format!(
                    "_to_int({u}, {bits}, {}, \"{}\", {})",
                    if *signed { "True" } else { "False" },
                    round.py_name(),
                    if *saturate { "True" } else { "False" }
                ),
            }
        }
        // Vector constants and gains are handled by `vector_expr`, Mux by `mux_expr`
        // and Demux by `demux_exprs`.
        IrBlockKind::ConstantVector { .. }
        | IrBlockKind::GainVector { .. }
        | IrBlockKind::Mux { .. }
        | IrBlockKind::Demux { .. }
        | IrBlockKind::Selector { .. } => {
            return Err(CodegenError::UnsupportedBlock {
                name: b.name.clone(),
                block_type: b.block_type.clone(),
            })
        }
    }))
}

/// A plain Python list of floats, "[a, b]".
fn py_list(v: &[f64]) -> R<String> {
    let items: R<Vec<String>> = v.iter().map(|x| py_float(*x)).collect();
    Ok(format!("[{}]", items?.join(", ")))
}

/// A scalar as a float, a matrix as a list of row lists.
fn py_value(v: &sim_core::expr::Value) -> R<String> {
    match v {
        sim_core::expr::Value::Scalar(x) => py_float(*x),
        sim_core::expr::Value::Matrix(m) => {
            let rows: R<Vec<String>> = (0..m.rows)
                .map(|r| {
                    let cells: R<Vec<String>> =
                        (0..m.cols).map(|c| py_float(m.get(r, c))).collect();
                    Ok(format!("[{}]", cells?.join(", ")))
                })
                .collect();
            Ok(format!("[{}]", rows?.join(", ")))
        }
    }
}

fn by_sid(ir: &SimIr) -> Vec<&IrBlock> {
    let mut v: Vec<&IrBlock> = ir.blocks.iter().collect();
    v.sort_by_key(|b| b.sid);
    v
}

/// Fails with [`CodegenError::Internal`] when a block or log refers to a signal that
/// `ir.signals` does not declare.
fn check_signals_declared(ir: &SimIr, names: &BTreeMap<SignalId, &str>) -> R<()> {
    let refs = ir
        .blocks
        .iter()
        .flat_map(|b| {
            b.inputs
                .iter()
                .flatten()
                .chain(b.outputs.iter())
                .map(move |s| (s, b.name.as_str()))
        })
        .chain(
            ir.logs
                .iter()
                .filter_map(|l| l.signal.as_ref().map(|s| (s, l.name.as_str()))),
        );
    for (s, owner) in refs {
        if !names.contains_key(s) {
            return Err(CodegenError::Internal(format!(
                "signal {s:?} used by '{owner}' is not declared"
            )));
        }
    }
    Ok(())
}

/// Writes the Relay modes and Transport Delay histories and `_reset_block_memory`.
fn block_memory(w: &mut PyWriter, sorted: &[&IrBlock], bar: &str) -> R<()> {
    w.line(bar);
    w.line("# Block memory (changed only at major time steps)");
    w.line(bar);
    let mut resets = vec![];
    for b in sorted.iter().filter(|b| has_block_memory(b)) {
        let vb = b.var_base.to_uppercase();
        w.line(&format!("# {} (SID {})", py_comment(&b.name), b.sid.0));
        match &b.kind {
            IrBlockKind::Relay { .. } => {
                w.line(&format!(
                    "{vb}_MODE = np.zeros({}, dtype=bool)",
                    b.width.max(1)
                ));
                resets.push(format!("{vb}_MODE[:] = False"));
            }
            _ => {
                w.line(&format!("{vb}_HISTORY = ([], [])"));
                resets.push(format!("{vb}_HISTORY[0].clear()"));
                resets.push(format!("{vb}_HISTORY[1].clear()"));
            }
        }
    }
    w.blank();
    w.blank();
    w.line("def _reset_block_memory():");
    w.indent();
    w.line("\"\"\"Start every Relay off and every Transport Delay with an empty history.\"\"\"");
    for r in &resets {
        w.line(r);
    }
    w.dedent();
    w.blank();
    w.blank();
    Ok(())
}

/// Records the inputs of Transport Delays at the end of a major `compute_outputs`.
fn record_delays(w: &mut PyWriter, c: &Ctx, blocks: &[IrBlock]) {
    let delays: Vec<&IrBlock> = blocks
        .iter()
        .filter(|b| matches!(b.kind, IrBlockKind::TransportDelay { delay, .. } if delay > 0.0))
        .collect();
    if delays.is_empty() {
        return;
    }
    w.line("if major:");
    w.indent();
    for b in delays {
        let vb = b.var_base.to_uppercase();
        let u = c.u(b, 0);
        let value = if c.is_vector(b) {
            format!("np.array({u}, dtype=float) + np.zeros({})", b.width.max(1))
        } else {
            format!("float({u})")
        };
        w.line(&format!(
            "_transport_delay_record({vb}_HISTORY, t, {vb}_DELAY, {value})  # {} (SID {})",
            py_comment(&b.name),
            b.sid.0
        ));
    }
    w.dedent();
}

/// Generates the Python file.
pub fn generate(ir: &SimIr, opts: &CodegenOptions) -> Result<GeneratedCode, CodegenError> {
    let names: BTreeMap<SignalId, &str> = ir
        .signals
        .iter()
        .map(|s| (s.id, s.var_name.as_str()))
        .collect();
    check_signals_declared(ir, &names)?;
    let widths: BTreeMap<SignalId, usize> = ir.signals.iter().map(|s| (s.id, s.width)).collect();
    let c = Ctx { names, widths };
    let file_name = script_file_name(&ir.model_name);
    let bar = format!("# {}", "-".repeat(75));
    let mut w = PyWriter::new();
    let has_discrete_zoh = ir.blocks.iter().any(|b| {
        matches!(b.kind, IrBlockKind::ZeroOrderHold)
            && matches!(b.sample_time, sim_ir::SampleTime::Discrete { .. })
    });
    let has_sampled_outputs = has_discrete_zoh || ir.blocks.iter().any(|b| b.held_output.is_some());
    let has_memory = ir.blocks.iter().any(has_block_memory);
    // Major time steps are told apart from solver stages when a block samples or
    // keeps memory there (ZOH #166, Relay #236, Transport Delay #237).
    let needs_major = has_sampled_outputs || has_memory;
    let doc_name = ir.model_name.replace('\\', "\\\\").replace('"', "'");
    w.line("#!/usr/bin/env python3");
    w.line("\"\"\"Simulation code generated by simpylink.");
    w.blank();
    w.line(&format!("Model: {doc_name}"));
    w.line(&format!(
        "Generator: simpylink-codegen-py {} (format 1)",
        opts.generator_version
    ));
    w.blank();
    w.line("Standalone: requires only Python >= 3.10, NumPy and SciPy.");
    w.line(&format!("Run: python {file_name} --out-dir results"));
    w.line("\"\"\"");
    w.blank();
    for m in ["argparse", "json", "math", "os", "sys", "traceback"] {
        w.line(&format!("import {m}"));
    }
    w.blank();
    w.line("import numpy as np");
    w.line("from scipy.integrate import solve_ivp");
    w.blank();
    w.line(&format!("MODEL_NAME = {}", py_str(&ir.model_name)));
    w.blank();
    w.line(&bar);
    w.line("# Simulation settings");
    w.line(&bar);
    let cfg = &ir.config;
    w.line(&format!("START_TIME = {}", py_float(cfg.start_time)?));
    w.line(&format!("STOP_TIME = {}", py_float(cfg.stop_time)?));
    w.line(&format!("OUTPUT_STEP = {}", py_float(cfg.output_step)?));
    w.line(&format!("SOLVER = {}", py_str(&cfg.solver_method)));
    w.line(&format!("REL_TOL = {}", py_float(cfg.rel_tol)?));
    w.line(&format!("ABS_TOL = {}", py_float(cfg.abs_tol)?));
    w.line(&format!(
        "MAX_STEP = {}",
        match cfg.max_step {
            None => "math.inf".to_string(),
            Some(v) => py_float(v)?,
        }
    ));
    w.line(&format!(
        "FIXED_STEP = {}",
        match cfg.fixed_step {
            None => "None".to_string(),
            Some(v) => py_float(v)?,
        }
    ));
    if cfg.auto_span_step {
        w.line("AUTO_SPAN_STEP = True");
    }
    w.blank();
    if !ir.variables.is_empty() {
        w.line(&bar);
        w.line("# Model variables (evaluated by simpylink; informational, parameters below already use these values)");
        w.line(&bar);
        w.line("MODEL_VARIABLES = {");
        for v in &ir.variables {
            w.line(&format!(
                "    {}: {},  # {} = {}",
                py_str(&v.name),
                py_value(&v.value)?,
                py_comment(&v.name),
                py_comment(&v.expr)
            ));
        }
        w.line("}");
        w.blank();
    }
    w.line(&bar);
    w.line("# Block parameters");
    w.line(&bar);
    let sorted = by_sid(ir);
    for b in &sorted {
        params(&mut w, b)?;
        if matches!(b.kind, IrBlockKind::Pulse { .. }) {
            let pulse = ir.pulse_schedules.get(&b.sid).ok_or_else(|| {
                CodegenError::Internal(format!("missing pulse schedule for {:?}", b.sid))
            })?;
            let vb = b.var_base.to_uppercase();
            w.line(&format!(
                "{vb}_INITIAL_HIGH = {}",
                if pulse.initial_high { "True" } else { "False" }
            ));
            let times: R<Vec<String>> = pulse.transitions.iter().map(|t| py_float(*t)).collect();
            w.line(&format!("{vb}_TRANSITIONS = [{}]", times?.join(", ")));
        }
    }
    w.blank();
    w.line(&bar);
    w.line("# States, rates and logging");
    w.line(&bar);
    w.line(&format!("NUM_CONT_STATES = {}", ir.num_cont_states));
    let mut x0 = vec![];
    let mut d0 = vec![];
    let mut h0 = vec![];
    for b in &sorted {
        let vb = b.var_base.to_uppercase();
        match &b.kind {
            IrBlockKind::Integrator { .. } => x0.extend(initial_entries(b, &vb)),
            IrBlockKind::TransferFcn { a, .. } => {
                x0.extend(std::iter::repeat_n("0.0".to_string(), a.rows))
            }
            IrBlockKind::StateSpace { a, .. } if a.rows > 0 => x0.push(format!("*{vb}_X0")),
            IrBlockKind::Pid { .. } => x0.extend(["0.0".to_string(), "0.0".to_string()]),
            IrBlockKind::UnitDelay { .. } | IrBlockKind::DiscreteIntegrator { .. } => {
                d0.extend(initial_entries(b, &vb))
            }
            IrBlockKind::ZeroOrderHold if b.disc_state.is_some() => d0.push("0.0".to_string()),
            IrBlockKind::Delay { n, .. } => {
                d0.extend(std::iter::repeat_n(format!("{vb}_INITIAL_CONDITION"), *n))
            }
            IrBlockKind::DiscreteTransferFcn { a, .. } if a.rows > 0 => {
                d0.push(format!("*{vb}_X0"))
            }
            _ => {}
        }
        if b.held_output.is_some() {
            let width = b.width.max(1);
            let zeros = || std::iter::repeat_n("0.0".to_string(), width);
            match &b.kind {
                IrBlockKind::UnitDelay { .. } | IrBlockKind::DiscreteIntegrator { .. } => {
                    h0.extend(initial_entries(b, &vb))
                }
                IrBlockKind::Delay { n, .. } if *n > 0 => {
                    h0.push(format!("{vb}_INITIAL_CONDITION"))
                }
                IrBlockKind::DiscreteTransferFcn { a, .. } if a.rows > 0 => {
                    h0.push(format!("float({vb}_C @ {vb}_X0)"))
                }
                IrBlockKind::Constant { value } => {
                    h0.extend(std::iter::repeat_n(py_float(*value)?, width))
                }
                IrBlockKind::ConstantVector { .. } => h0.push(format!("*{vb}_VALUE")),
                IrBlockKind::Step {
                    time,
                    before,
                    after,
                } => {
                    let initial = if ir.config.start_time >= *time {
                        *after
                    } else {
                        *before
                    };
                    h0.extend(std::iter::repeat_n(py_float(initial)?, width));
                }
                IrBlockKind::Relay { off_output, .. } => {
                    h0.extend(std::iter::repeat_n(py_float(*off_output)?, width))
                }
                IrBlockKind::Gain { .. }
                | IrBlockKind::GainVector { .. }
                | IrBlockKind::Sum { .. }
                | IrBlockKind::Product { .. }
                | IrBlockKind::Abs
                | IrBlockKind::Signum
                | IrBlockKind::MathFn { .. }
                | IrBlockKind::Sqrt { .. }
                | IrBlockKind::MinMax { .. }
                | IrBlockKind::DeadZone { .. }
                | IrBlockKind::Relational { .. }
                | IrBlockKind::Logic { .. }
                | IrBlockKind::Trig { .. }
                | IrBlockKind::Lookup1D { .. }
                | IrBlockKind::DataTypeConversion { .. } => h0.extend(zeros()),
                IrBlockKind::Delay { .. } | IrBlockKind::DiscreteTransferFcn { .. } => {
                    h0.extend(zeros())
                }
                _ => {
                    return Err(CodegenError::Internal(format!(
                        "unexpected held output of '{}'",
                        b.name
                    )))
                }
            }
        }
    }
    w.line(&format!("X0 = [{}]", x0.join(", ")));
    w.line(&format!("NUM_DISC_STATES = {}", ir.num_disc_states));
    if ir.num_held_outputs > 0 {
        w.line(&format!(
            "NUM_DISC_STORAGE = {}",
            ir.num_disc_states + ir.num_held_outputs
        ));
    }
    d0.extend(h0);
    w.line(&format!("D0 = [{}]", d0.join(", ")));
    let rates: R<Vec<String>> = ir
        .discrete_rates
        .iter()
        .map(|(p, o)| Ok(format!("({}, {})", py_float(*p)?, py_float(*o)?)))
        .collect();
    w.line(&format!("DISCRETE_RATES = [{}]", rates?.join(", ")));
    let bps: R<Vec<String>> = ir.breakpoints.iter().map(|v| py_float(*v)).collect();
    w.line(&format!("BREAKPOINTS = [{}]", bps?.join(", ")));
    if !ir.precise_breakpoints.is_empty() {
        let values: Vec<_> = ir.precise_breakpoints.iter().map(|v| py_str(v)).collect();
        w.line(&format!("SCHEDULE_BREAKPOINTS = [{}]", values.join(", ")));
    }
    // Rust and Python can choose different shortest decimals for the same
    // binary float at a tie. Keep the compiler's decimal grid authoritative.
    let mut schedule_times = vec![
        ir.config.start_time,
        ir.config.stop_time,
        ir.config.output_step,
    ];
    schedule_times.extend(ir.config.fixed_step);
    schedule_times.extend(
        ir.discrete_rates
            .iter()
            .flat_map(|&(period, offset)| [period, offset]),
    );
    schedule_times.extend(ir.blocks.iter().filter_map(|block| match block.kind {
        IrBlockKind::TransportDelay { delay, .. } if delay > 0.0 => Some(delay),
        _ => None,
    }));
    if ir.precise_breakpoints.is_empty() {
        schedule_times.extend(ir.breakpoints.iter().copied());
    }
    schedule_times.sort_by(f64::total_cmp);
    schedule_times.dedup();
    let exact: R<Vec<String>> = schedule_times
        .iter()
        .map(|&time| {
            Ok(format!(
                "{}: {}",
                py_float(time)?,
                py_str(&time.to_string())
            ))
        })
        .collect();
    w.line(&format!(
        "SCHEDULE_TIME_DECIMALS = {{{}}}",
        exact?.join(", ")
    ));
    w.line(&format!("NUM_ZERO_CROSSINGS = {}", ir.zero_crossings.len()));
    if ir.logs.is_empty() {
        w.line("LOG_CHANNELS = []");
    } else {
        w.line("LOG_CHANNELS = [");
        for l in &ir.logs {
            // Scalar channels keep the format without an element key (#164).
            let element = l
                .element
                .map(|k| format!(", \"element\": {k}"))
                .unwrap_or_default();
            w.line(&format!(
                "    {{\"name\": {}, \"block_sid\": {}, \"port\": {}{element}}},",
                py_str(&l.name),
                l.block_sid.0,
                l.port
            ));
        }
        w.line("]");
    }
    w.blank();
    w.blank();
    if has_memory {
        block_memory(&mut w, &sorted, &bar)?;
    }
    if ir
        .blocks
        .iter()
        .any(|b| matches!(b.kind, IrBlockKind::Relay { .. }))
    {
        for line in RELAY_HELPER.lines() {
            w.line(line);
        }
        w.blank();
        w.blank();
    }
    if ir
        .blocks
        .iter()
        .any(|b| matches!(b.kind, IrBlockKind::TransportDelay { delay, .. } if delay > 0.0))
    {
        for line in TRANSPORT_DELAY_HELPER.lines() {
            w.line(line);
        }
        w.blank();
        w.blank();
    }
    if ir
        .blocks
        .iter()
        .any(|b| matches!(b.kind, IrBlockKind::Pulse { .. }))
    {
        for line in PULSE_HELPER.lines() {
            w.line(line);
        }
        w.blank();
        w.blank();
    }
    if ir
        .blocks
        .iter()
        .any(|b| matches!(b.kind, IrBlockKind::RepeatingSequence { .. }))
    {
        for line in REPEATING_HELPER.lines() {
            w.line(line);
        }
        w.blank();
        w.blank();
    }
    if ir.blocks.iter().any(|b| {
        matches!(
            b.kind,
            IrBlockKind::DataTypeConversion {
                conv: DtcConv::Int { .. }
            }
        )
    }) {
        for line in TO_INT_HELPER.lines() {
            w.line(line);
        }
        w.blank();
        w.blank();
    }
    if ir.blocks.iter().any(|b| {
        matches!(
            b.kind,
            IrBlockKind::Lookup1D { .. } | IrBlockKind::FromWorkspace { .. }
        )
    }) {
        for line in AFFINE_HELPER.lines() {
            w.line(line);
        }
        w.blank();
        w.blank();
    }
    if ir
        .blocks
        .iter()
        .any(|b| matches!(b.kind, IrBlockKind::Lookup1D { .. }))
    {
        for line in LOOKUP1D_HELPER.lines() {
            w.line(line);
        }
        w.blank();
        w.blank();
    }
    if ir
        .blocks
        .iter()
        .any(|b| matches!(b.kind, IrBlockKind::FromWorkspace { .. }))
    {
        for line in FROM_WORKSPACE_HELPER.lines() {
            w.line(line);
        }
        w.blank();
        w.blank();
    }
    // compute_outputs
    w.line(if has_sampled_outputs {
        "def compute_outputs(t, x, d, t_seg, hits=None):"
    } else {
        "def compute_outputs(t, x, d, t_seg, hits=()):"
    });
    w.indent();
    w.line("\"\"\"Compute every block output at time t in execution order.\"\"\"");
    if has_sampled_outputs {
        // Direct callers can omit hits; the simulation loop always supplies them.
        w.line("if hits is None:");
        w.indent();
        w.line(
            "points = major_time_points(t) if t == t_seg and START_TIME <= t <= STOP_TIME else ()",
        );
        w.line("hits = points[0][2] if points else ()");
        w.dedent();
    }
    if needs_major {
        w.line("return _compute_outputs(t, x, d, t_seg, True, hits)");
        w.dedent();
        w.blank();
        w.blank();
        w.line("def _compute_outputs(t, x, d, t_seg, major, hits=()):");
        w.indent();
        if ir.blocks.iter().any(|b| b.held_output.is_some()) {
            w.line("\"\"\"Solver stages use last-hit discrete outputs, not pending recurrence states.\"\"\"");
        } else {
            w.line("\"\"\"major is False in solver stages: ZOH samples, Relay modes and delay histories are held.\"\"\"");
        }
    }
    if has_memory {
        // The scheduler emits START_TIME exactly once. Initialization is an
        // identity check, not a neighborhood around the start of the run.
        w.line("if major and t == START_TIME:");
        w.line("    _reset_block_memory()");
    }
    let mut assigned = vec![];
    for b in &ir.blocks {
        if let IrBlockKind::Demux { widths } = &b.kind {
            w.line(&format!("# {} (SID {})", py_comment(&b.name), b.sid.0));
            for (out, expr) in b.outputs.iter().zip(demux_exprs(&c, b, widths)) {
                let var = *c.names.get(out).ok_or_else(|| {
                    CodegenError::Internal(format!("signal {out:?} is not declared"))
                })?;
                w.line(&format!("{var} = {expr}"));
                assigned.push(var);
            }
            continue;
        }
        let Some(expr) = output_expr(&c, b)? else {
            continue;
        };
        // The raw hit output is computed in the existing DF order, before
        // any recurrence changes. Non-hits and minor stages never read the
        // next sample's state.
        let expr = if let Some(held) = &b.held_output {
            let Some(rate) = b.rate_index else {
                return Err(CodegenError::Internal(format!(
                    "held output of '{}' has no rate",
                    b.name
                )));
            };
            let held_expr = if held.len() == 1 {
                format!("d[{}]", held.start)
            } else {
                format!("d[{}:{}].copy()", held.start, held.end)
            };
            format!("({expr}) if {rate} in hits else {held_expr}")
        } else {
            expr
        };
        let Some(out) = b.outputs.first() else {
            continue;
        };
        let var = *c
            .names
            .get(out)
            .ok_or_else(|| CodegenError::Internal(format!("signal {out:?} is not declared")))?;
        w.line(&format!("# {} (SID {})", py_comment(&b.name), b.sid.0));
        w.line(&format!("{var} = {expr}"));
        assigned.push(var);
    }
    if has_memory {
        record_delays(&mut w, &c, &ir.blocks);
    }
    if assigned.is_empty() {
        w.line("return {}");
    } else {
        w.line("return {");
        for v in &assigned {
            w.line(&format!("    \"{v}\": {v},"));
        }
        w.line("}");
    }
    w.dedent();
    w.blank();
    w.blank();
    // compute_derivatives
    w.line("def compute_derivatives(t, x, d, t_seg):");
    w.indent();
    w.line("\"\"\"Return dx/dt for the continuous states.\"\"\"");
    w.line(if needs_major {
        "y = _compute_outputs(t, x, d, t_seg, False)"
    } else {
        "y = compute_outputs(t, x, d, t_seg)"
    });
    w.line("dx = np.zeros(NUM_CONT_STATES)");
    for b in &sorted {
        let vb = b.var_base.to_uppercase();
        let Some(r) = &b.cont_state else { continue };
        w.line(&format!("# {} (SID {})", py_comment(&b.name), b.sid.0));
        match &b.kind {
            IrBlockKind::Integrator { .. } if r.len() > 1 => {
                w.line(&format!("dx[{}:{}] = {}", r.start, r.end, c.uy(b, 0)))
            }
            IrBlockKind::Integrator { .. } => w.line(&format!("dx[{}] = {}", r.start, c.uy(b, 0))),
            IrBlockKind::TransferFcn { .. } | IrBlockKind::StateSpace { .. } => w.line(&format!(
                "dx[{0}:{1}] = {vb}_A @ x[{0}:{1}] + {vb}_B * {2}",
                r.start,
                r.end,
                c.uy(b, 0)
            )),
            IrBlockKind::Pid { .. } => {
                w.line(&format!("dx[{}] = {vb}_I * {}", r.start, c.uy(b, 0)));
                w.line(&format!(
                    "dx[{0}] = {vb}_N * ({1} - x[{0}])",
                    r.start + 1,
                    c.uy(b, 0)
                ));
            }
            _ => {}
        }
    }
    w.line("return dx");
    w.dedent();
    w.blank();
    w.blank();
    if !ir.zero_crossings.is_empty() {
        zero_crossing_signals(&mut w, &c, ir, needs_major)?;
    }
    // update_discrete_states
    w.line("def update_discrete_states(t, x, d, y, hits):");
    w.indent();
    w.line("\"\"\"Return the discrete state vector after the sample hits in `hits`.\"\"\"");
    w.line("d_next = d.copy()");
    for b in &sorted {
        let vb = b.var_base.to_uppercase();
        if b.disc_state.is_none() && b.held_output.is_none() {
            continue;
        }
        let Some(rate) = b.rate_index else {
            return Err(CodegenError::Internal(format!(
                "discrete storage of '{}' has no rate",
                b.name
            )));
        };
        w.line(&format!("if {rate} in hits:"));
        w.indent();
        w.line(&format!(
            "# {} (SID {}), rate {rate}",
            py_comment(&b.name),
            b.sid.0
        ));
        if let Some(r) = &b.disc_state {
            // Element-wise states use a slice (#162); a single state keeps `d[i]`.
            let ix = if r.len() > 1 {
                format!("{}:{}", r.start, r.end)
            } else {
                r.start.to_string()
            };
            match &b.kind {
                IrBlockKind::UnitDelay { .. } => w.line(&format!("d_next[{ix}] = {}", c.uy(b, 0))),
                IrBlockKind::ZeroOrderHold => {
                    w.line(&format!("d_next[{}] = {}", r.start, c.uy(b, 0)))
                }
                IrBlockKind::DiscreteIntegrator { .. } => w.line(&format!(
                    "d_next[{ix}] = d[{ix}] + {vb}_GAIN_VALUE * {vb}_SAMPLE_TIME * {}",
                    c.uy(b, 0)
                )),
                // Shift the delay line by one sample (#174).
                IrBlockKind::Delay { .. } => {
                    let last = r.end - 1;
                    if r.len() > 1 {
                        w.line(&format!(
                            "d_next[{}:{last}] = d[{}:{}]",
                            r.start,
                            r.start + 1,
                            r.end
                        ));
                    }
                    w.line(&format!("d_next[{last}] = {}", c.uy(b, 0)));
                }
                IrBlockKind::DiscreteTransferFcn { .. } => w.line(&format!(
                    "d_next[{0}:{1}] = {vb}_A @ d[{0}:{1}] + {vb}_B * {2}",
                    r.start,
                    r.end,
                    c.uy(b, 0)
                )),
                _ => {}
            }
        }
        if let Some(held) = &b.held_output {
            let output = b
                .outputs
                .first()
                .and_then(|s| c.names.get(s))
                .ok_or_else(|| {
                    CodegenError::Internal(format!("held output of '{}' has no signal", b.name))
                })?;
            let ix = if held.len() == 1 {
                held.start.to_string()
            } else {
                format!("{}:{}", held.start, held.end)
            };
            w.line(&format!("d_next[{ix}] = y[{}]", py_str(output)));
        }
        w.dedent();
    }
    w.line("return d_next");
    w.dedent();
    w.blank();
    w.blank();
    let assertions: Vec<_> = sorted
        .iter()
        .copied()
        .filter(|b| matches!(b.kind, IrBlockKind::Assertion { enabled: true, .. }))
        .collect();
    if !assertions.is_empty() {
        w.line("def _check_assertion(value, t, sid, name, stop, warned):");
        w.indent();
        w.line("if np.any(np.asarray(value) == 0.0):");
        w.indent();
        w.line(r#"message = f"Assertion {name} (SID {sid}) failed at t={t!r}""#);
        w.line("if stop:");
        w.line("    raise SimulationError(message)");
        w.line("if sid not in warned:");
        w.indent();
        w.line(r#"warned[sid] = {"sid": sid, "time": t, "name": name}"#);
        w.dedent();
        w.dedent();
        w.dedent();
        w.blank();
        w.blank();
        w.line("def _check_assertions(t, y, hits, first, warned):");
        w.indent();
        for block in assertions {
            let IrBlockKind::Assertion {
                stop_on_failure, ..
            } = block.kind
            else {
                unreachable!()
            };
            let guard = match block.sample_time {
                sim_ir::SampleTime::Constant => Some("first".to_string()),
                sim_ir::SampleTime::Continuous => None,
                sim_ir::SampleTime::Discrete { .. } => Some(format!(
                    "{} in hits",
                    sim_ir::sample_time::rate_index(&ir.discrete_rates, block.sample_time)
                        .ok_or_else(|| CodegenError::Internal(
                            "Assertion has no discrete sample rate".into()
                        ))?
                )),
            };
            if let Some(ref guard) = guard {
                w.line(&format!("if {guard}:"));
                w.indent();
            }
            let mut name: String = block.name.chars().take(120).collect();
            if name.len() < block.name.len() {
                name.push('…');
            }
            let name = py_str(&py_comment(&name));
            let stop = if stop_on_failure { "True" } else { "False" };
            w.line(&format!(
                "_check_assertion({}, t, {}, {name}, {stop}, warned)",
                c.uy(block, 0),
                block.sid.0
            ));
            if guard.is_some() {
                w.dedent();
            }
        }
        w.dedent();
        w.blank();
        w.blank();
    }
    w.line("def log_values(y):");
    w.indent();
    w.line("\"\"\"Return the logged values in LOG_CHANNELS order.\"\"\"");
    if ir.logs.is_empty() {
        w.line("return []");
    } else {
        w.line("return [");
        for l in &ir.logs {
            match l.signal {
                Some(s) => {
                    let n = c.names.get(&s).ok_or_else(|| {
                        CodegenError::Internal(format!("signal {s:?} is not declared"))
                    })?;
                    match l.element {
                        Some(k) => {
                            w.line(&format!("    float(y[\"{n}\"][{}]),", k.saturating_sub(1)))
                        }
                        None => w.line(&format!("    y[\"{n}\"],")),
                    }
                }
                None => w.line("    0.0,"),
            }
        }
        w.line("]");
    }
    let mut source = w.finish();
    source.push_str(RUNTIME_FORMAT1);
    Ok(GeneratedCode { file_name, source })
}
