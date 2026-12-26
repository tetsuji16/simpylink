//! Scope window: data extraction (egui independent) and a Simulink-style view.
//!
//! The view follows the layout of the Simulink Scope: its own window with a
//! toolstrip (SCOPE / MEASUREMENTS), a dark figure with black axes, yellow
//! first signal, light-grey ticks and grid, and a status bar
//! ("Ready" … "Sample based  T=…"). Colours are approximations chosen by eye.
use crate::theme;
use crate::toolstrip::{btn, strip_frame, todo_btn, Builder, StripAction};
use crate::ui_icons::UiIcon;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Stroke, StrokeKind, Vec2};
use sim_core::ids::BlockId;
use sim_runner::{Channel, SimResults};
mod cursors;
use cursors::{metrics, point, Cursors};

/// One plotted series.
#[derive(Debug, Clone, PartialEq)]
pub struct ScopeSeries {
    /// Legend label.
    pub label: String,
    /// (time, value) samples.
    pub points: Vec<[f64; 2]>,
}

/// Series of a Scope block.
pub fn scope_series(results: &SimResults, sid: BlockId) -> Vec<ScopeSeries> {
    let mut chs: Vec<_> = results
        .channels
        .iter()
        .filter(|c| c.block_sid == sid.0)
        .collect();
    // Elements of a vector port stay together, in element order (#164).
    chs.sort_by_key(|c| (c.port, c.element));
    chs.iter()
        .map(|c| ScopeSeries {
            label: c.name.clone(),
            points: results
                .time
                .iter()
                .zip(&c.values)
                .filter(|(t, v)| t.is_finite() && v.is_finite())
                .map(|(t, v)| [*t, *v])
                .collect(),
        })
        .collect()
}

/// Reduces `points` (sorted by x) to at most `2 * buckets` points.
/// The x range is split into `buckets` equal parts; each part keeps its minimum and
/// its maximum point, in x order. Returns the input unchanged when it is short enough.
pub fn decimate_min_max(points: &[[f64; 2]], buckets: usize) -> Vec<[f64; 2]> {
    let axis = match (points.first(), points.last()) {
        (Some(first), Some(last))
            if first[0].is_finite() && last[0].is_finite() && first[0] <= last[0] =>
        {
            AxisMap::for_range(first[0], last[0])
        }
        _ => AxisMap::IDENTITY,
    };
    decimate_mapped(points, buckets, axis)
}

fn decimate_mapped(points: &[[f64; 2]], buckets: usize, axis: AxisMap) -> Vec<[f64; 2]> {
    if buckets == 0 {
        return vec![];
    }
    let capacity = buckets.saturating_mul(2);
    if points.len() <= capacity {
        return points.to_vec();
    }
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return vec![];
    };
    let (x0, x1) = (first[0], last[0]);
    let x0 = axis.display(x0);
    let span = axis.display(x1) - x0;
    if !span.is_finite() || span <= 0.0 {
        // All samples project to one x: retain extrema in original row order.
        let (mut lo, mut hi) = ((0, *first), (0, *first));
        for (i, &p) in points.iter().enumerate().skip(1) {
            if p[1] < lo.1[1] {
                lo = (i, p);
            }
            if p[1] > hi.1[1] {
                hi = (i, p);
            }
        }
        return if lo.0 == hi.0 {
            vec![lo.1]
        } else if lo.0 < hi.0 {
            vec![lo.1, hi.1]
        } else {
            vec![hi.1, lo.1]
        };
    }
    let mut out = Vec::with_capacity(capacity);
    let bucket_of = |x: f64| -> usize {
        let k = ((axis.display(x) - x0) / span * buckets as f64).floor();
        if k.is_nan() || k < 0.0 {
            0
        } else {
            (k as usize).min(buckets - 1)
        }
    };
    let mut i = 0;
    while i < points.len() {
        let k = bucket_of(points[i][0]);
        let (mut lo, mut hi) = ((i, points[i]), (i, points[i]));
        let mut j = i + 1;
        while j < points.len() && bucket_of(points[j][0]) == k {
            let p = points[j];
            if p[1] < lo.1[1] {
                lo = (j, p);
            }
            if p[1] > hi.1[1] {
                hi = (j, p);
            }
            j += 1;
        }
        if lo.0 == hi.0 {
            out.push(lo.1);
        } else if lo.0 < hi.0 {
            out.push(lo.1);
            out.push(hi.1);
        } else {
            out.push(hi.1);
            out.push(lo.1);
        }
        i = j;
    }
    out
}

/// The points of `points` (sorted by x) inside `[x0, x1]`, plus one neighbour on
/// each side so the line reaches the edges of the plot.
pub fn visible_points(points: &[[f64; 2]], x0: f64, x1: f64) -> &[[f64; 2]] {
    visible_mapped(points, x0, x1, AxisMap::IDENTITY)
}

