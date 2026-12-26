//! Waveform cursor samples and measurements, independent of plot decimation.
#[derive(Debug, Clone, Default)]
pub(super) struct Cursors {
    pub enabled: bool,
    pub channel: usize,
    pub active: usize,
    pub samples: [usize; 2],
    pub dragging: Option<usize>,
    generation: Option<u64>,
    valid_time: bool,
}

impl Cursors {
    /// Validate the original time axis once per result generation. Do not sort
    /// (which would detach time and value rows) or silently invent missing data.
    pub fn update(&mut self, generation: u64, time: &[f64], channels: usize) {
        if self.generation != Some(generation) {
            self.generation = Some(generation);
            self.valid_time = !time.is_empty()
                && time.iter().all(|t| t.is_finite())
                && time.windows(2).all(|w| w[0] <= w[1]);
            self.channel = 0;
            self.reset_positions(time.len());
        }
        if self.channel >= channels {
            self.channel = 0;
            self.reset_positions(time.len());
        }
    }

    pub fn usable(&self, channels: usize) -> bool {
        self.valid_time && channels > 0
    }

    fn reset_positions(&mut self, len: usize) {
        self.active = 0;
        self.dragging = None;
        let last = len.saturating_sub(1);
        self.samples = [last / 4, last - last / 4];
    }

    pub fn select_channel(&mut self, channel: usize, len: usize) {
        if self.channel != channel {
            self.channel = channel;
            self.reset_positions(len);
        }
    }

    pub fn step(&mut self, len: usize, right: bool) {
        let index = &mut self.samples[self.active];
        *index = if right {
            index.saturating_add(1).min(len.saturating_sub(1))
        } else {
            index.saturating_sub(1)
        };
    }

    /// Closest cursor to the pointer's time; equal distance retains the active
    /// cursor, including when both occupy the same time.
    #[cfg(test)]
    pub fn pick(&self, time: &[f64], x: f64) -> usize {
        self.pick_mapped(time, x, |t| t)
    }

    /// Compare original cursor rows in the same coordinate space the plot uses.
    pub fn pick_mapped(&self, time: &[f64], x: f64, map: impl Fn(f64) -> f64) -> usize {
        let (a, b) = (map(time[self.samples[0]]), map(time[self.samples[1]]));
        if a == b {
            return self.active;
        }
        // Outside the cursor interval, ordering determines the closest
        // endpoint without subtracting opposite-signed huge values.
        if x <= a.min(b) {
            return usize::from(b < a);
        }
        if x >= a.max(b) {
            return usize::from(b > a);
        }
        let a = (a - x).abs();
        let b = (b - x).abs();
        if a < b {
            0
        } else if b < a {
            1
        } else {
            self.active
        }
    }

    #[cfg(test)]
    pub fn place(&mut self, time: &[f64], x: f64, cursor: usize) {
        self.place_mapped(time, x, cursor, |t| t);
    }

    /// Select a raw sample by rendered coordinate; inverse rounding cannot
    /// change a midpoint tie or detach a time from its original value row.
    pub fn place_mapped(&mut self, time: &[f64], x: f64, cursor: usize, map: impl Fn(f64) -> f64) {
        if let Some(i) = nearest_mapped_sample(time, x, map) {
            self.active = cursor;
            self.samples[cursor] = i;
        }
    }
}

/// Nearest recorded sample, including rows where the amplitude is missing.
/// Ties select the earlier row. Time must already be finite and sorted.
#[cfg(test)]
#[cfg(test)]
fn nearest_sample(time: &[f64], x: f64) -> Option<usize> {
    nearest_mapped_sample(time, x, |t| t)
}

