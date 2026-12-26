//! Model → SimIr compiler.
use crate::graph::{allocate_signals, build_connectivity, flat_blocks};
use crate::lower::lower_block_in;
use crate::naming::{log_name_at, var_base};
use crate::sample_time::{discrete_rates, rate_index, resolve_sample_times, same_rate, StInput};
use crate::sort::{df_edges, loop_message, sorted_order};
use crate::types::*;
use crate::width::propagate_widths;
use sim_core::diag::{codes::*, has_errors, Diagnostic, Location, Severity};
use sim_core::ids::BlockId;
use sim_core::model::{Model, PortRef, SolverKind};
use sim_core::path::SystemPath;
use sim_core::validate::validate_model;
use sim_core::workspace::Workspace;
use std::collections::{BTreeMap, BTreeSet};

/// Successful compilation.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledModel {
    /// The compiled model.
    pub ir: SimIr,
    /// Warnings and infos found while compiling.
    pub diagnostics: Vec<Diagnostic>,
}

/// Failed compilation (contains at least one error).
#[derive(Debug, Clone, PartialEq)]
pub struct CompileFailure {
    /// All diagnostics; at least one is an error.
    pub diagnostics: Vec<Diagnostic>,
}

/// SciPy method name for a solver.
pub fn solver_method(kind: SolverKind) -> &'static str {
    match kind {
        SolverKind::Auto | SolverKind::Ode45 => "RK45",
        SolverKind::Ode23 => "RK23",
        SolverKind::Ode15s => "BDF",
        // Fixed-step methods are implemented by the generated runtime (#99).
        SolverKind::FixedDiscrete => "discrete",
        SolverKind::Ode1 => "ode1",
        SolverKind::Ode2 => "ode2",
        SolverKind::Ode3 => "ode3",
        SolverKind::Ode4 => "ode4",
        SolverKind::Ode5 => "ode5",
    }
}