fn visible_mapped(points: &[[f64; 2]], x0: f64, x1: f64, axis: AxisMap) -> &[[f64; 2]] {
    let start = points
        .partition_point(|p| axis.display(p[0]) < x0)
        .saturating_sub(1);
    let end = (points.partition_point(|p| axis.display(p[0]) <= x1) + 1).min(points.len());
    points.get(start..end).unwrap_or(&[])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DecimationKey {
    generation: u64,
    range: [u64; 2],
    width: usize,
    axis: Option<[u64; 2]>,
}

/// Decimated copies of a Scope's series for one view (#214). Recomputed only when
/// the data, visible x range, plot width or coordinate map changes.
#[derive(Debug, Clone, Default)]
pub struct DecimationCache {
    key: Option<DecimationKey>,
    lines: Vec<Vec<[f64; 2]>>,
    computations: u64,
}

impl DecimationCache {
    /// Points to draw for each series of `series` in the x range `[x0, x1]` on a
    /// plot `width_px` pixels wide. `data_generation` changes whenever the data does.
    pub fn lines(
        &mut self,
        data_generation: u64,
        series: &[ScopeSeries],
        x0: f64,
        x1: f64,
        width_px: usize,
    ) -> &[Vec<[f64; 2]>] {
        self.lines_in_space(data_generation, series, x0, x1, width_px, None)
    }

    // The cache stores raw points but visibility and buckets use exactly the
    // plotted x coordinate. Inverting viewport endpoints can round away an
    // entire group of nearly equal projected raw times around an extreme offset.
    fn lines_in_space(
        &mut self,
        data_generation: u64,
        series: &[ScopeSeries],
        x0: f64,
        x1: f64,
        width_px: usize,
        axis: Option<AxisMap>,
    ) -> &[Vec<[f64; 2]>] {
        let key = DecimationKey {
            generation: data_generation,
            range: [x0.to_bits(), x1.to_bits()],
            width: width_px,
            axis: axis.map(|map| [map.origin.to_bits(), map.unit.to_bits()]),
        };
        if self.key != Some(key) || self.lines.len() != series.len() {
            self.lines = series
                .iter()
                .map(|s| {
                    if let Some(map) = axis {
                        decimate_mapped(
                            visible_mapped(&s.points, x0, x1, map),
                            width_px.max(1),
                            map,
                        )
                    } else {
                        decimate_min_max(visible_points(&s.points, x0, x1), width_px.max(1))
                    }
                })
                .collect();
            self.key = Some(key);
            self.computations += 1;
        }
        &self.lines
    }
    /// Number of times the decimated lines were computed (for tests).
    pub fn computations(&self) -> u64 {
        self.computations
    }
}

// egui_plot's affine arithmetic needs a well-conditioned finite span. Keep
// ordinary plot coordinates intact, but use a stable power-of-two unit and
// origin for extreme ranges (including narrow ranges around a huge offset).
#[derive(Debug, Clone, Copy)]
struct AxisMap {
    origin: f64,
    unit: f64,
    normalized: bool,
}

impl AxisMap {
    const IDENTITY: Self = Self {
        origin: 0.0,
        unit: 1.0,
        normalized: false,
    };

    fn power_of_two_floor(value: f64) -> f64 {
        debug_assert!(value.is_finite() && value > 0.0);
        let bits = value.to_bits();
        let exponent = bits & 0x7ff0_0000_0000_0000;
        if exponent != 0 {
            f64::from_bits(exponent)
        } else {
            // Subnormal: use the highest set bit of the significand.
            f64::from_bits(1_u64 << (63 - bits.leading_zeros()))
        }
    }

    fn for_range(lo: f64, hi: f64) -> Self {
        let span = hi - lo;
        let magnitude = lo.abs().max(hi.abs());
        let ordinary = if span == 0.0 {
            magnitude <= 1e14
        } else {
            span.is_finite()
                && (1e-100..=1e100).contains(&span)
                && magnitude <= 1e100
                && span >= magnitude * (8.0 * f64::EPSILON)
        };
        if ordinary {
            return Self::IDENTITY;
        }

        let (origin, size) = if span == 0.0 {
            (lo, magnitude * f64::EPSILON)
        } else if lo < 0.0 && hi > 0.0 {
            // Preserve zero across both signs, including unequal magnitudes.
            // Scaling first avoids cancellation and a raw-span overflow.
            (0.0, magnitude)
        } else if span.is_finite() {
            // Center before scaling to preserve adjacent raw values at a
            // huge same-sign offset, without rounding two large quotients.
            (lo, span)
        } else {
            // Opposite-signed extrema can have no representable raw span.
            // Scaling about zero first makes both endpoints finite.
            (0.0, magnitude)
        };
        Self {
            origin,
            unit: Self::power_of_two_floor(size),
            normalized: true,
        }
    }

    fn display(self, raw: f64) -> f64 {
        if !self.normalized {
            return raw;
        }
        let delta = raw - self.origin;
        if delta.is_finite() {
            delta / self.unit
        } else {
            raw / self.unit - self.origin / self.unit
        }
    }

    // The inverse is intentionally unclamped for labels: a tick beyond the
    // representable raw domain cannot be presented as a real signal value.
    fn raw_unclamped(self, display: f64) -> f64 {
        if self.normalized {
            display.mul_add(self.unit, self.origin)
        } else {
            display
        }
    }

    // Visible-range and pointer queries may extend into the plot's margin;
    // saturate at the finite domain rather than lose its boundary sample.
    fn raw(self, display: f64) -> f64 {
        self.raw_unclamped(display).clamp(-f64::MAX, f64::MAX)
    }

    fn tick_label(self, display: f64) -> String {
        let raw = self.raw_unclamped(display);
        if !raw.is_finite() {
            String::new()
        } else if raw == 0.0 {
            "0".into()
        } else {
            // Shortest scientific representation that distinguishes adjacent
            // finite values. Never label normalized coordinates as raw data.
            format!("{raw:e}")
        }
    }

    fn display_range(self, lo: f64, hi: f64, margin: f64, constant: f64) -> [f64; 2] {
        let lo = self.display(lo);
        let hi = self.display(hi);
        if lo == hi {
            [lo - constant, hi + constant]
        } else {
            let m = (hi - lo) * margin;
            [lo - m, hi + m]
        }
    }

    fn raw_range(self, lo: f64, hi: f64) -> [f64; 2] {
        let mut lo = self.raw(lo);
        let mut hi = self.raw(hi);
        if lo == hi {
            // At extreme offsets the display margin can round to one raw
            // value. Use adjacent representable finite values if available.
            if lo.next_down().is_finite() {
                lo = lo.next_down();
            }
            if hi.next_up().is_finite() {
                hi = hi.next_up();
            }
        }
        [lo, hi]
    }
}

#[derive(Debug, Clone, Copy)]
struct ScopeGeometry {
    x: AxisMap,
    y: AxisMap,
    bounds: [f64; 4], // display coordinates
    raw_extrema: [f64; 4],
}

impl ScopeGeometry {
    fn from_series(series: &[ScopeSeries]) -> Option<Self> {
        let mut xs = [f64::INFINITY, f64::NEG_INFINITY];
        let mut ys = xs;
        for &[x, y] in series.iter().flat_map(|s| &s.points) {
            if x.is_finite() && y.is_finite() {
                xs = [xs[0].min(x), xs[1].max(x)];
                ys = [ys[0].min(y), ys[1].max(y)];
            }
        }
        if !xs[0].is_finite() {
            return None;
        }
        let x = AxisMap::for_range(xs[0], xs[1]);
        let y = AxisMap::for_range(ys[0], ys[1]);
        let [x0, x1] = x.display_range(xs[0], xs[1], 0.0, 0.5);
        let [y0, y1] = y.display_range(ys[0], ys[1], 0.05, 1.0);
        Some(Self {
            x,
            y,
            bounds: [x0, x1, y0, y1],
            raw_extrema: [xs[0], xs[1], ys[0], ys[1]],
        })
    }

    fn empty() -> Self {
        Self {
            x: AxisMap::IDENTITY,
            y: AxisMap::IDENTITY,
            bounds: [-0.5, 0.5, -1.0, 1.0],
            raw_extrema: [-0.5, 0.5, -1.0, 1.0],
        }
    }
}

/// (xmin, xmax, ymin, ymax) with 5 % y margin where representable.
/// Returns finite raw bounds; painting uses the corresponding display range.
pub fn autoscale_bounds(series: &[ScopeSeries]) -> Option<(f64, f64, f64, f64)> {
    let g = ScopeGeometry::from_series(series)?;
    let [x0, x1, y0, y1] = g.bounds;
    let [x0, x1] = g.x.raw_range(x0, x1);
    let [y0, y1] = g.y.raw_range(y0, y1);
    // An asymmetric huge raw range can round distinct endpoints to the same
    // displayed value near one edge. Never contract past an original extremum
    // when converting display margins back to the finite raw domain.
    let [xmin, xmax, ymin, ymax] = g.raw_extrema;
    Some((x0.min(xmin), x1.max(xmax), y0.min(ymin), y1.max(ymax)))
}

/// Line colours in the order Simulink's Scope assigns them to signals.
pub const SCOPE_COLORS: [Color32; 7] = [
    Color32::from_rgb(0xFF, 0xFF, 0x11),
    Color32::from_rgb(0x13, 0x9F, 0xFF),
    Color32::from_rgb(0xFF, 0x69, 0x29),
    Color32::from_rgb(0x64, 0xD4, 0x13),
    Color32::from_rgb(0xB7, 0x46, 0xFF),
    Color32::from_rgb(0x0F, 0xFF, 0xFF),
    Color32::from_rgb(0xFF, 0x13, 0xA6),
];
/// Figure (window) background.
pub const FIGURE_BG: Color32 = Color32::from_rgb(0x28, 0x28, 0x28);
/// Axes background.
pub const AXES_BG: Color32 = Color32::BLACK;
/// Tick labels and axes box.
pub const AXES_FG: Color32 = Color32::from_rgb(0xAF, 0xAF, 0xAF);
/// Grid lines.
pub const GRID: Color32 = Color32::from_rgb(0x50, 0x50, 0x50);
/// Warning text: the model changed after the run that produced the results.
pub const STALE_FG: Color32 = Color32::from_rgb(0xE8, 0x9A, 0x1E);

/// Colour of the `i`-th signal.
pub fn signal_color(i: usize) -> Color32 {
    SCOPE_COLORS[i % SCOPE_COLORS.len()]
}

/// "Nice" grid step (1, 2 or 5 × 10^k) giving about `target` divisions of `span`.
pub fn nice_step(span: f64, target: f64) -> f64 {
    if !(span.is_finite() && span > 0.0 && target.is_finite() && target > 0.0) {
        return 1.0;
    }
    nice_step_from_raw(span / target)
}

fn nice_step_from_raw(raw: f64) -> f64 {
    // A subnormal division can round to zero, or a tiny target can make
    // the desired step infinite. Return a representable positive spacing.
    let raw = raw.clamp(f64::from_bits(1), f64::MAX);
    let mag = 10f64.powf(raw.log10().floor());
    if !mag.is_finite() || mag == 0.0 {
        return raw;
    }
    let f = raw / mag;
    let m = if f <= 1.0 {
        1.0
    } else if f <= 2.0 {
        2.0
    } else if f <= 5.0 {
        5.0
    } else {
        10.0
    };
    let step = m * mag;
    if step.is_finite() && step > 0.0 {
        step
    } else {
        raw
    }
}

/// Single-level grid like Simulink's Scope (about `target` divisions).
fn scope_grid(input: egui_plot::GridInput, target: f64) -> Vec<egui_plot::GridMark> {
    let (lo, hi) = input.bounds;
    if !(lo.is_finite() && hi.is_finite() && lo < hi && target.is_finite() && target > 0.0) {
        return vec![];
    }
    let span = hi - lo;
    let raw = if span.is_finite() {
        span / target
    } else {
        // Divide first when the two finite bounds have a difference larger
        // than f64::MAX; the desired spacing may still be representable.
        hi / target - lo / target
    };
    let step = nice_step_from_raw(raw);
    let first = (lo / step).ceil();
    let last = (hi / step).floor();
    let intervals = last - first;
    const MAX_MARKS: usize = 1000;
    if !intervals.is_finite() || intervals < 0.0 || intervals >= MAX_MARKS as f64 {
        return vec![];
    }
    let mut marks = Vec::with_capacity(intervals as usize + 1);
    for offset in 0..=intervals as usize {
        let value = (first + offset as f64) * step;
        // Large grid indices may round to the same floating-point value.
        // Do not emit a duplicate, an overflowed mark, or one outside the axes.
        if value.is_finite()
            && lo <= value
            && value <= hi
            && marks
                .last()
                .is_none_or(|mark: &egui_plot::GridMark| mark.value < value)
        {
            marks.push(egui_plot::GridMark {
                value,
                step_size: step,
            });
        }
    }
    marks
}

/// Mouse mode of the axes (Zoom & Pan section).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScopeMode {
    /// Drag a box to zoom both axes; click to zoom in ×2.
    ZoomIn,
    /// Drag/click to zoom the time axis only.
    ZoomX,
    /// Drag/click to zoom the y axis only.
    ZoomY,
    /// Drag to pan (default).
    #[default]
    Pan,
}

