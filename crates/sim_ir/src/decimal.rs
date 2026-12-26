//! Exact arithmetic on shortest round-trip decimals of evaluated finite times.
//! The Python scheduler uses the same decimal-grid convention.
use num_bigint::BigInt;
pub(crate) struct Decimal {
    pub(crate) coefficient: BigInt,
    pub(crate) scale: u32,
}
impl Decimal {
    pub(crate) fn from_float(value: f64) -> Self {
        let text = value.to_string();
        let scale = text
            .split_once('.')
            .map_or(0, |(_, frac)| frac.len() as u32);
        let coefficient = text.replace('.', "").parse().expect("finite decimal");
        Self { coefficient, scale }
    }
    pub(crate) fn at_scale(&self, scale: u32) -> BigInt {
        &self.coefficient * BigInt::from(10u8).pow(scale - self.scale)
    }
}

/// Test integer divisibility without an f64 ratio, which can overflow or
/// round positive fractions to zero or large half-integers to integers.
pub(crate) fn is_multiple(value: f64, step: f64) -> bool {
    if !value.is_finite() || !step.is_finite() || step <= 0.0 {
        return false;
    }
    let value = Decimal::from_float(value);
    let step = Decimal::from_float(step);
    let scale = value.scale.max(step.scale);
    value.at_scale(scale) % step.at_scale(scale) == BigInt::from(0u8)
}

/// Compare the explicit step to the configured time span before rounding a
/// subtraction, e.g. 0.3 - 0.1 must accommodate a decimal step of 0.2.
pub(crate) fn step_fits_span(start: f64, stop: f64, step: f64) -> bool {
    if !start.is_finite() || !stop.is_finite() || !step.is_finite() || step <= 0.0 {
        return false;
    }
    let start = Decimal::from_float(start);
    let stop = Decimal::from_float(stop);
    let step = Decimal::from_float(step);
    let scale = start.scale.max(stop.scale).max(step.scale);
    step.at_scale(scale) <= stop.at_scale(scale) - start.at_scale(scale)
}

/// Divide the configured span by 50 in decimal arithmetic before converting
/// to f64, so a wide finite interval cannot overflow during subtraction.
pub(crate) fn automatic_step(start: f64, stop: f64) -> Option<f64> {
    if !start.is_finite() || !stop.is_finite() {
        return None;
    }
    let start = Decimal::from_float(start);
    let stop = Decimal::from_float(stop);
    let scale = start.scale.max(stop.scale);
    // /50 equals *2 /100; both operations are exact.
    let coefficient = (stop.at_scale(scale) - start.at_scale(scale)) * BigInt::from(2u8);
    format!("{coefficient}e-{}", scale + 2).parse().ok()
}

/// Whether a finite configured start time lies on a nonnegative sample grid.
/// Matches the runtime's exact decimal rate/offset identities.
pub(crate) fn is_sample_hit(time: f64, period: f64, offset: f64) -> bool {
    if !time.is_finite()
        || !period.is_finite()
        || period <= 0.0
        || !offset.is_finite()
        || offset < 0.0
        || offset >= period
    {
        return false;
    }
    let time = Decimal::from_float(time);
    let period = Decimal::from_float(period);
    let offset = Decimal::from_float(offset);
    let scale = time.scale.max(period.scale).max(offset.scale);
    let elapsed = time.at_scale(scale) - offset.at_scale(scale);
    elapsed >= BigInt::from(0u8) && elapsed % period.at_scale(scale) == BigInt::from(0u8)
}
