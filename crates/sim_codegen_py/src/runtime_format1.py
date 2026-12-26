

# ===========================================================================
# Fixed runtime (identical in every generated file; generator format 1)
# ===========================================================================
class SimulationError(Exception):
    """Raised when the simulation cannot continue."""


FIXED_METHODS = ("ode1", "ode2", "ode3", "ode4", "ode5")

# Explicit Runge-Kutta tableaus (DES-07 §2.3): method -> (c, A, b).
# A[i] holds the coefficients of stage i+1 (A has one row fewer than c).
_TABLEAUS = {
    "ode1": (
        [0.0],
        [],
        [1.0],
    ),
    "ode2": (
        [0.0, 1.0],
        [[1.0]],
        [1 / 2, 1 / 2],
    ),
    "ode3": (
        [0.0, 1 / 2, 3 / 4, 1.0],
        [[1 / 2], [0.0, 3 / 4], [2 / 9, 1 / 3, 4 / 9]],
        [2 / 9, 1 / 3, 4 / 9, 0.0],
    ),
    "ode4": (
        [0.0, 1 / 2, 1 / 2, 1.0],
        [[1 / 2], [0.0, 1 / 2], [0.0, 0.0, 1.0]],
        [1 / 6, 1 / 3, 1 / 3, 1 / 6],
    ),
    "ode5": (
        [0.0, 1 / 5, 3 / 10, 4 / 5, 8 / 9, 1.0, 1.0],
        [
            [1 / 5],
            [3 / 40, 9 / 40],
            [44 / 45, -56 / 15, 32 / 9],
            [19372 / 6561, -25360 / 2187, 64448 / 6561, -212 / 729],
            [9017 / 3168, -355 / 33, 46732 / 5247, 49 / 176, -5103 / 18656],
            [35 / 384, 0.0, 500 / 1113, 125 / 192, -2187 / 6784, 11 / 84],
        ],
        [35 / 384, 0.0, 500 / 1113, 125 / 192, -2187 / 6784, 11 / 84, 0.0],
    ),
}


def fixed_step(fun, t, h, x, method):
    """One explicit Runge-Kutta step of size h from (t, x)."""
    c, a, b = _TABLEAUS[method]
    x = np.asarray(x, dtype=float)
    k = []
    for i, ci in enumerate(c):
        row = a[i - 1] if i > 0 else ()
        stage = x
        for j, aij in enumerate(row):
            stage = stage + h * aij * k[j]
        k.append(np.asarray(fun(t + ci * h, stage), dtype=float))
    out = x
    for bi, ki in zip(b, k):
        out = out + h * bi * ki
    return out