/// Commands from a Scope window to the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeAction {
    /// "Settings" — open the Scope block parameters.
    Parameters,
    /// Start a simulation run.
    Run,
    /// Stop the running simulation.
    Stop,
}

// Use the normal grid in display space, then reproject only actual finite raw
// values. Near adjacent huge raw values, several display marks can round to
// one sample; emit its exact projected coordinate at most once.
fn axis_grid(input: egui_plot::GridInput, target: f64, axis: AxisMap) -> Vec<egui_plot::GridMark> {
    if !axis.normalized {
        return scope_grid(input, target);
    }
    let (lo, hi) = input.bounds;
    let mut out = Vec::new();
    for mark in scope_grid(input, target) {
        let raw = axis.raw_unclamped(mark.value);
        let value = axis.display(raw);
        if raw.is_finite()
            && value.is_finite()
            && lo <= value
            && value <= hi
            && out
                .last()
                .is_none_or(|prev: &egui_plot::GridMark| prev.value < value)
        {
            out.push(egui_plot::GridMark {
                value,
                step_size: mark.step_size,
            });
        }
    }
    out
}

fn axis_hints(is_x: bool, map: AxisMap) -> egui_plot::AxisHints<'static> {
    let hints = if is_x {
        egui_plot::AxisHints::new_x().label_spacing(egui::Rangef::new(28.0, 36.0))
    } else {
        egui_plot::AxisHints::new_y()
    }
    .tick_label_color(AXES_FG);
    if map.normalized {
        hints.formatter(move |mark, _| map.tick_label(mark.value))
    } else {
        hints
    }
}

/// Information the Scope window shows but does not own.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScopeInfo {
    /// True while a simulation is running.
    pub running: bool,
    /// Simulation time of the last sample, if any results exist.
    pub sim_time: Option<f64>,
    /// True when the model was edited after the run that produced the results.
    pub stale: bool,
    /// Changes whenever the results change; keys the decimation cache (#214).
    pub data_generation: u64,
}

/// Per-window view state.
#[derive(Debug, Clone, Default)]
pub struct ScopeView {
    /// Selected tab (input port index).
    pub tab: usize,
    /// Mouse mode of the plot (zoom or pan).
    pub mode: ScopeMode,
    /// True to show the legend.
    pub legend: bool,
    pending: Option<[f64; 4]>, // display coordinates
    geometry: Option<(u64, ScopeGeometry)>,
    press: Option<Pos2>,
    autoscale: bool,
    decimation: DecimationCache,
    cursors: Cursors,
}

/// New bounds (x0, x1, y0, y1) after a zoom gesture from `a` to `b` in plot
/// coordinates, given the current bounds. A tiny drag counts as a click,
/// which zooms ×2 about `b` on the axes the mode allows.
pub fn zoom_bounds(mode: ScopeMode, a: [f64; 2], b: [f64; 2], cur: [f64; 4]) -> Option<[f64; 4]> {
    let [x0, x1, y0, y1] = cur;
    let (w, h) = (x1 - x0, y1 - y0);
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return None;
    }
    let click = (a[0] - b[0]).abs() < w * 0.01 && (a[1] - b[1]).abs() < h * 0.01;
    let (zx, zy) = match mode {
        ScopeMode::ZoomIn => (true, true),
        ScopeMode::ZoomX => (true, false),
        ScopeMode::ZoomY => (false, true),
        ScopeMode::Pan => return None,
    };
    let (nx0, nx1) = if !zx {
        (x0, x1)
    } else if click {
        (b[0] - w / 4.0, b[0] + w / 4.0)
    } else {
        (a[0].min(b[0]), a[0].max(b[0]))
    };
    let (ny0, ny1) = if !zy {
        (y0, y1)
    } else if click {
        (b[1] - h / 4.0, b[1] + h / 4.0)
    } else {
        (a[1].min(b[1]), a[1].max(b[1]))
    };
    if ![nx0, nx1, ny0, ny1].iter().all(|v| v.is_finite())
        || !(nx1 - nx0).is_finite()
        || !(ny1 - ny0).is_finite()
        || nx1 - nx0 <= 0.0
        || ny1 - ny0 <= 0.0
    {
        return None;
    }
    Some([nx0, nx1, ny0, ny1])
}

fn scope_toolstrip(ui: &mut egui::Ui, view: &mut ScopeView, info: &ScopeInfo) -> Vec<ScopeAction> {
    let (_, body, clicked) = strip_frame(ui, "scope", &["SCOPE", "MEASUREMENTS"], view.tab);
    if let Some(i) = clicked {
        view.tab = i;
    }
    let mut b = Builder::new(ui, body);
    if view.tab == 0 {
        b.section("CONFIGURATION", |b| {
            b.big(btn(
                "sc-settings",
                UiIcon::ModelSettings,
                "Settings",
                true,
                "Scope block parameters",
                StripAction::ScopeSettings,
            ));
            b.big(todo_btn("sc-style", UiIcon::Style, "Style"));
        });
        b.section("SIMULATE", |b| {
            b.big(btn(
                "sc-run",
                UiIcon::Run,
                "Run",
                !info.running,
                "Run (Ctrl+T)",
                StripAction::Run,
            ));
            b.big(btn(
                "sc-stop",
                UiIcon::Stop,
                "Stop",
                info.running,
                "Stop",
                StripAction::Stop,
            ));
        });
        let m = view.mode;
        b.section("ZOOM & PAN", |b| {
            b.smalls(vec![
                btn(
                    "sc-zin",
                    UiIcon::ZoomIn,
                    "Zoom In",
                    true,
                    "Drag a box or click to zoom",
                    StripAction::ScopeZoomIn,
                )
                .checked(m == ScopeMode::ZoomIn),
                btn(
                    "sc-zx",
                    UiIcon::ZoomX,
                    "Zoom X",
                    true,
                    "Zoom the time axis",
                    StripAction::ScopeZoomX,
                )
                .checked(m == ScopeMode::ZoomX),
                btn(
                    "sc-zy",
                    UiIcon::ZoomY,
                    "Zoom Y",
                    true,
                    "Zoom the y axis",
                    StripAction::ScopeZoomY,
                )
                .checked(m == ScopeMode::ZoomY),
            ]);
            b.smalls(vec![btn(
                "sc-pan",
                UiIcon::Pan,
                "Pan",
                true,
                "Drag to pan",
                StripAction::ScopePan,
            )
            .checked(m == ScopeMode::Pan)]);
            b.big(btn(
                "sc-auto",
                UiIcon::FitView,
                "Scale X & Y\nAxes Limits",
                true,
                "Scale X & Y axes limits to the data (autoscale)",
                StripAction::ScopeAutoscale,
            ));
        });
        let legend = view.legend;
        b.section("DISPLAY", |b| {
            b.big(
                btn(
                    "sc-legend",
                    UiIcon::Legend,
                    "Legend",
                    true,
                    "Show or hide the legend",
                    StripAction::ScopeLegend,
                )
                .checked(legend),
            );
        });
    } else {
        b.section("MEASUREMENTS", |b| {
            b.big(btn(
                "sc-cur", UiIcon::Cursors, "Data\nCursors", true,
                "Toggle waveform cursors; click or drag the nearest cursor to a recorded sample",
                StripAction::ScopeCursors
            ).checked(view.cursors.enabled));
            b.big(todo_btn(
                "sc-stat",
                UiIcon::Statistics,
                "Signal\nStatistics",
            ));
            b.big(todo_btn("sc-peak", UiIcon::PeakFinder, "Peak\nFinder"));
            b.big(todo_btn("sc-bil", UiIcon::Bilevel, "Bilevel\nMeasurements"));
        });
    }
    let mut out = vec![];
    for a in b.take_actions() {
        match a {
            StripAction::ScopeSettings => out.push(ScopeAction::Parameters),
            StripAction::Run => out.push(ScopeAction::Run),
            StripAction::Stop => out.push(ScopeAction::Stop),
            StripAction::ScopeZoomIn => {
                view.mode = ScopeMode::ZoomIn;
                view.cursors.enabled = false;
                view.cursors.dragging = None;
            }
            StripAction::ScopeZoomX => {
                view.mode = ScopeMode::ZoomX;
                view.cursors.enabled = false;
                view.cursors.dragging = None;
            }
            StripAction::ScopeZoomY => {
                view.mode = ScopeMode::ZoomY;
                view.cursors.enabled = false;
                view.cursors.dragging = None;
            }
            StripAction::ScopePan => {
                view.mode = ScopeMode::Pan;
                view.cursors.enabled = false;
                view.cursors.dragging = None;
            }
            StripAction::ScopeAutoscale => view.autoscale = true,
            StripAction::ScopeLegend => view.legend = !view.legend,
            StripAction::ScopeCursors => {
                view.cursors.enabled = !view.cursors.enabled;
                view.cursors.dragging = None;
                view.press = None;
            }
            _ => {}
        }
    }
    out
}

