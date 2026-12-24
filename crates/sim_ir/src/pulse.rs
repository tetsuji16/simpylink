//! Exact decimal pulse breakpoint clipping and collision detection.
use num_bigint::BigInt;
struct Decimal {
    coefficient: BigInt,
    scale: u32,
}
impl Decimal {
    fn from_float(value: f64) -> Self {
        let text = value.to_string();
        let scale = text
            .split_once('.')
            .map_or(0, |(_, frac)| frac.len() as u32);
        let coefficient = text.replace('.', "").parse().expect("finite decimal");
        Self { coefficient, scale }
    }
    fn at_scale(&self, scale: u32) -> BigInt {
        &self.coefficient * BigInt::from(10u8).pow(scale - self.scale)
    }
}
const COLLISION: &str = "pulse edges cannot be represented as distinct simulation times";
const TOO_MANY: &str = "too many pulse edges; increase the period or shorten the simulation";
pub(crate) struct PulseBreakpoints {
    pub initial_high: bool,
    pub times: Vec<(f64, String)>,
}

pub(crate) fn breakpoints(
    start: f64,
    stop: f64,
    delay: f64,
    period: f64,
    width_percent: f64,
    limit: usize,
) -> Result<PulseBreakpoints, &'static str> {
    let start_decimal = Decimal::from_float(start);
    let stop_decimal = Decimal::from_float(stop);
    let delay = Decimal::from_float(delay);
    let period = Decimal::from_float(period);
    let width = Decimal::from_float(width_percent);
    let high = Decimal {
        coefficient: &period.coefficient * &width.coefficient,
        scale: period.scale + width.scale + 2,
    };
    let scale = [
        start_decimal.scale,
        stop_decimal.scale,
        delay.scale,
        period.scale,
        high.scale,
    ]
    .into_iter()
    .max()
    .unwrap();
    let start_tick = start_decimal.at_scale(scale);
    let stop_tick = stop_decimal.at_scale(scale);
    let delay_tick = delay.at_scale(scale);
    let period_tick = period.at_scale(scale);
    let high_tick = high.at_scale(scale);
    let initial_high =
        start_tick >= delay_tick && ((&start_tick - &delay_tick) % &period_tick) < high_tick;
    let mut rise = if start_tick > delay_tick {
        &delay_tick + ((&start_tick - &delay_tick) / &period_tick) * &period_tick
    } else {
        delay_tick
    };
    let mut times = Vec::new();
    let mut previous = start;
    while rise <= stop_tick {
        let fall = &rise + &high_tick;
        for tick in [&rise, &fall] {
            if tick <= &start_tick || tick > &stop_tick {
                continue;
            }
            if times.len() == limit {
                return Err(TOO_MANY);
            }
            let decimal = format!("{tick}e-{scale}");
            let time = decimal.parse::<f64>().map_err(|_| COLLISION)?;
            if !time.is_finite() || time <= previous || (time >= stop && tick != &stop_tick) {
                return Err(COLLISION);
            }
            previous = time;
            times.push((time, decimal));
        }
        rise += &period_tick;
    }
    Ok(PulseBreakpoints {
        initial_high,
        times,
    })
}