fn nearest_mapped_sample(time: &[f64], x: f64, map: impl Fn(f64) -> f64) -> Option<usize> {
    if time.is_empty() || !x.is_finite() {
        return None;
    }
    // The axis map is nondecreasing. The binary search retains raw sample
    // indices and does not allocate or materialize a second time axis.
    let i = time.partition_point(|t| map(*t) < x);
    let chosen = if i == 0 {
        0
    } else if i == time.len() || (x - map(time[i - 1])).abs() <= (map(time[i]) - x).abs() {
        i - 1
    } else {
        i
    };
    // Equal raw timestamps, or distinct times that project to the same
    // floating-point coordinate, retain the first original row.
    let coordinate = map(time[chosen]);
    Some(time.partition_point(|t| map(*t) < coordinate))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CursorPoint {
    pub time: f64,
    pub value: Option<f64>,
}

pub(super) fn point(time: &[f64], values: &[f64], index: usize) -> Option<CursorPoint> {
    let t = *time.get(index)?;
    // Repeated times cannot identify a unique value on a vertical waveform
    // cursor (even if one duplicate happens to have a finite value).
    let duplicate =
        index.checked_sub(1).is_some_and(|i| time[i] == t) || time.get(index + 1) == Some(&t);
    let value = if duplicate {
        None
    } else {
        values.get(index).copied().filter(|v| v.is_finite())
    };
    Some(CursorPoint { time: t, value })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Metrics {
    pub dt: Option<f64>,
    pub dy: Option<f64>,
    pub rate: Option<f64>,
    pub slope: Option<f64>,
}

fn finite(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

/// Absolute deltas and ratio as specified by MathWorks Cursor Measurements;
/// zero/overflow denominators and unavailable amplitudes have no measurement.
pub(super) fn metrics(a: CursorPoint, b: CursorPoint) -> Metrics {
    let dt = finite((b.time - a.time).abs());
    let dy = a
        .value
        .zip(b.value)
        .and_then(|(a, b)| finite((b - a).abs()));
    let rate = dt.filter(|v| *v > 0.0).and_then(|dt| finite(1.0 / dt));
    let slope = dt
        .filter(|v| *v > 0.0)
        .zip(dy)
        .and_then(|(dt, dy)| finite(dy / dt));
    Metrics {
        dt,
        dy,
        rate,
        slope,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_actual_sample_and_tie() {
        let time = [0.0, 0.5, 1.0, 2.0];
        assert_eq!(nearest_sample(&time, 0.75), Some(1));
        assert_eq!(nearest_sample(&time, 0.8), Some(2));
        assert_eq!(nearest_sample(&time, -5.0), Some(0));
        assert_eq!(nearest_sample(&time, 5.0), Some(3));
        assert_eq!(nearest_sample(&time, f64::NAN), None);
        assert_eq!(nearest_sample(&[-f64::MAX, f64::MAX], 0.0), Some(0));
    }

    #[test]
    fn huge_outside_cursor_interval_and_duplicate_ties() {
        let time = [-1.7e308, -1.6e308, 1.7e308];
        let mut c = Cursors::default();
        c.update(1, &time, 1);
        c.samples = [0, 1];
        assert_eq!(c.pick(&time, time[2]), 1);
        c.samples = [1, 0];
        assert_eq!(c.pick(&time, time[2]), 0);
        let time = [-1.7e308, 1.6e308, 1.7e308];
        c.samples = [1, 2];
        assert_eq!(c.pick(&time, time[0]), 0);
        assert_eq!(nearest_sample(&[0.0, 0.0, 2.0], 0.5), Some(0));
        assert_eq!(nearest_sample(&[0.0, 2.0, 2.0], 3.0), Some(1));
        assert_eq!(nearest_sample(&[0.0, 2.0, 2.0], 2.0), Some(1));
    }

    #[test]
    fn mapped_midpoint_and_equal_projected_coordinates_use_original_earlier_rows() {
        let a = 1e308_f64;
        let b = a.next_up();
        let time = [a, b];
        let project = |t| if t == a { 0.0 } else { 1.0 };
        let mut cursors = Cursors::default();
        cursors.update(1, &time, 1);
        assert_eq!(cursors.pick_mapped(&time, 0.5, project), 0);
        cursors.place_mapped(&time, 0.5, 0, project);
        assert_eq!(cursors.samples[0], 0);
        cursors.place_mapped(&time, 0.51, 0, project);
        assert_eq!(cursors.samples[0], 1);
        cursors.place_mapped(&time, 0.5, 1, |_| 0.5);
        assert_eq!(cursors.samples[1], 0);
    }

    #[test]
    fn missing_and_duplicate_time_do_not_report_amplitude() {
        let time = [0.0, 0.5, 0.5, 1.0, 1.5];
        let values = [2.0, f64::NAN, 4.0, f64::INFINITY];
        for i in 1..time.len() {
            assert_eq!(point(&time, &values, i).unwrap().value, None);
        }
        assert_eq!(point(&time, &values, 0).unwrap().value, Some(2.0));
        assert_eq!(point(&time, &values, 9), None);
    }

    #[test]
    fn metrics_are_absolute_and_undefined_without_denominator_or_values() {
        let a = CursorPoint {
            time: 1.0,
            value: Some(6.0),
        };
        let b = CursorPoint {
            time: 0.5,
            value: Some(0.0),
        };
        assert_eq!(
            metrics(a, b),
            Metrics {
                dt: Some(0.5),
                dy: Some(6.0),
                rate: Some(2.0),
                slope: Some(12.0)
            }
        );
        assert_eq!(metrics(b, a), metrics(a, b));
        assert_eq!(
            metrics(a, a),
            Metrics {
                dt: Some(0.0),
                dy: Some(0.0),
                rate: None,
                slope: None
            }
        );
        let missing = CursorPoint {
            time: 0.5,
            value: None,
        };
        assert_eq!(
            metrics(a, missing),
            Metrics {
                dt: Some(0.5),
                dy: None,
                rate: Some(2.0),
                slope: None
            }
        );
        let huge = CursorPoint {
            time: f64::MAX,
            value: Some(f64::MAX),
        };
        let negative = CursorPoint {
            time: -f64::MAX,
            value: Some(-f64::MAX),
        };
        assert_eq!(
            metrics(huge, negative),
            Metrics {
                dt: None,
                dy: None,
                rate: None,
                slope: None
            }
        );
    }

    #[test]
    fn cursor_positions_reset_for_new_run_and_selected_channel() {
        let mut c = Cursors::default();
        let time = [0.0, 0.5, 1.0, 1.5, 2.0];
        c.update(1, &time, 2);
        assert!(c.usable(2));
        assert_eq!(c.samples, [1, 3]);
        c.place(&time, 2.0, 1);
        assert_eq!(c.samples, [1, 4]);
        c.step(time.len(), true);
        assert_eq!(c.samples, [1, 4]);
        c.step(time.len(), false);
        assert_eq!(c.samples, [1, 3]);
        c.place(&time, 1.0, 0);
        assert_eq!(c.samples, [2, 3]);
        c.select_channel(1, time.len());
        assert_eq!(c.samples, [1, 3]);
        c.place(&time, 2.0, 1);
        c.update(2, &[4.0], 2);
        assert_eq!(c.samples, [0, 0]);
        assert_eq!(c.channel, 0);
        c.update(3, &[0.0, f64::NAN], 2);
        assert!(!c.usable(2));
        c.update(4, &[2.0, 1.0], 2);
        assert!(!c.usable(2));
    }
}