def major_time_points(at_time=None, exact=False):
    """Return sorted (t, is_output, hit_rate_indices), plus exact tick when requested."""
    # Treat configured decimal grid values as exact until each tick is emitted.
    # This aligns 3 * 0.1 with 2 * 0.15 without flattening nearby valid ticks.
    from fractions import Fraction

    breakpoints = globals().get("SCHEDULE_BREAKPOINTS", BREAKPOINTS)
    values = [START_TIME, STOP_TIME, OUTPUT_STEP, *breakpoints]
    values.extend(v for rate in DISCRETE_RATES for v in rate)
    if FIXED_STEP is not None:
        values.append(FIXED_STEP)
    decimals = globals().get("SCHEDULE_TIME_DECIMALS", {})
    fractions = {v: Fraction(decimals.get(v, str(v))) for v in values}
    auto_span = FIXED_STEP is not None and globals().get("AUTO_SPAN_STEP", False)
    auto_step = (fractions[STOP_TIME] - fractions[START_TIME]) / 50 if auto_span else None
    scale = math.lcm(*(r.denominator for r in fractions.values()), auto_step.denominator if auto_span else 1)
    ticks = {v: r.numerator * (scale // r.denominator) for v, r in fractions.items()}
    start, stop = ticks[START_TIME], ticks[STOP_TIME]

    # A direct compute_outputs caller can ask for a single emitted float.
    # Locate its neighbors using the actual binary value, not its decimal string:
    # a decimal tick may round to that float without equaling it as a rational.
    query_ratio = at_time.as_integer_ratio() if at_time is not None else None

    def grid(origin, step):
        # Jump to the first in-range tick; never iterate up to a late start.
        first = max(0, -((origin - start) // step))
        last = (stop - origin) // step
        if query_ratio is not None:
            num, den = query_ratio
            center = (num * scale - origin * den) // (step * den)
            center = max(first, min(last, center))
            # Check both sides, including a second tick when two collapse to
            # the same float at a clipped endpoint or a rounding midpoint.
            first, last = max(first, center - 1), min(last, center + 2)
        previous = None
        for k in range(first, last + 1):
            tick = origin + k * step
            value = tick / scale
            if at_time is not None and value != at_time:
                continue
            if value == previous:
                raise SimulationError("distinct major times are not representable as floats")
            previous = value
            yield tick

    events = [(t, "output", None) for t in grid(start, ticks[OUTPUT_STEP])]
    if at_time is None or at_time == STOP_TIME:
        events.append((stop, "output", None))
    events.extend((ticks[t], "break", None) for t in breakpoints if start <= ticks[t] <= stop and (at_time is None or at_time == float(t)))
    for index, (period, offset) in enumerate(DISCRETE_RATES):
        events.extend((t, "hit", index) for t in grid(ticks[offset], ticks[period]))
    if auto_span:
        # Automatic grid points are integration subdivisions, not user events.
        # If one rounds onto a semantic event, retain that event's exact identity.
        # Genuine collisions between user events or explicit fixed steps still fail.
        occupied = {tick / scale for tick, _, _ in events}
        step = auto_step.numerator * (scale // auto_step.denominator)
        # Distinct automatic subdivisions may also round to the same float.
        # Keep the exact tick nearest that binary float; on a tie keep the
        # earlier tick. The integer distance has a common denominator for
        # every candidate of this float, so no floating tolerance is needed.
        nearest = {}
        for k in range(51):
            tick = start + k * step
            value = tick / scale
            if (at_time is not None and value != at_time) or value in occupied:
                continue
            num, den = value.as_integer_ratio()
            candidate = (abs(tick * den - num * scale), tick)
            if value not in nearest or candidate < nearest[value]:
                nearest[value] = candidate
        events.extend((tick, "step", None) for _, tick in nearest.values())
    elif FIXED_STEP is not None:
        events.extend((t, "step", None) for t in grid(start, ticks[FIXED_STEP]))
    events.sort(key=lambda e: e[0])
    points = []
    previous_tick = None
    for tick, kind, index in events:
        if tick == previous_tick:
            t, is_output, hits = points[-1][:3]
        else:
            t = tick / scale
            if points and t == points[-1][0]:
                raise SimulationError("distinct major times are not representable as floats")
            is_output, hits = False, ()
            points.append((t, is_output, hits))
            previous_tick = tick
        if kind == "output":
            is_output = True
        if kind == "hit" and index not in hits:
            hits = hits + (index,)
        point = (t, is_output, hits)
        points[-1] = (*point, Fraction(tick, scale)) if exact else point
    return points


def _zero_crossing_events(t_cur, x_cur, d_hold, t_seg):
    """Terminal crossings and departure from an exactly-zero plateau."""
    if NUM_ZERO_CROSSINGS == 0:
        return None
    g0 = zero_crossing_signals(t_cur, x_cur, d_hold, t_seg)
    events = []
    for i in range(NUM_ZERO_CROSSINGS):
        if g0[i] == 0.0:
            # Re-arm this signal when it leaves zero. Skipping it for the
            # interval loses subsequent crossings of a rounded zero plateau.
            # This pure sign predicate is safe for non-monotonic locator calls.
            g = (lambda i: lambda tt, xx: -1.0 if zero_crossing_signals(tt, xx, d_hold, t_seg)[i] == 0.0 else 1.0)(i)
            g.direction = 1
        else:
            g = (lambda i: lambda tt, xx: zero_crossing_signals(tt, xx, d_hold, t_seg)[i])(i)
        g.terminal = True
        events.append(g)
    return events or None


def integrate_interval(t, t_next, x, d_hold):
    """Integrate from t to t_next, restarting the solver at each zero crossing."""
    def solve(t0, t1, x0, events, start_side=None, end_side=None):
        def rhs(tt, xx):
            if start_side is not None and tt == t0:
                tt = start_side
            if end_side is not None and tt == t1:
                tt = end_side
            return compute_derivatives(tt, xx, d_hold, t)

        sol = solve_ivp(
            rhs,
            (t0, t1),
            x0,
            method=SOLVER,
            rtol=REL_TOL,
            atol=ABS_TOL,
            max_step=MAX_STEP,
            events=events,
        )
        if not sol.success:
            raise SimulationError(
                f"solver failed between t={t!r} and t={t_next!r}: {sol.message}"
            )
        return sol

    t_cur, x_cur = t, x
    for _ in range(1000):
        sol = solve(t_cur, t_next, x_cur, _zero_crossing_events(t_cur, x_cur, d_hold, t))
        if sol.status != 1:
            x_cur = sol.y[:, -1].copy()
            break
        t_event = sol.t[-1]
        if not (t_cur <= t_event <= t_next):
            raise SimulationError("solver returned an invalid zero crossing time")
        # Re-integrate through the accepted event, using the left-side time
        # for an endpoint derivative. Do not accept the locator's trial state
        # across a discontinuity, or remove elapsed time near the root.
        if t_event > t_cur:
            before = math.nextafter(t_event, t_cur)
            x_cur = solve(t_cur, t_event, x_cur, None, end_side=before).y[:, -1].copy()
        else:
            x_cur = sol.y[:, -1].copy()
        if t_event == t_next:
            break
        # Advance by exactly one representable instant, integrating the state
        # over that interval with the right-side time at the initial endpoint.
        # No distinct representable sample lies between these endpoints.
        after = math.nextafter(t_event, t_next)
        x_cur = solve(t_event, after, x_cur, None, start_side=after).y[:, -1].copy()
        t_cur = after
        if t_cur == t_next:
            break
    else:
        raise SimulationError(f"too many zero crossings between t={t!r} and t={t_next!r}")
    return x_cur


def simulate():
    """Run the simulation and return (times, values) as NumPy arrays."""
    x = np.array(X0, dtype=float)
    d = np.array(D0, dtype=float)
    times = []
    rows = []
    delay_keys = globals().get("_DELAY_TIME_KEYS")
    check_assertions = globals().get("_check_assertions")
    warned_assertions = {} if check_assertions is not None else None
    points = major_time_points(exact=delay_keys is not None)
    try:
        for i, point in enumerate(points):
            t, is_output, hits = point[:3]
            if delay_keys is not None:
                delay_keys.clear()
                delay_keys[t] = point[3]
                if i + 1 < len(points):
                    next_point = points[i + 1]
                    delay_keys[next_point[0]] = next_point[3]
            y = compute_outputs(t, x, d, t, hits)
            if check_assertions is not None:
                check_assertions(t, y, hits, i == 0, warned_assertions)
            if is_output:
                times.append(t)
                rows.append(log_values(y))
            if hits:
                d = update_discrete_states(t, x, d, y, hits)
            if i + 1 < len(points) and NUM_CONT_STATES > 0:
                t_next = points[i + 1][0]
                d_hold = d
                if SOLVER in FIXED_METHODS:
                    x = fixed_step(
                        lambda tt, xx: compute_derivatives(tt, xx, d_hold, t),
                        t,
                        t_next - t,
                        x,
                        SOLVER,
                    )
                elif SOLVER != "discrete":
                    x = integrate_interval(t, t_next, x, d_hold)
        return np.array(times, dtype=float), np.array(rows, dtype=float).reshape(len(times), len(LOG_CHANNELS))
    finally:
        if delay_keys is not None:
            delay_keys.clear()
        # Emit bounded first-failure records at completion, after solver logs.
        # Both successful and failed runs can report the preceding warnings.
        if warned_assertions:
            for i, warning in enumerate(warned_assertions.values()):
                if i == 256:
                    break
                print("SIMPYLINK:ASSERTION_WARNING " + json.dumps(warning), file=sys.stderr, flush=True)
            if len(warned_assertions) > 256:
                print("SIMPYLINK:ASSERTION_WARNING_OMITTED " + str(len(warned_assertions) - 256), file=sys.stderr, flush=True)


def _format_number(value):
    return repr(float(value))


def write_results(out_dir, times, values, status="ok", error=None):
    """Write results.csv and results.meta.json into out_dir."""
    os.makedirs(out_dir, exist_ok=True)
    csv_path = os.path.join(out_dir, "results.csv")
    with open(csv_path, "w", encoding="utf-8", newline="\n") as f:
        f.write(",".join(["time"] + [c["name"] for c in LOG_CHANNELS]) + "\n")
        for t, row in zip(times, values):
            f.write(",".join(_format_number(v) for v in [t, *row]) + "\n")
    meta = {
        "format": "simpylink-results",
        "format_version": 1,
        "model": MODEL_NAME,
        "status": status,
        "error": error,
        "num_samples": len(times),
        "channels": LOG_CHANNELS,
    }
    with open(os.path.join(out_dir, "results.meta.json"), "w", encoding="utf-8", newline="\n") as f:
        json.dump(meta, f, indent=2)
        f.write("\n")


def main(argv=None):
    parser = argparse.ArgumentParser(description=f"Simulate model {MODEL_NAME!r}.")
    parser.add_argument("--out-dir", default="results", help="directory for results.csv")
    args = parser.parse_args(argv)
    print("SIMPYLINK:START", flush=True)
    try:
        times, values = simulate()
    except Exception as exc:  # report every failure to the caller
        write_results(args.out_dir, [], [], status="error", error=f"{type(exc).__name__}: {exc}")
        print(f"SIMPYLINK:ERROR {type(exc).__name__}: {exc}", file=sys.stderr, flush=True)
        traceback.print_exc()
        return 1
    write_results(args.out_dir, times, values)
    print(f"SIMPYLINK:DONE samples={len(times)}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