fn status_bar(ui: &mut egui::Ui, info: &ScopeInfo) {
    let rect = ui.max_rect();
    let painter = ui.painter();
    let font = FontId::proportional(12.0);
    let left = if info.running { "Running" } else { "Ready" };
    painter.text(
        Pos2::new(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        left,
        font.clone(),
        theme::TEXT,
    );
    let t = info
        .sim_time
        .map(|t| format!("T={t:.3}"))
        .unwrap_or_else(|| "T=0.000".into());
    painter.text(
        Pos2::new(rect.right() - 10.0, rect.center().y),
        Align2::RIGHT_CENTER,
        t,
        font.clone(),
        theme::TEXT,
    );
    painter.text(
        Pos2::new(rect.right() - 110.0, rect.center().y),
        Align2::RIGHT_CENTER,
        "Sample based",
        font,
        theme::TEXT,
    );
}

fn paint_legend(painter: &egui::Painter, frame: Rect, series: &[ScopeSeries]) {
    if series.is_empty() {
        return;
    }
    let font = FontId::proportional(12.0);
    let w = series
        .iter()
        .map(|s| {
            painter
                .layout_no_wrap(s.label.clone(), font.clone(), AXES_FG)
                .size()
                .x
        })
        .fold(0.0, f32::max)
        + 44.0;
    let h = series.len() as f32 * 18.0 + 8.0;
    let r = Rect::from_min_size(
        Pos2::new(frame.right() - w - 8.0, frame.top() + 8.0),
        Vec2::new(w, h),
    );
    painter.rect(
        r,
        CornerRadius::ZERO,
        Color32::from_rgb(0x1E, 0x1E, 0x1E),
        Stroke::new(1.0, Color32::from_rgb(0x70, 0x70, 0x70)),
        StrokeKind::Inside,
    );
    for (i, s) in series.iter().enumerate() {
        let y = r.top() + 13.0 + i as f32 * 18.0;
        painter.line_segment(
            [Pos2::new(r.left() + 6.0, y), Pos2::new(r.left() + 30.0, y)],
            Stroke::new(1.5, signal_color(i)),
        );
        painter.text(
            Pos2::new(r.left() + 36.0, y),
            Align2::LEFT_CENTER,
            &s.label,
            font.clone(),
            AXES_FG,
        );
    }
}

/// Borrow the original logged channels in exactly the same stable port/element
/// order as the plot. The plot's decimated/NaN-filtered copies are never used
/// for measurements.
fn cursor_channels(raw: Option<&SimResults>, sid: BlockId) -> (&[f64], Vec<&Channel>) {
    let Some(raw) = raw else {
        return (&[], vec![]);
    };
    let mut channels: Vec<_> = raw
        .channels
        .iter()
        .filter(|c| c.block_sid == sid.0)
        .collect();
    channels.sort_by_key(|c| (c.port, c.element));
    (&raw.time, channels)
}

fn number(v: Option<f64>) -> String {
    match v {
        None => "—".into(),
        Some(v) if v != 0.0 && (v.abs() < 0.0001 || v.abs() >= 1e7) => format!("{v:e}"),
        Some(v) => v.to_string(),
    }
}

fn cursor_panel(ui: &mut egui::Ui, view: &mut Cursors, time: &[f64], channels: &[&Channel]) {
    if !view.usable(channels.len()) {
        ui.label("No valid recorded time axis or channels for cursor measurements.");
        return;
    }
    let mut selected = view.channel;
    ui.horizontal(|ui| {
        ui.label("Channel");
        egui::ComboBox::from_id_salt("scope_cursor_channel")
            .selected_text(&channels[selected].name)
            .show_ui(ui, |ui| {
                for (i, channel) in channels.iter().enumerate() {
                    ui.selectable_value(&mut selected, i, format!("{}: {}", i + 1, channel.name));
                }
            });
    });
    view.select_channel(selected, time.len());
    ui.horizontal(|ui| {
        ui.label("Move cursor");
        ui.selectable_value(&mut view.active, 0, "1");
        ui.selectable_value(&mut view.active, 1, "2");
        if ui.button("◀").clicked() {
            view.step(time.len(), false);
        }
        if ui.button("▶").clicked() {
            view.step(time.len(), true);
        }
    });
    let values = &channels[view.channel].values;
    let (Some(a), Some(b)) = (
        point(time, values, view.samples[0]),
        point(time, values, view.samples[1]),
    ) else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(format!(
            "1: t={} s, y={}",
            number(Some(a.time)),
            number(a.value)
        ));
        ui.label(format!(
            "2: t={} s, y={}",
            number(Some(b.time)),
            number(b.value)
        ));
    });
    let m = metrics(a, b);
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("ΔT={} s", number(m.dt)));
        ui.label(format!("ΔY={}", number(m.dy)));
        ui.label(format!("1/ΔT={} Hz", number(m.rate)));
        ui.label(format!("ΔY/ΔT={}", number(m.slope)));
    });
}

