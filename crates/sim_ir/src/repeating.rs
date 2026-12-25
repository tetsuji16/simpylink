//! Construct the same exact decimal breakpoint keys used by the scheduler.
use crate::decimal::Decimal;
use num_bigint::BigInt;

pub(crate) struct KnotSchedule {
    pub(crate) knots: Vec<(f64, String)>,
    pub(crate) events: Vec<(f64, String)>,
}

/// Includes zero and, if the final sample falls inside a segment, its next knot.
/// Only events inside the horizon are reported as scheduler breakpoints.
pub(crate) fn knots(times: &[f64], stop: f64, limit: usize) -> Result<KnotSchedule, &'static str> {
    if times.len() > 100_001 {
        return Err("too many Repeating Sequence parameter knots");
    }
    let stop_key = Decimal::from_float(stop);
    let decimals: Vec<_> = times.iter().map(|v| Decimal::from_float(*v)).collect();
    let scale = decimals
        .iter()
        .map(|v| v.scale)
        .chain([stop_key.scale])
        .max()
        .unwrap();
    let offsets: Vec<_> = decimals.iter().map(|v| v.at_scale(scale)).collect();
    let period = offsets.last().unwrap();
    let stop_tick = stop_key.at_scale(scale);
    let mut cycle = BigInt::from(0);
    let mut knots = vec![(0.0, "0".into())];
    let mut events = Vec::new();
    loop {
        for offset in &offsets[1..] {
            let tick = &cycle + offset;
            if knots.len() > limit {
                return Err(
                    "too many Repeating Sequence knots; increase period or shorten simulation",
                );
            }
            let decimal = format!("{tick}e-{scale}");
            let time: f64 = decimal
                .parse()
                .map_err(|_| "unrepresentable Repeating Sequence knot")?;
            if !time.is_finite()
                || time <= knots.last().unwrap().0
                || (tick < stop_tick && time >= stop)
                || (tick > stop_tick && time <= stop)
            {
                return Err(
                    "Repeating Sequence knots cannot be represented as distinct simulation times",
                );
            }
            knots.push((time, decimal.clone()));
            if tick <= stop_tick {
                events.push((time, decimal));
            }
            if tick >= stop_tick {
                return Ok(KnotSchedule { knots, events });
            }
        }
        cycle += period;
    }
}