/// Compiles a model.
pub fn compile(model: &Model) -> Result<CompiledModel, CompileFailure> {
    let mut diags = validate_model(model);
    let fail = |mut d: Vec<Diagnostic>| {
        d.sort_by_key(|x| x.severity != Severity::Error);
        Err(CompileFailure { diagnostics: d })
    };
    // Reports a lookup that the compiler's own invariants guarantee to succeed.
    let internal = |what: String| {
        Diagnostic::error(
            E_INTERNAL,
            format!("internal error: {what}"),
            Location::default(),
        )
    };
    check_subsystems(&model.root, &SystemPath::root(), &mut diags);
    if has_errors(&diags) {
        return fail(diags);
    }
    // model variables (#94)
    // `validate_model` above already reported variable errors (E_VARIABLE); continue
    // with an empty workspace so parameters that use them fail to evaluate.
    let ws = Workspace::from_definitions(&model.variables).unwrap_or_else(|_| Workspace::new());
    let flat = flat_blocks(model);
    // lower
    let mut lowered = BTreeMap::new();
    let mut names = BTreeMap::new();
    for fb in &flat {
        names.insert(fb.block.sid, fb.block.name.clone());
        match lower_block_in(fb.block, fb.path.is_root(), &fb.path, &ws) {
            Ok(l) => {
                lowered.insert(fb.block.sid, (l, fb));
            }
            Err(d) => diags.push(d),
        }
    }
    // Parameters that are read but not honoured (#167, #170).
    for fb in &flat {
        if matches!(fb.block.block_type.as_str(), "RelationalOperator" | "Logic") {
            if let Some(dt) = fb.block.params.get("OutDataTypeStr") {
                let dt = dt.trim();
                if dt != "boolean" && !dt.starts_with("Inherit") {
                    diags.push(Diagnostic::warning(
                        W_DATA_TYPE_IGNORED,
                        format!(
                            "output data type '{dt}' of '{}' is ignored; the output is double",
                            fb.block.name
                        ),
                        Location::block(&fb.path, fb.block.sid),
                    ));
                }
            }
        }
        if fb.block.block_type == "DataTypeConversion" {
            let dt = fb
                .block
                .params
                .get("OutDataTypeStr")
                .map(String::as_str)
                .unwrap_or("");
            if crate::lower::dtc_conv(dt, "", false).is_none() {
                diags.push(Diagnostic::warning(
                    W_DATA_TYPE_IGNORED,
                    format!(
                        "data type '{}' of '{}' is ignored; computing in double",
                        dt.trim(),
                        fb.block.name
                    ),
                    Location::block(&fb.path, fb.block.sid),
                ));
            }
        }
        if fb.block.block_type == "Trigonometry"
            && fb
                .block
                .params
                .get("ApproximationMethod")
                .map(String::as_str)
                == Some("CORDIC")
        {
            diags.push(Diagnostic::warning(
                W_DATA_TYPE_IGNORED,
                format!(
                    "approximation method 'CORDIC' of '{}' is ignored; computing exactly",
                    fb.block.name
                ),
                Location::block(&fb.path, fb.block.sid),
            ));
        }
    }
    if has_errors(&diags) {
        return fail(diags);
    }
    let conn = build_connectivity(model);
    let (mut signals, sigmap) = allocate_signals(model, &conn);
    let mut block_width: BTreeMap<BlockId, usize> = BTreeMap::new();
    // signal widths (#161)
    match propagate_widths(&conn, &lowered) {
        Ok(w) => {
            for s in signals.iter_mut() {
                s.width = w.get(&s.source).copied().unwrap_or(1);
            }
            let input_width = |sid: BlockId, port: u32| {
                conn.driver
                    .get(&PortRef { block: sid, port })
                    .and_then(|src| w.get(src).copied())
                    .unwrap_or(1)
            };
            for (sid, (l, fb)) in lowered.iter_mut() {
                let c = conn
                    .counts
                    .get(sid)
                    .copied()
                    .unwrap_or(sim_core::library::PortCounts {
                        inputs: 0,
                        outputs: 0,
                    });
                match &mut l.kind {
                    IrBlockKind::Mux { widths } => {
                        *widths = (1..=c.inputs).map(|p| input_width(*sid, p)).collect();
                    }
                    IrBlockKind::Demux { widths } if widths.is_empty() => {
                        *widths = (1..=c.outputs)
                            .map(|p| {
                                w.get(&PortRef {
                                    block: *sid,
                                    port: p,
                                })
                                .copied()
                                .unwrap_or(1)
                            })
                            .collect();
                    }
                    _ => {}
                }
                if matches!(
                    l.kind,
                    IrBlockKind::TransferFcn { .. }
                        | IrBlockKind::StateSpace { .. }
                        | IrBlockKind::Pid { .. }
                ) {
                    for p in 1..=c.inputs {
                        if input_width(*sid, p) > 1 {
                            diags.push(Diagnostic::error(
                                E_UNSUPPORTED_FEATURE,
                                format!("vector input to '{}' is not supported", fb.block.name),
                                Location::block(&fb.path, *sid),
                            ));
                        }
                    }
                }
            }
            // Block widths (#162): the output width, or input 1's for sinks.
            for (sid, (l, fb)) in lowered.iter() {
                let width = w
                    .get(&PortRef {
                        block: *sid,
                        port: 1,
                    })
                    .copied()
                    .unwrap_or_else(|| input_width(*sid, 1));
                block_width.insert(*sid, width);
                let any_vector_input = (1..=conn.counts.get(sid).map_or(0, |c| c.inputs))
                    .any(|p| input_width(*sid, p) > 1);
                if (width > 1 || any_vector_input) && !vector_codegen(&l.kind) {
                    diags.push(Diagnostic::error(
                        E_UNSUPPORTED_FEATURE,
                        format!(
                            "vector signals through '{}' ({}) are not supported in code generation yet",
                            fb.block.name, fb.block.block_type
                        ),
                        Location::block(&fb.path, *sid),
                    ));
                }
            }
        }
        Err(errs) => {
            diags.extend(errs);
            return fail(diags);
        }
    }
    if has_errors(&diags) {
        return fail(diags);
    }
    // sort
    let df: BTreeMap<BlockId, bool> = lowered
        .iter()
        .map(|(s, (l, _))| (*s, l.kind.direct_feedthrough()))
        .collect();
    let nodes: Vec<BlockId> = lowered.keys().copied().collect();
    let order = match sorted_order(&nodes, &df_edges(&conn, &df)) {
        Ok(o) => o,
        Err(loops) => {
            for lp in loops {
                match lp
                    .first()
                    .and_then(|s| lowered.get(s).map(|(_, fb)| (*s, fb)))
                {
                    Some((first, fb)) => diags.push(Diagnostic::error(
                        E_ALGEBRAIC_LOOP,
                        loop_message(&lp, &names),
                        Location::block(&fb.path, first),
                    )),
                    None => diags.push(internal(format!(
                        "algebraic loop {lp:?} names a block that was not lowered"
                    ))),
                }
            }
            return fail(diags);
        }
    };
    // sample times
    let mut st_inputs: Vec<StInput> = Vec::with_capacity(nodes.len());
    for sid in &nodes {
        let Some((l, fb)) = lowered.get(sid) else {
            diags.push(internal(format!("block {sid:?} was not lowered")));
            return fail(diags);
        };
        st_inputs.push({
            let n_in = conn.counts.get(sid).map(|c| c.inputs).unwrap_or(0);
            let drivers = (1..=n_in)
                .filter_map(|p| {
                    conn.driver
                        .get(&PortRef {
                            block: *sid,
                            port: p,
                        })
                        .map(|s| s.block)
                })
                .collect();
            StInput {
                sid: *sid,
                name: fb.block.name.clone(),
                declared: l.sample_time,
                needs_discrete: l.kind.needs_discrete(),
                drivers,
            }
        });
    }
    let resolved = match resolve_sample_times(&st_inputs) {
        Ok(r) => r,
        Err(errs) => {
            for (sid, msg) in errs {
                match lowered.get(&sid) {
                    Some((_, fb)) => diags.push(Diagnostic::error(
                        E_SAMPLE_TIME,
                        msg,
                        Location::block(&fb.path, sid),
                    )),
                    None => diags.push(internal(format!("block {sid:?} was not lowered"))),
                }
            }
            return fail(diags);
        }
    };
    let rates = discrete_rates(&resolved);
    // Explicit constant sample time never executes again after initialization.
    // A stateless direct-feedthrough block would silently become a continuous
    // computation, so reject that configuration clearly (#330).
    for sid in &nodes {
        let Some((l, fb)) = lowered.get(sid) else {
            continue;
        };
        if matches!(l.sample_time, Some(SampleTime::Constant))
            && l.kind.direct_feedthrough()
            && !l.kind.needs_discrete()
            && !matches!(l.kind, IrBlockKind::ZeroOrderHold)
        {
            diags.push(Diagnostic::error(
                E_UNSUPPORTED_FEATURE,
                format!(
                    "'{}': constant SampleTime is not supported with direct feedthrough; choose continuous or discrete SampleTime",
                    fb.block.name
                ),
                Location::block(&fb.path, *sid),
            ));
        }
    }
    if has_errors(&diags) {
        return fail(diags);
    }
    // states (sid order)
    let mut cont = BTreeMap::new();
    let mut disc = BTreeMap::new();
    let mut held = BTreeMap::new();
    let (mut co, mut dof, mut hof) = (0usize, 0usize, 0usize);
    for sid in &nodes {
        let (Some((l, fb)), Some(st)) = (lowered.get(sid), resolved.get(sid)) else {
            diags.push(internal(format!(
                "block {sid:?} has no lowered form or sample time"
            )));
            return fail(diags);
        };
        let k = &l.kind;
        // Integrators, delays and holds keep one state per element (#162).
        let per = if k.state_per_element() {
            block_width.get(sid).copied().unwrap_or(1)
        } else {
            1
        };
        let nc = k.num_cont_states() * per;
        // A Zero-Order Hold only keeps a state when its resolved rate is discrete.
        let nd = if matches!(k, IrBlockKind::ZeroOrderHold)
            && !matches!(st, SampleTime::Discrete { .. })
        {
            0
        } else {
            k.num_disc_states() * per
        };
        if nc > 0 {
            cont.insert(*sid, co..co + nc);
            co += nc;
        }
        if nd > 0 {
            disc.insert(*sid, dof..dof + nd);
            dof += nd;
        }
        let stateful_hold = k.has_held_output();
        let stateless_hold =
            k.stateless_output_hold() && matches!(l.sample_time, Some(SampleTime::Discrete { .. }));
        if stateless_hold
            && matches!(st, SampleTime::Discrete { period, offset }
                if !crate::decimal::is_sample_hit(model.config.start_time, *period, *offset))
        {
            diags.push(Diagnostic::error(
                        E_UNSUPPORTED_FEATURE,
                        "explicit discrete SampleTime requires an initial sample hit (pre-hit output is not supported)",
                        Location::block(&fb.path, *sid),
                    ));
            return fail(diags);
        }
        if stateful_hold || stateless_hold {
            if stateful_hold {
                if let (
                    IrBlockKind::DiscreteTransferFcn { d, .. },
                    SampleTime::Discrete { period, offset },
                ) = (k, st)
                {
                    if *d != 0.0
                        && !crate::decimal::is_sample_hit(model.config.start_time, *period, *offset)
                    {
                        diags.push(Diagnostic::error(
                            E_UNSUPPORTED_FEATURE,
                            "Discrete Transfer Fcn with direct feedthrough requires an initial sample hit (pre-hit output is not supported)",
                            Location::block(&fb.path, *sid),
                        ));
                        return fail(diags);
                    }
                }
            }
            let width = block_width.get(sid).copied().unwrap_or(1);
            held.insert(*sid, hof..hof + width);
            hof += width;
        }
    }
    // Preserve the original mathematical state indices and public count.
    // Held outputs are cache slots after every recurrence range.
    for range in held.values_mut() {
        range.start += dof;
        range.end += dof;
    }
    // fixed-step solvers (#99): decide h and validate it against the rates
    let mut fixed_step: Option<f64> = None;
    if model.config.solver.is_fixed_step() {
        let h = match model.config.fixed_step {
            Some(h)
                if crate::decimal::step_fits_span(
                    model.config.start_time,
                    model.config.stop_time,
                    h,
                ) =>
            {
                h
            }
            Some(_) => {
                diags.push(Diagnostic::error(
                    E_INVALID_CONFIG,
                    "fixed step must be positive and not larger than stop - start",
                    Location::default(),
                ));
                return fail(diags);
            }
            // auto: the smallest discrete period, or 50 steps over the whole run
            None => rates
                .iter()
                .map(|r| r.0)
                .reduce(f64::min)
                .or_else(|| {
                    crate::decimal::automatic_step(model.config.start_time, model.config.stop_time)
                })
                .unwrap_or(f64::NAN),
        };
        if !h.is_finite() || h <= 0.0 {
            diags.push(Diagnostic::error(
                E_INVALID_CONFIG,
                "automatic fixed step must be a positive finite number",
                Location::default(),
            ));
            return fail(diags);
        }
        if model.config.solver == SolverKind::FixedDiscrete && co > 0 {
            diags.push(Diagnostic::error(
                E_INVALID_CONFIG,
                "the discrete solver cannot integrate continuous states; choose ode1..ode5",
                Location::default(),
            ));
        }
        for (ts, off) in &rates {
            if crate::decimal::is_multiple(*ts, h) && crate::decimal::is_multiple(*off, h) {
                continue;
            }
            // Report a block declaring this rate, not a downstream block
            // that merely inherited it. Every resolved discrete rate has
            // a declared source.
            let Some(sid) = st_inputs
                .iter()
                .find(|input| {
                    matches!(
                        input.declared,
                        Some(SampleTime::Discrete { period, offset })
                            if same_rate((period, offset), (*ts, *off))
                    )
                })
                .map(|input| input.sid)
            else {
                continue;
            };
            let Some((_, fb)) = lowered.get(&sid) else {
                diags.push(internal(format!("block {sid:?} was not lowered")));
                continue;
            };
            diags.push(Diagnostic::error(
                E_SAMPLE_TIME,
                format!(
                    "sample time [{}, {}] of '{}' is not a multiple of the fixed step {}",
                    ts, off, fb.block.name, h
                ),
                Location::block(&fb.path, sid),
            ));
        }
        if has_errors(&diags) {
            return fail(diags);
        }
        fixed_step = Some(h);
    }
    // blocks in execution order
    let mut blocks = vec![];
    for sid in &order {
        let Some((l, fb)) = lowered.get(sid) else {
            diags.push(internal(format!("block {sid:?} was not lowered")));
            return fail(diags);
        };
        let c = conn
            .counts
            .get(sid)
            .copied()
            .unwrap_or(sim_core::library::PortCounts {
                inputs: 0,
                outputs: 0,
            });
        let inputs = (1..=c.inputs)
            .map(|p| {
                conn.driver
                    .get(&PortRef {
                        block: *sid,
                        port: p,
                    })
                    .and_then(|s| sigmap.get(s).copied())
            })
            .collect();
        let outputs = (1..=c.outputs)
            .filter_map(|p| {
                sigmap
                    .get(&PortRef {
                        block: *sid,
                        port: p,
                    })
                    .copied()
            })
            .collect();
        let Some(&st) = resolved.get(sid) else {
            diags.push(internal(format!("block {sid:?} has no sample time")));
            return fail(diags);
        };
        blocks.push(IrBlock {
            sid: *sid,
            name: fb.block.name.clone(),
            block_type: fb.block.block_type.clone(),
            var_base: var_base(&fb.block.name, *sid),
            kind: l.kind.clone(),
            inputs,
            outputs,
            sample_time: st,
            cont_state: cont.get(sid).cloned(),
            disc_state: disc.get(sid).cloned(),
            held_output: held.get(sid).cloned(),
            rate_index: if disc.contains_key(sid) || held.contains_key(sid) {
                rate_index(&rates, st)
            } else {
                None
            },
            width: block_width.get(sid).copied().unwrap_or(1),
        });
    }
    // breakpoints
    let cfg = &model.config;
    let mut bps: Vec<f64> = vec![];
    let mut exact_bps = Vec::new();
    let mut exact_workspace_knots = false;
    let mut pulse_schedules = BTreeMap::new();
    let mut repeating_count = 0usize;
    for sid in &nodes {
        let Some((l, _)) = lowered.get(sid) else {
            diags.push(internal(format!("block {sid:?} was not lowered")));
            return fail(diags);
        };
        let mut add = |time: f64| {
            if time.is_finite() && time > cfg.start_time && time <= cfg.stop_time {
                bps.push(time);
            }
        };
        match l.kind {
            IrBlockKind::RepeatingSequence { ref times, .. } => {
                let loc = lowered
                    .get(sid)
                    .map(|(_, fb)| Location::block(&fb.path, *sid))
                    .unwrap_or_default();
                if cfg.start_time != 0.0 {
                    diags.push(Diagnostic::error(
                        E_UNSUPPORTED_FEATURE,
                        "Repeating Sequence requires simulation start time zero",
                        loc,
                    ));
                    return fail(diags);
                }
                match crate::repeating::knots(
                    times,
                    cfg.stop_time,
                    MAX_PULSE_EDGES.saturating_sub(repeating_count),
                ) {
                    Ok(crate::repeating::KnotSchedule { knots, events }) => {
                        repeating_count += knots.len() - 1;
                        if let Some(IrBlock {
                            kind: IrBlockKind::RepeatingSequence { knots: slot, .. },
                            ..
                        }) = blocks.iter_mut().find(|block| block.sid == *sid)
                        {
                            *slot = knots;
                        }
                        exact_bps.extend(events);
                    }
                    Err(message) => {
                        diags.push(Diagnostic::error(E_UNSUPPORTED_FEATURE, message, loc));
                        return fail(diags);
                    }
                }
            }
            IrBlockKind::Step { time, .. } => add(time),
            IrBlockKind::Ramp { start, .. } => add(start),
            IrBlockKind::FromWorkspace { ref times, .. } => {
                exact_workspace_knots = true;
                for &time in times {
                    add(time);
                }
            }
            // Rising and falling edges of each period (#171).
            IrBlockKind::Pulse {
                period,
                width_percent,
                delay,
                ..
            } => {
                match crate::pulse::breakpoints(
                    cfg.start_time,
                    cfg.stop_time,
                    delay,
                    period,
                    width_percent,
                    MAX_PULSE_EDGES,
                ) {
                    Ok(crate::pulse::PulseBreakpoints {
                        initial_high,
                        times,
                    }) => {
                        pulse_schedules.insert(
                            *sid,
                            IrPulseSchedule {
                                initial_high,
                                transitions: times.iter().map(|(time, _)| *time).collect(),
                            },
                        );
                        exact_bps.extend(times);
                    }
                    Err(message) => {
                        let loc = lowered
                            .get(sid)
                            .map(|(_, fb)| Location::block(&fb.path, *sid))
                            .unwrap_or_default();
                        diags.push(Diagnostic::error(E_UNSUPPORTED_FEATURE, message, loc));
                        return fail(diags);
                    }
                }
            }
            _ => {}
        }
    }
    // Distinct representable source events must split integration intervals,
    // even when they are less than 1e-12 apart. The scheduler handles exact
    // coincident ticks and reports collisions that round to the same float.
    let precise_breakpoints = if exact_bps.is_empty() && !exact_workspace_knots {
        bps.sort_by(|a, b| a.total_cmp(b));
        bps.dedup();
        Vec::new()
    } else {
        let mut precise: Vec<String> = bps.iter().map(f64::to_string).collect();
        for (time, decimal) in exact_bps {
            bps.push(time);
            precise.push(decimal);
        }
        bps.sort_by(|a, b| a.total_cmp(b));
        bps.dedup();
        precise
    };
    // logs
    let by_sid: BTreeMap<BlockId, &IrBlock> = blocks.iter().map(|b| (b.sid, b)).collect();
    // Block names are only unique inside one system, so a channel inside a subsystem
    // is qualified with the subsystem path (#203).
    let parents: BTreeMap<BlockId, Vec<String>> = flat
        .iter()
        .map(|fb| (fb.block.sid, subsystem_names(model, &fb.path)))
        .collect();
    let parent_names = |sid: &BlockId| -> &[String] {
        match parents.get(sid) {
            Some(p) => p,
            None => &[],
        }
    };
    let mut logs = vec![];
    for sid in &nodes {
        let Some(&b) = by_sid.get(sid) else {
            diags.push(internal(format!("block {sid:?} has no IR block")));
            return fail(diags);
        };
        if b.kind == IrBlockKind::Scope {
            for (i, s) in b.inputs.iter().enumerate() {
                push_logs(
                    &mut logs,
                    IrLog {
                        name: log_name_at(parent_names(sid), &b.name, Some(i as u32 + 1)),
                        block_sid: *sid,
                        port: i as u32 + 1,
                        signal: *s,
                        element: None,
                    },
                    &signals,
                );
            }
        }
    }
    // Display and To Workspace channels come after every Scope, in SID order (#172).
    let mut sinks: Vec<IrLog> = vec![];
    for sid in &nodes {
        let Some(&b) = by_sid.get(sid) else {
            continue;
        };
        let name = match &b.kind {
            IrBlockKind::Display => log_name_at(parent_names(sid), &b.name, None),
            IrBlockKind::ToWorkspace { variable } => variable.clone(),
            _ => continue,
        };
        sinks.push(IrLog {
            name,
            block_sid: *sid,
            port: 1,
            signal: b.inputs.first().copied().flatten(),
            element: None,
        });
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for l in logs.iter().chain(sinks.iter()) {
        *counts.entry(l.name.clone()).or_default() += 1;
    }
    for mut l in sinks {
        if counts.get(&l.name).copied().unwrap_or(0) > 1 {
            l.name = format!("{} (SID {})", l.name, l.block_sid.0);
        }
        push_logs(&mut logs, l, &signals);
    }
    let mut outs: Vec<(u32, BlockId)> = blocks
        .iter()
        .filter_map(|b| {
            if let IrBlockKind::Outport { port } = b.kind {
                Some((port, b.sid))
            } else {
                None
            }
        })
        .collect();
    outs.sort();
    for (_, sid) in outs {
        let Some(&b) = by_sid.get(&sid) else {
            diags.push(internal(format!("outport {sid:?} has no IR block")));
            return fail(diags);
        };
        push_logs(
            &mut logs,
            IrLog {
                name: log_name_at(parent_names(&sid), &b.name, None),
                block_sid: sid,
                port: 1,
                signal: b.inputs.first().copied().flatten(),
                element: None,
            },
            &signals,
        );
    }
    make_channel_names_unique(&mut logs, &mut diags);
    // Zero crossings (#165): scalar continuous blocks, variable-step solvers only.
    let zero_crossings: Vec<IrZeroCrossing> = if cfg.zero_crossing && !cfg.solver.is_fixed_step() {
        blocks
            .iter()
            .filter(|b| b.sample_time == SampleTime::Continuous && b.width <= 1)
            .flat_map(|b| {
                (0..b.kind.num_zero_crossings()).map(|index| IrZeroCrossing {
                    block_sid: b.sid,
                    index,
                })
            })
            .collect()
    } else {
        vec![]
    };
    let ir = SimIr {
        model_name: model.name.clone(),
        config: IrConfig {
            start_time: cfg.start_time,
            stop_time: cfg.stop_time,
            output_step: cfg.output_step,
            solver_method: solver_method(cfg.solver).into(),
            rel_tol: cfg.rel_tol,
            abs_tol: cfg.abs_tol,
            max_step: cfg.max_step,
            fixed_step,
            auto_span_step: cfg.solver.is_fixed_step()
                && cfg.fixed_step.is_none()
                && rates.is_empty(),
            zero_crossing: cfg.zero_crossing,
        },
        blocks,
        signals,
        num_cont_states: co,
        num_disc_states: dof,
        num_held_outputs: hof,
        discrete_rates: rates,
        breakpoints: bps,
        precise_breakpoints,
        pulse_schedules,
        logs,
        zero_crossings,
        variables: model
            .variables
            .iter()
            .filter_map(|(name, expr)| {
                ws.get(name).map(|value| IrVariable {
                    name: name.clone(),
                    expr: expr.clone(),
                    value: value.clone(),
                })
            })
            .collect(),
    };
    Ok(CompiledModel {
        ir,
        diagnostics: diags,
    })
}

/// Names of the subsystems that contain `path`, outermost first.
fn subsystem_names(model: &Model, path: &SystemPath) -> Vec<String> {
    let mut names = vec![];
    let mut prefix = SystemPath::root();
    for sid in &path.0 {
        let Some(block) = model.system(&prefix).and_then(|s| s.block(*sid)) else {
            break;
        };
        names.push(block.name.clone());
        prefix = prefix.child(*sid);
    }
    names
}

/// Makes every channel name unique by appending `_2`, `_3`, ... in ascending SID order.
///
/// Path qualification already separates `A/Scope` from `B/Scope`, but a block may still
/// be named `A/B`, and a duplicated column in `results.csv` would make one channel
/// unreadable (#203).
fn make_channel_names_unique(logs: &mut [IrLog], diags: &mut Vec<Diagnostic>) {
    let mut order: Vec<usize> = (0..logs.len()).collect();
    order.sort_by_key(|&i| (logs[i].block_sid.0, logs[i].port));
    let mut used = BTreeSet::new();
    let mut renames: Vec<Option<String>> = vec![None; logs.len()];
    for i in order {
        let base = logs[i].name.clone();
        let mut name = base.clone();
        let mut suffix = 1;
        while !used.insert(name.clone()) {
            suffix += 1;
            name = format!("{base}_{suffix}");
        }
        if name != base {
            renames[i] = Some(name);
        }
    }
    for (log, rename) in logs.iter_mut().zip(renames) {
        if let Some(name) = rename {
            log.name = name;
        }
    }
    // The format-1 CSV always prepends its sample-time column, independently
    // of the signal metadata. Reserve its exact spelling *after* the existing
    // alias allocation, so unrelated explicit time_2/Time names stay stable.
    if let Some(log) = logs.iter_mut().find(|log| log.name == "time") {
        let mut suffix = 2usize;
        loop {
            let candidate = format!("time_{suffix}");
            if used.insert(candidate.clone()) {
                log.name = candidate;
                break;
            }
            suffix += 1;
        }
    }
    // Unreachable by construction; checked so that a later naming change
    // cannot silently ship a CSV with two identical columns, including time.
    let mut seen = BTreeSet::from(["time".to_string()]);
    for log in logs.iter() {
        if !seen.insert(log.name.clone()) {
            diags.push(Diagnostic::error(
                E_DUPLICATE_CHANNEL,
                format!("log channel '{}' is not unique", log.name),
                Location::default(),
            ));
        }
    }
}

/// Block types that make a subsystem conditionally executed (#175).
const CONDITIONAL_PORTS: [&str; 8] = [
    "EnablePort",
    "TriggerPort",
    "ActionPort",
    "ForEach",
    "ForIterator",
    "WhileIterator",
    "ResetPort",
    "StateControl",
];

/// Warns about atomic subsystems and rejects conditionally executed ones (#175).
fn check_subsystems(sys: &sim_core::model::System, path: &SystemPath, diags: &mut Vec<Diagnostic>) {
    for b in sys.blocks.iter().filter(|b| b.block_type == "SubSystem") {
        let Some(child) = &b.system else {
            continue;
        };
        if b.params.get("TreatAsAtomicUnit").is_some_and(|v| v == "on") {
            diags.push(Diagnostic::warning(
                W_ATOMIC_AS_VIRTUAL,
                format!(
                    "atomic subsystem '{}' is simulated as a virtual subsystem; execution order may differ from Simulink",
                    b.name
                ),
                Location::block(path, b.sid),
            ));
        }
        if let Some(port) = child
            .blocks
            .iter()
            .find(|c| CONDITIONAL_PORTS.contains(&c.block_type.as_str()))
        {
            diags.push(Diagnostic::error(
                E_UNSUPPORTED_FEATURE,
                format!(
                    "conditionally executed subsystem '{}' (contains {}) is not supported",
                    b.name, port.block_type
                ),
                Location::block(path, b.sid),
            ));
        }
        check_subsystems(child, &path.child(b.sid), diags);
    }
}

/// Most breakpoints one Pulse Generator may add (#171).
const MAX_PULSE_EDGES: usize = 100_000;

/// Block kinds whose generated Python handles NumPy vector signals (#162, #163).
fn vector_codegen(kind: &IrBlockKind) -> bool {
    matches!(
        kind,
        IrBlockKind::ConstantVector { .. }
            | IrBlockKind::GainVector { .. }
            | IrBlockKind::Gain { .. }
            | IrBlockKind::Sum { .. }
            | IrBlockKind::Product { .. }
            | IrBlockKind::MinMax { .. }
            | IrBlockKind::Bias { .. }
            | IrBlockKind::Abs
            | IrBlockKind::Sqrt { .. }
            | IrBlockKind::Saturate { .. }
            | IrBlockKind::Switch { .. }
            | IrBlockKind::Integrator { .. }
            | IrBlockKind::UnitDelay { .. }
            | IrBlockKind::DiscreteIntegrator { .. }
            | IrBlockKind::Relay { .. }
            | IrBlockKind::TransportDelay { .. }
            | IrBlockKind::Mux { .. }
            | IrBlockKind::Demux { .. }
            | IrBlockKind::Selector { .. }
            | IrBlockKind::Scope
            | IrBlockKind::Display
            | IrBlockKind::Assertion { .. }
            | IrBlockKind::ToWorkspace { .. }
            | IrBlockKind::Outport { .. }
            | IrBlockKind::Terminator
    )
}

/// Pushes `log`, or one log per element `name(k)` when its signal is a vector (#164).
fn push_logs(logs: &mut Vec<IrLog>, log: IrLog, signals: &[IrSignal]) {
    let width = log
        .signal
        .and_then(|id| signals.iter().find(|s| s.id == id))
        .map_or(1, |s| s.width);
    if width <= 1 {
        logs.push(log);
        return;
    }
    for k in 1..=width as u32 {
        logs.push(IrLog {
            name: format!("{}({k})", log.name),
            element: Some(k),
            ..log.clone()
        });
    }
}