fn draw_cursors(
    painter: &egui::Painter,
    frame: Rect,
    transform: &egui_plot::PlotTransform,
    geometry: ScopeGeometry,
    view: &Cursors,
    time: &[f64],
    channels: &[&Channel],
) {
    let values = &channels[view.channel].values;
    for (i, index) in view.samples.iter().enumerate() {
        let Some(p) = point(time, values, *index) else {
            continue;
        };
        let pos = transform.position_from_point(&egui_plot::PlotPoint::new(
            geometry.x.display(p.time),
            p.value.map_or(0.0, |value| geometry.y.display(value)),
        ));
        if !pos.x.is_finite() || pos.x < frame.left() || pos.x > frame.right() {
            continue;
        }
        let color = if i == view.active {
            Color32::WHITE
        } else {
            AXES_FG
        };
        let stroke = Stroke::new(1.5, color);
        if i == 0 {
            painter.line_segment(
                [
                    Pos2::new(pos.x, frame.top()),
                    Pos2::new(pos.x, frame.bottom()),
                ],
                stroke,
            );
        } else {
            let mut y = frame.top();
            while y < frame.bottom() {
                painter.line_segment(
                    [
                        Pos2::new(pos.x, y),
                        Pos2::new(pos.x, (y + 5.0).min(frame.bottom())),
                    ],
                    stroke,
                );
                y += 9.0;
            }
        }
        if p.value.is_some() && pos.y.is_finite() && frame.contains(pos) {
            painter.circle_filled(pos, 4.0, color);
        }
        painter.text(
            Pos2::new(pos.x + 3.0, frame.top() + 3.0 + i as f32 * 14.0),
            Align2::LEFT_TOP,
            (i + 1).to_string(),
            FontId::proportional(12.0),
            color,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn axes(
    ui: &mut egui::Ui,
    sid: BlockId,
    series: &[ScopeSeries],
    view: &mut ScopeView,
    reset: bool,
    data_generation: u64,
    time: &[f64],
    channels: &[&Channel],
) -> Rect {
    // Dark plot style for this scope only.
    let v = ui.visuals_mut();
    v.extreme_bg_color = AXES_BG;
    v.override_text_color = Some(AXES_FG);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, AXES_FG);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, AXES_FG);
    v.window_fill = Color32::from_rgb(0x1E, 0x1E, 0x1E);
    v.window_stroke = Stroke::new(1.0, Color32::from_rgb(0x70, 0x70, 0x70));
    let geometry_changed = view
        .geometry
        .is_none_or(|(generation, _)| generation != data_generation);
    if geometry_changed {
        let geometry = ScopeGeometry::from_series(series).unwrap_or_else(ScopeGeometry::empty);
        view.geometry = Some((data_generation, geometry));
    }
    let geometry = view.geometry.expect("geometry initialized").1;
    if reset || view.autoscale || geometry_changed {
        view.autoscale = false;
        view.pending = Some(geometry.bounds);
    }
    let cursor_mode = view.cursors.enabled && view.cursors.usable(channels.len());
    let pan = !cursor_mode && view.mode == ScopeMode::Pan;
    let pending = view.pending.take();
    let decimation = &mut view.decimation;
    let resp = egui_plot::Plot::new(("scope_plot", sid.0))
        .show_background(true)
        .grid_color(GRID)
        .grid_spacing(egui::Rangef::new(4.0, 8.0))
        .x_grid_spacer(move |i| axis_grid(i, 10.0, geometry.x))
        .y_grid_spacer(move |i| axis_grid(i, 8.0, geometry.y))
        .custom_x_axes(vec![axis_hints(true, geometry.x)])
        .custom_y_axes(vec![axis_hints(false, geometry.y)])
        .show_x(false)
        .show_y(false)
        .allow_drag(pan)
        .allow_boxed_zoom(false)
        .allow_double_click_reset(false)
        .show(ui, |p| {
            if let Some([x0, x1, y0, y1]) = pending {
                p.set_plot_bounds(egui_plot::PlotBounds::from_min_max([x0, y0], [x1, y1]));
            }
            // Only the visible points, at most two per pixel column (#214).
            let b = p.plot_bounds();
            let [x0, x1] = pending.map_or([b.min()[0], b.max()[0]], |b| [b[0], b[1]]);
            let width_px = p.transform().frame().width().max(1.0) as usize;
            let lines = decimation.lines_in_space(
                data_generation,
                series,
                x0,
                x1,
                width_px,
                Some(geometry.x),
            );
            for (i, (s, pts)) in series.iter().zip(lines).enumerate() {
                let display: Vec<[f64; 2]> = pts
                    .iter()
                    .map(|p| [geometry.x.display(p[0]), geometry.y.display(p[1])])
                    .filter(|p| p[0].is_finite() && p[1].is_finite())
                    .collect();
                p.line(
                    egui_plot::Line::new(s.label.clone(), egui_plot::PlotPoints::from(display))
                        .color(signal_color(i))
                        .width(1.5),
                );
            }
        });
    let frame = *resp.transform.frame();
    let painter = ui.painter_at(frame);
    let r = &resp.response;
    let (origin, latest) = ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos()));
    if cursor_mode {
        let previous = (view.cursors.samples, view.cursors.active);
        if r.clicked_by(egui::PointerButton::Primary) {
            if let Some(p) = latest {
                let x = resp.transform.value_from_position(p).x;
                if x.is_finite() {
                    let mapped = |t| geometry.x.display(t);
                    view.cursors.place_mapped(
                        time,
                        x,
                        view.cursors.pick_mapped(time, x, mapped),
                        mapped,
                    );
                    r.request_focus();
                }
            }
        } else if r.drag_started_by(egui::PointerButton::Primary) {
            if let Some(p) = origin.or(latest) {
                let x = resp.transform.value_from_position(p).x;
                if x.is_finite() {
                    let mapped = |t| geometry.x.display(t);
                    let cursor = view.cursors.pick_mapped(time, x, mapped);
                    view.cursors.dragging = Some(cursor);
                    view.cursors.place_mapped(time, x, cursor, mapped);
                    r.request_focus();
                }
            }
        }
        if r.dragged_by(egui::PointerButton::Primary)
            || r.drag_stopped_by(egui::PointerButton::Primary)
        {
            if let (Some(cursor), Some(p)) = (view.cursors.dragging, latest) {
                let x = resp.transform.value_from_position(p).x;
                view.cursors
                    .place_mapped(time, x, cursor, |t| geometry.x.display(t));
            }
        }
        if r.drag_stopped_by(egui::PointerButton::Primary)
            || !ui.input(|i| i.pointer.primary_down())
        {
            view.cursors.dragging = None;
        }
        if r.has_focus() {
            let (left, right) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                )
            });
            if left {
                view.cursors.step(time.len(), false);
            }
            if right {
                view.cursors.step(time.len(), true);
            }
        }
        if (view.cursors.samples, view.cursors.active) != previous {
            // The measurements panel was painted before the plot. Ensure its
            // readout follows this gesture even when no further input arrives.
            ui.ctx().request_repaint();
        }
        draw_cursors(
            &painter,
            frame,
            &resp.transform,
            geometry,
            &view.cursors,
            time,
            channels,
        );
    } else if !pan {
        if r.drag_started() {
            view.press = origin.or(latest);
        }
        let gesture = if r.clicked() {
            latest.map(|l| (l, l))
        } else if r.drag_stopped() {
            match (view.press.take(), latest) {
                (Some(o), Some(l)) => Some((o, l)),
                _ => None,
            }
        } else {
            None
        };
        if let Some((o, l)) = gesture {
            let a = resp.transform.value_from_position(o);
            let b = resp.transform.value_from_position(l);
            let bb = resp.transform.bounds();
            let cur = [bb.min()[0], bb.max()[0], bb.min()[1], bb.max()[1]];
            view.pending = zoom_bounds(view.mode, [a.x, a.y], [b.x, b.y], cur);
            ui.ctx().request_repaint();
        } else if let (true, Some(o), Some(l)) = (r.dragged(), view.press, latest) {
            // Rubber band while zooming.
            let band = match view.mode {
                ScopeMode::ZoomX => {
                    Rect::from_two_pos(Pos2::new(o.x, frame.top()), Pos2::new(l.x, frame.bottom()))
                }
                ScopeMode::ZoomY => {
                    Rect::from_two_pos(Pos2::new(frame.left(), o.y), Pos2::new(frame.right(), l.y))
                }
                _ => Rect::from_two_pos(o, l),
            };
            painter.rect(
                band,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 20),
                Stroke::new(1.0, Color32::WHITE),
                StrokeKind::Inside,
            );
        }
    }
    painter.rect_stroke(
        frame,
        CornerRadius::ZERO,
        Stroke::new(1.0, AXES_FG),
        StrokeKind::Inside,
    );
    if view.legend {
        paint_legend(&painter, frame, series);
    }
    frame
}

/// Shows the Scope window of block `sid` (a separate native window when the
/// platform supports it). `reset_view` autoscales to the data.
#[allow(clippy::too_many_arguments)]
pub fn show_scope_window(
    ctx: &egui::Context,
    sid: BlockId,
    title: &str,
    series: &[ScopeSeries],
    raw: Option<&SimResults>,
    open: &mut bool,
    reset_view: bool,
    view: &mut ScopeView,
    info: &ScopeInfo,
) -> Vec<ScopeAction> {
    let (time, channels) = cursor_channels(raw, sid);
    view.cursors
        .update(info.data_generation, time, channels.len());
    let vid = egui::ViewportId::from_hash_of(("scope", sid.0));
    let builder = egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([620.0, 460.0])
        .with_min_inner_size([360.0, 280.0]);
    ctx.show_viewport_immediate(vid, builder, |ui, _class| {
        if ui.ctx().input(|i| i.viewport().close_requested()) {
            *open = false;
        }
        let actions = egui::Panel::top(egui::Id::new(("scope_strip", sid.0)))
            .frame(egui::Frame::NONE)
            .resizable(false)
            .show(ui, |ui| scope_toolstrip(ui, view, info))
            .inner;
        egui::Panel::bottom(egui::Id::new(("scope_status", sid.0)))
            .frame(
                egui::Frame::NONE
                    .fill(theme::STATUS_BG)
                    .stroke(Stroke::new(1.0, theme::BORDER)),
            )
            .exact_size(22.0)
            .resizable(false)
            .show(ui, |ui| status_bar(ui, info));
        if view.cursors.enabled {
            egui::Panel::bottom(egui::Id::new(("scope_cursors", sid.0)))
                .resizable(false)
                .show(ui, |ui| {
                    cursor_panel(ui, &mut view.cursors, time, &channels)
                });
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(FIGURE_BG)
                    .inner_margin(egui::Margin {
                        left: 6,
                        right: 14,
                        top: 12,
                        bottom: 6,
                    }),
            )
            .show(ui, |ui| {
                if info.stale {
                    ui.label(
                        egui::RichText::new("Model changed since this run — run again to update")
                            .color(STALE_FG)
                            .size(12.0),
                    );
                }
                if series.is_empty() {
                    let r = ui.max_rect();
                    ui.painter().rect_filled(r, CornerRadius::ZERO, AXES_BG);
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        "No data. Press Run.",
                        FontId::proportional(13.0),
                        AXES_FG,
                    );
                } else {
                    axes(
                        ui,
                        sid,
                        series,
                        view,
                        reset_view,
                        info.data_generation,
                        time,
                        &channels,
                    );
                }
            });
        actions
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yellow_vertices(shape: &egui::Shape, out: &mut Vec<Pos2>) {
        match shape {
            egui::Shape::Path(path)
                if path.stroke.color == egui::epaint::color::ColorMode::Solid(signal_color(0)) =>
            {
                out.extend(path.points.iter().copied());
            }
            egui::Shape::LineSegment { points, stroke } if stroke.color == signal_color(0) => {
                out.extend(points);
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    yellow_vertices(shape, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn actual_extreme_axes_draw_finite_distinct_signal_vertices_and_raw_labels() {
        let tiny = f64::from_bits(4);
        let adjacent = 1e308_f64;
        for (time, values) in [
            ([0.0, 0.5, 1.0], [-f64::MAX, 0.0, f64::MAX]),
            ([-f64::MAX, 0.0, f64::MAX], [0.0, 1.0, 2.0]),
            ([-1e308, 0.0, 1e308], [-f64::MAX, 0.0, f64::MAX]),
            (
                [adjacent, adjacent.next_up(), adjacent.next_up().next_up()],
                [adjacent, adjacent.next_up(), adjacent.next_up().next_up()],
            ),
            ([0.0, tiny, 2.0 * tiny], [-tiny, 0.0, tiny]),
        ] {
            let raw = SimResults {
                model: "extreme".into(),
                time: time.to_vec(),
                channels: vec![Channel {
                    name: "Scope/1".into(),
                    block_sid: 1,
                    port: 1,
                    element: None,
                    values: values.to_vec(),
                }],
            };
            let series = scope_series(&raw, BlockId(1));
            let (time, channels) = cursor_channels(Some(&raw), BlockId(1));
            let ctx = egui::Context::default();
            let mut view = ScopeView::default();
            let mut verts = Vec::new();
            let mut frame = Rect::NOTHING;
            for n in 0..3 {
                let mut output = ctx.run_ui(frame_input(vec![]), |ui| {
                    frame = axes(
                        ui,
                        BlockId(1),
                        &series,
                        &mut view,
                        n == 0,
                        1,
                        time,
                        &channels,
                    );
                });
                verts.clear();
                for shape in &output.shapes {
                    yellow_vertices(&shape.shape, &mut verts);
                }
                output.textures_delta.clear();
            }
            assert_eq!(
                verts.len(),
                3,
                "actual plotted waveform {time:?} {values:?}: {verts:?}"
            );
            assert!(frame.width().is_finite() && frame.height().is_finite());
            assert!(
                verts.iter().all(|p| p.x.is_finite() && p.y.is_finite()),
                "{verts:?}"
            );
            assert!(
                verts
                    .windows(2)
                    .all(|w| w[0].x + 1.0 < w[1].x && w[0].y > w[1].y + 1.0),
                "{verts:?}"
            );
            let g = view.geometry.unwrap().1;
            for (map, axis_values) in [(g.x, time), (g.y, values.as_slice())] {
                if !map.normalized {
                    continue;
                }
                // Labels decode actual raw values, not dimensionless display coordinates.
                for &raw_value in axis_values {
                    let label = map.tick_label(map.display(raw_value));
                    let parsed = label.parse::<f64>().unwrap();
                    assert_eq!(parsed, raw_value, "{label}: expected {raw_value}");
                }
            }
        }
    }

    #[test]
    fn normalized_bounds_grid_and_decimation_preserve_extreme_and_ordinary_data() {
        for (lo, hi) in [
            (-f64::MAX, f64::MAX),
            (-1e308, 1e308),
            (-1e200, 1.0),
            (-1e200, f64::from_bits(1)),
            (-1.0, 1e200),
            (1e308, 1e308_f64.next_up()),
            (f64::MAX, f64::MAX),
            (0.0, f64::from_bits(8)),
        ] {
            let series = vec![ScopeSeries {
                label: "m".into(),
                points: vec![[lo, lo], [hi, hi]],
            }];
            let geometry = ScopeGeometry::from_series(&series).unwrap();
            let [x0, x1, y0, y1] = geometry.bounds;
            assert!([x0, x1, y0, y1].iter().all(|n| n.is_finite()));
            assert!(x0 < x1 && y0 < y1);
            let (a, b, c, d) = autoscale_bounds(&series).unwrap();
            assert!([a, b, c, d].iter().all(|n| n.is_finite()));
            assert!(a < b && c < d && a <= lo && hi <= b && c <= lo && hi <= d);
            for (a, b, map) in [(x0, x1, geometry.x), (y0, y1, geometry.y)] {
                let marks = axis_grid(
                    egui_plot::GridInput {
                        bounds: (a, b),
                        base_step_size: 1.0,
                    },
                    8.0,
                    map,
                );
                assert!(!marks.is_empty() && marks.len() <= 1000, "{lo}..{hi}");
                assert!(marks.windows(2).all(|w| w[0].value < w[1].value));
                assert!(marks.iter().all(|m| m.value.is_finite()
                    && (a..=b).contains(&m.value)
                    && m.step_size.is_finite()
                    && m.step_size > 0.0
                    && map
                        .tick_label(m.value)
                        .parse::<f64>()
                        .is_ok_and(f64::is_finite)));
            }
        }
        let ordinary = vec![ScopeSeries {
            label: "ordinary".into(),
            points: vec![[0.0, 2.0], [10.0, 6.0]],
        }];
        let g = ScopeGeometry::from_series(&ordinary).unwrap();
        assert!(!g.x.normalized && !g.y.normalized);
        assert_eq!(autoscale_bounds(&ordinary), Some((0.0, 10.0, 1.8, 6.2)));
        let points: Vec<_> = (0..=100)
            .map(|i| {
                let x = ((i as f64) / 100.0 * 2.0 - 1.0) * f64::MAX;
                [
                    x,
                    if i == 42 {
                        -1234.0
                    } else if i == 81 {
                        9876.0
                    } else {
                        i as f64 % 5.0
                    },
                ]
            })
            .collect();
        let drawn = decimate_min_max(&points, 10);
        assert!(drawn.len() <= 20 && drawn.len() >= 10);
        assert!(drawn.contains(&points[42]) && drawn.contains(&points[81]));
        assert!(drawn.windows(2).all(|w| w[0][0] <= w[1][0]));
        assert!(drawn.iter().all(|p| points.contains(p)));

        // A finite raw time may underflow after scaling an enormous span.
        // Visibility must retain all such rows and their distinct extrema.
        let collapsed = vec![
            [-1e308, 0.0],
            [0.0, 1.0],
            [f64::from_bits(1), -500.0],
            [f64::from_bits(2), 999.0],
            [1e307, 0.0],
        ];
        let map = AxisMap::for_range(collapsed[0][0], collapsed[4][0]);
        let center = map.display(0.0);
        assert!(map.display(1.0) > center);
        assert_eq!(map.display(collapsed[2][0]), center);
        assert_eq!(map.display(collapsed[3][0]), center);
        let same_pixel = [
            [0.0, 999.0],
            [f64::from_bits(1), 0.0],
            [f64::from_bits(2), -500.0],
        ];
        assert_eq!(
            decimate_mapped(&same_pixel, 1, map),
            vec![same_pixel[0], same_pixel[2]],
        );
        let mut cache = DecimationCache::default();
        let series = vec![ScopeSeries {
            label: "collapsed".into(),
            points: collapsed.clone(),
        }];
        let lines = cache.lines_in_space(
            1,
            &series,
            center.next_down(),
            center.next_up(),
            1,
            Some(map),
        );
        assert!(lines[0].contains(&collapsed[2]) && lines[0].contains(&collapsed[3]));
    }

    #[test]
    fn actual_extreme_time_cursor_uses_raw_samples_and_zoom_reset_stays_in_display_domain() {
        let raw = SimResults {
            model: "extreme".into(),
            time: vec![-f64::MAX, 0.0, f64::MAX],
            channels: vec![Channel {
                name: "Scope/1".into(),
                block_sid: 1,
                port: 1,
                element: None,
                values: vec![-f64::MAX, 42.0, f64::MAX],
            }],
        };
        let series = scope_series(&raw, BlockId(1));
        let (time, channels) = cursor_channels(Some(&raw), BlockId(1));
        let ctx = egui::Context::default();
        let mut view = ScopeView::default();
        view.cursors.update(1, time, channels.len());
        view.cursors.enabled = true;
        let draw = |view: &mut ScopeView, reset, events: Vec<egui::Event>| {
            let mut frame = Rect::NOTHING;
            let mut output = ctx.run_ui(frame_input(events), |ui| {
                frame = axes(ui, BlockId(1), &series, view, reset, 1, time, &channels);
            });
            let mut verts = Vec::new();
            for shape in &output.shapes {
                yellow_vertices(&shape.shape, &mut verts);
            }
            output.textures_delta.clear();
            (frame, verts)
        };
        draw(&mut view, true, vec![]);
        let (frame, _) = draw(&mut view, false, vec![]);
        let center = frame.center();
        draw(
            &mut view,
            false,
            vec![egui::Event::PointerMoved(center), pointer(center, true)],
        );
        draw(&mut view, false, vec![pointer(center, false)]);
        let active = view.cursors.active;
        assert_eq!(view.cursors.samples[active], 1);
        assert_eq!(
            point(time, &channels[0].values, 1).unwrap().value,
            Some(42.0)
        );
        draw(
            &mut view,
            false,
            vec![egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(view.cursors.samples[active], 2);
        view.cursors.enabled = false;
        view.mode = ScopeMode::ZoomIn;
        let initial = view.geometry.unwrap().1.bounds;
        let (frame, _) = draw(&mut view, false, vec![]);
        let center = frame.center();
        draw(
            &mut view,
            false,
            vec![egui::Event::PointerMoved(center), pointer(center, true)],
        );
        draw(&mut view, false, vec![pointer(center, false)]);
        let zoom = view
            .pending
            .expect("actual click zoom must queue display bounds");
        assert!(zoom.iter().all(|n| n.is_finite()));
        assert!((zoom[1] - zoom[0]) < (initial[1] - initial[0]));
        draw(&mut view, false, vec![]);
        view.mode = ScopeMode::Pan;
        let (frame, _) = draw(&mut view, false, vec![]);
        let from = frame.center();
        let to = from + Vec2::new(30.0, 0.0);
        draw(
            &mut view,
            false,
            vec![egui::Event::PointerMoved(from), pointer(from, true)],
        );
        draw(&mut view, false, vec![egui::Event::PointerMoved(to)]);
        draw(&mut view, false, vec![pointer(to, false)]);
        draw(&mut view, true, vec![]);
        let (_, verts) = draw(&mut view, false, vec![]);
        assert_eq!(view.geometry.unwrap().1.bounds, initial);
        assert_eq!(verts.len(), 3);
        assert!(verts.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
        assert!(verts.windows(2).all(|w| w[0].x + 1.0 < w[1].x));
    }

    #[test]
    fn measurement_data_cursors_button_accepts_clicks() {
        let ctx = egui::Context::default();
        let mut view = ScopeView {
            tab: 1,
            ..Default::default()
        };
        let mut clickable = false;
        for _ in 0..2 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                    ..Default::default()
                },
                |ui| {
                    let id = ui.id().with("sc-cur");
                    let _ = scope_toolstrip(
                        ui,
                        &mut view,
                        &ScopeInfo {
                            sim_time: Some(2.0),
                            ..Default::default()
                        },
                    );
                    clickable = ui
                        .ctx()
                        .read_response(id)
                        .expect("Data Cursors rendered")
                        .sense
                        .senses_click();
                },
            );
            output.textures_delta.clear();
        }
        assert!(
            clickable,
            "Measurements > Data Cursors is present but cannot be clicked"
        );
    }

    fn pointer(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn frame_input(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
            events,
            ..Default::default()
        }
    }

    #[test]
    fn actual_measurements_button_toggles_cursor_mode_twice() {
        let ctx = egui::Context::default();
        let mut view = ScopeView {
            tab: 1,
            ..Default::default()
        };
        let draw = |view: &mut ScopeView, events: Vec<egui::Event>| {
            let mut rect = Rect::NOTHING;
            let mut output = ctx.run_ui(frame_input(events), |ui| {
                let id = ui.id().with("sc-cur");
                scope_toolstrip(
                    ui,
                    view,
                    &ScopeInfo {
                        sim_time: Some(2.0),
                        ..Default::default()
                    },
                );
                rect = ui.ctx().read_response(id).unwrap().rect;
            });
            output.textures_delta.clear();
            rect
        };
        let pos = draw(&mut view, vec![]).center();
        assert!(!view.cursors.enabled);
        for expected in [true, false] {
            draw(
                &mut view,
                vec![egui::Event::PointerMoved(pos), pointer(pos, true)],
            );
            draw(&mut view, vec![pointer(pos, false)]);
            assert_eq!(view.cursors.enabled, expected);
        }
    }

    #[test]
    fn actual_plot_pointer_and_arrow_move_cursor_on_logged_samples() {
        let ctx = egui::Context::default();
        let mut view = ScopeView::default();
        let raw = SimResults {
            model: "m".into(),
            time: vec![0.0, 0.5, 1.0, 1.5, 2.0],
            channels: vec![Channel {
                name: "Scope/1".into(),
                block_sid: 1,
                port: 1,
                element: None,
                values: vec![0.0, 0.0, 6.0, 6.0, 6.0],
            }],
        };
        let series = scope_series(&raw, BlockId(1));
        let (time, channels) = cursor_channels(Some(&raw), BlockId(1));
        view.cursors.update(1, time, channels.len());
        view.cursors.enabled = true;
        let draw = |view: &mut ScopeView, reset, events: Vec<egui::Event>| {
            let mut frame = Rect::NOTHING;
            let mut output = ctx.run_ui(frame_input(events), |ui| {
                frame = axes(ui, BlockId(1), &series, view, reset, 1, time, &channels);
            });
            output.textures_delta.clear();
            frame
        };
        draw(&mut view, true, vec![]);
        let frame = draw(&mut view, false, vec![]);
        assert_eq!(view.cursors.samples, [1, 3]);
        let start = Pos2::new(frame.left() + frame.width() * 0.25, frame.center().y);
        let end = Pos2::new(frame.left() + frame.width() * 0.49, frame.center().y);
        draw(
            &mut view,
            false,
            vec![egui::Event::PointerMoved(start), pointer(start, true)],
        );
        draw(&mut view, false, vec![egui::Event::PointerMoved(end)]);
        draw(&mut view, false, vec![pointer(end, false)]);
        assert_eq!(view.cursors.samples, [2, 3]);
        assert_eq!(view.cursors.active, 0);
        assert_eq!(
            point(time, &channels[0].values, view.cursors.samples[0])
                .unwrap()
                .value,
            Some(6.0)
        );
        draw(
            &mut view,
            false,
            vec![egui::Event::Key {
                key: egui::Key::ArrowLeft,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(view.cursors.samples, [1, 3]);
    }

    #[test]
    fn measurement_reads_undecimated_samples_and_preserves_missing_time_rows() {
        let n = 10_000;
        let raw = SimResults {
            model: "m".into(),
            time: (0..n).map(|i| i as f64).collect(),
            channels: vec![
                Channel {
                    name: "Scope/2".into(),
                    block_sid: 1,
                    port: 2,
                    element: None,
                    values: vec![123.0; n],
                },
                Channel {
                    name: "Scope/1".into(),
                    block_sid: 1,
                    port: 1,
                    element: None,
                    values: (0..n)
                        .map(|i| if i == 4321 { f64::NAN } else { i as f64 })
                        .collect(),
                },
            ],
        };
        let series = scope_series(&raw, BlockId(1));
        assert_eq!(series[0].label, "Scope/1");
        let reduced = decimate_min_max(&series[0].points, 1);
        assert_eq!(reduced.len(), 2);
        assert!(!reduced.iter().any(|p| p[0] == 4320.0));
        let (time, channels) = cursor_channels(Some(&raw), BlockId(1));
        assert_eq!(channels[0].name, "Scope/1");
        let mut c = Cursors::default();
        c.update(1, time, channels.len());
        c.place(time, 4320.0, 0);
        assert_eq!(
            point(time, &channels[0].values, c.samples[0])
                .unwrap()
                .value,
            Some(4320.0)
        );
        c.place(time, 4321.0, 0);
        let p = point(time, &channels[0].values, c.samples[0]).unwrap();
        assert_eq!(p.time, 4321.0);
        assert_eq!(p.value, None);
        c.select_channel(1, time.len());
        c.place(time, 4321.0, 0);
        assert_eq!(
            point(time, &channels[1].values, c.samples[0])
                .unwrap()
                .value,
            Some(123.0)
        );
    }

    fn text_position(shape: &egui::Shape, needle: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == needle => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_position(s, needle)),
            _ => None,
        }
    }

    #[test]
    fn actual_channel_menu_resets_measurement_and_new_run() {
        let ctx = egui::Context::default();
        let time = [0.0, 0.5, 1.0, 1.5, 2.0];
        let a = Channel {
            name: "Scope/1".into(),
            block_sid: 1,
            port: 1,
            element: None,
            values: vec![0.0, 0.0, 6.0, 6.0, 6.0],
        };
        let b = Channel {
            name: "Scope/2".into(),
            block_sid: 1,
            port: 2,
            element: None,
            values: vec![1.0, 2.0, 3.0, 4.0, 5.0],
        };
        let mut c = Cursors::default();
        c.update(1, &time, 2);
        c.place(&time, 2.0, 0);
        let draw = |c: &mut Cursors, events: Vec<egui::Event>, needle: &str| {
            let mut output = ctx.run_ui(frame_input(events), |ui| {
                cursor_panel(ui, c, &time, &[&a, &b])
            });
            let pos = output
                .shapes
                .iter()
                .find_map(|s| text_position(&s.shape, needle));
            output.textures_delta.clear();
            pos
        };
        let combo = draw(&mut c, vec![], "Scope/1").expect("channel selector");
        draw(
            &mut c,
            vec![egui::Event::PointerMoved(combo), pointer(combo, true)],
            "",
        );
        draw(&mut c, vec![pointer(combo, false)], "");
        let item = draw(&mut c, vec![], "2: Scope/2").expect("second channel menu item");
        draw(
            &mut c,
            vec![egui::Event::PointerMoved(item), pointer(item, true)],
            "",
        );
        draw(&mut c, vec![pointer(item, false)], "");
        assert_eq!(c.channel, 1);
        assert_eq!(c.samples, [1, 3]);
        assert!(draw(&mut c, vec![], "1: t=0.5 s, y=2").is_some());
        c.update(2, &time, 2);
        assert_eq!(c.channel, 0);
        assert!(draw(&mut c, vec![], "1: t=0.5 s, y=0").is_some());
    }

    #[test]
    fn first_signal_is_yellow_and_colours_cycle() {
        assert_eq!(signal_color(0), Color32::from_rgb(0xFF, 0xFF, 0x11));
        assert_eq!(signal_color(7), signal_color(0));
    }

    #[test]
    fn nice_steps() {
        assert_eq!(nice_step(2.0, 10.0), 0.2);
        assert_eq!(nice_step(10.0, 10.0), 1.0);
        assert_eq!(nice_step(0.9, 8.0), 0.2);
        assert_eq!(nice_step(350.0, 10.0), 50.0);
    }

    #[test]
    fn zoom_box_and_click() {
        let cur = [0.0, 10.0, -1.0, 1.0];
        assert_eq!(
            zoom_bounds(ScopeMode::ZoomIn, [2.0, 0.5], [4.0, -0.5], cur),
            Some([2.0, 4.0, -0.5, 0.5])
        );
        assert_eq!(
            zoom_bounds(ScopeMode::ZoomX, [2.0, 0.5], [4.0, -0.5], cur),
            Some([2.0, 4.0, -1.0, 1.0])
        );
        assert_eq!(
            zoom_bounds(ScopeMode::ZoomY, [2.0, 0.5], [4.0, -0.5], cur),
            Some([0.0, 10.0, -0.5, 0.5])
        );
        // Click zooms ×2 about the point.
        assert_eq!(
            zoom_bounds(ScopeMode::ZoomIn, [5.0, 0.0], [5.0, 0.0], cur),
            Some([2.5, 7.5, -0.5, 0.5])
        );
        assert_eq!(
            zoom_bounds(ScopeMode::Pan, [1.0, 0.0], [2.0, 0.5], cur),
            None
        );
    }
}

#[cfg(test)]
mod grid_extreme_tests {
    fn grid(lo: f64, hi: f64, target: f64) -> Vec<egui_plot::GridMark> {
        super::scope_grid(
            egui_plot::GridInput {
                bounds: (lo, hi),
                base_step_size: 1.0,
            },
            target,
        )
    }
    #[test]
    fn grid_with_huge_finite_bounds_is_bounded() {
        for (lo, hi) in [
            (-1e308, 1e308),
            (-f64::MAX, f64::MAX),
            (1e308, 1e308_f64.next_up()),
            (-1e308_f64.next_up(), -1e308),
            (0.0, f64::from_bits(8)),
            (-f64::from_bits(8), f64::from_bits(8)),
            (0.0, 1e-300),
        ] {
            let marks = grid(lo, hi, 8.0);
            assert!(!marks.is_empty(), "no marks for {lo}..{hi}");
            assert!(marks.len() <= 1000);
            assert!(
                marks.iter().all(|m| m.value.is_finite()
                    && lo <= m.value
                    && m.value <= hi
                    && m.step_size.is_finite()
                    && m.step_size > 0.0),
                "{lo}..{hi}: {marks:?}"
            );
            assert!(marks.windows(2).all(|w| w[0].value < w[1].value));
        }
    }

    #[test]
    fn ordinary_grid_preserves_nice_spacing_and_invalid_ranges_are_empty() {
        let marks = grid(-2.0, 2.0, 4.0);
        assert_eq!(
            marks.iter().map(|m| m.value).collect::<Vec<_>>(),
            vec![-2.0, -1.0, 0.0, 1.0, 2.0]
        );
        assert!(marks.iter().all(|m| m.step_size == 1.0));
        for (lo, hi, target) in [
            (1.0, 1.0, 8.0),
            (2.0, 1.0, 8.0),
            (f64::NEG_INFINITY, 1.0, 8.0),
            (0.0, f64::NAN, 8.0),
            (0.0, 1.0, 0.0),
            (0.0, 1.0, f64::INFINITY),
        ] {
            assert!(grid(lo, hi, target).is_empty());
        }
        assert!(grid(0.0, 1.0, 1e300).is_empty());
        assert!(super::nice_step(f64::from_bits(1), 8.0) > 0.0);
    }
}
