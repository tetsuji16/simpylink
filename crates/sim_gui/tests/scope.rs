//! Scope series extraction and autoscale (Issue #68).
use sim_core::ids::BlockId;
use sim_gui::scope::{autoscale_bounds, scope_series, ScopeSeries};
use sim_runner::{Channel, SimResults};

fn results(time: Vec<f64>, name: &str, sid: u32, port: u32, values: Vec<f64>) -> SimResults {
    SimResults {
        model: "m".into(),
        time,
        channels: vec![Channel {
            name: name.into(),
            block_sid: sid,
            port,
            element: None,
            values,
        }],
    }
}

#[test]
fn scope_series_uses_channel_name_and_port_order() {
    let r = results(
        vec![0.0, 0.5, 1.0, 1.5, 2.0],
        "Scope/1",
        3,
        1,
        vec![0.0, 0.0, 6.0, 6.0, 6.0],
    );
    assert_eq!(
        scope_series(&r, BlockId(3)),
        vec![ScopeSeries {
            label: "Scope/1".into(),
            points: vec![[0.0, 0.0], [0.5, 0.0], [1.0, 6.0], [1.5, 6.0], [2.0, 6.0]],
        }]
    );
    assert!(scope_series(&r, BlockId(9)).is_empty());
}

#[test]
fn scope_series_sorts_multiple_ports() {
    let mut r = results(vec![0.0, 1.0], "Scope/2", 3, 2, vec![2.0, 3.0]);
    r.channels.push(Channel {
        name: "Scope/1".into(),
        block_sid: 3,
        port: 1,
        element: None,
        values: vec![0.0, 1.0],
    });
    let series = scope_series(&r, BlockId(3));
    assert_eq!(
        series.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(),
        vec!["Scope/1", "Scope/2"]
    );
}

#[test]
fn autoscale_adds_five_percent_y_margin() {
    let r = results(
        vec![0.0, 0.5, 1.0, 1.5, 2.0],
        "Scope/1",
        3,
        1,
        vec![0.0, 0.0, 6.0, 6.0, 6.0],
    );
    let (x0, x1, y0, y1) = autoscale_bounds(&scope_series(&r, BlockId(3))).expect("bounds");
    assert!((x0 - 0.0).abs() < 1e-12);
    assert!((x1 - 2.0).abs() < 1e-12);
    assert!((y0 - -0.3).abs() < 1e-12, "y0 = {y0}");
    assert!((y1 - 6.3).abs() < 1e-12, "y1 = {y1}");
}

#[test]
fn autoscale_constant_data_uses_plus_minus_one() {
    let r = results(vec![0.0, 0.5, 1.0], "Scope/1", 3, 1, vec![2.0, 2.0, 2.0]);
    let (x0, x1, y0, y1) = autoscale_bounds(&scope_series(&r, BlockId(3))).expect("bounds");
    assert!((x0 - 0.0).abs() < 1e-12);
    assert!((x1 - 1.0).abs() < 1e-12);
    assert!((y0 - 1.0).abs() < 1e-12);
    assert!((y1 - 3.0).abs() < 1e-12);
}

#[test]
fn scope_series_drops_non_finite_points() {
    let r = results(
        vec![0.0, 0.5, 1.0],
        "Scope/1",
        3,
        1,
        vec![0.0, f64::NAN, 1.0],
    );
    let series = scope_series(&r, BlockId(3));
    assert_eq!(
        series[0].points,
        vec![[0.0, 0.0], [1.0, 1.0]],
        "NaN points are skipped"
    );
}

#[test]
fn autoscale_without_points_is_none() {
    assert_eq!(autoscale_bounds(&[]), None);
    let empty = vec![ScopeSeries {
        label: "Scope/1".into(),
        points: vec![],
    }];
    assert_eq!(autoscale_bounds(&empty), None);
}

// ---- #214: decimation and caching

use sim_gui::scope::{decimate_min_max, visible_points, DecimationCache};

fn wave(n: usize) -> Vec<[f64; 2]> {
    (0..n)
        .map(|i| {
            let x = i as f64 / n as f64;
            [x, (x * 37.0).sin() + if i == n / 3 { 5.0 } else { 0.0 }]
        })
        .collect()
}

#[test]
fn decimate_edge_cases() {
    let pts = wave(10);
    assert!(decimate_min_max(&pts, 0).is_empty());
    assert_eq!(decimate_min_max(&pts, 5), pts);
    assert_eq!(decimate_min_max(&pts, 100), pts);
}

#[test]
fn decimate_keeps_bucket_extremes_and_order() {
    let pts = wave(100_000);
    let buckets = 300;
    let d = decimate_min_max(&pts, buckets);
    assert!(d.len() <= 2 * buckets, "{}", d.len());
    assert!(d.windows(2).all(|w| w[0][0] <= w[1][0]), "x order");
    // The peak survives, and global min/max are unchanged.
    let max = |v: &[[f64; 2]]| v.iter().map(|p| p[1]).fold(f64::MIN, f64::max);
    let min = |v: &[[f64; 2]]| v.iter().map(|p| p[1]).fold(f64::MAX, f64::min);
    assert_eq!(max(&d), max(&pts));
    assert_eq!(min(&d), min(&pts));
    // Per bucket: same extremes as the original data.
    let (x0, x1) = (pts[0][0], pts[pts.len() - 1][0]);
    let bucket =
        |x: f64| (((x - x0) / (x1 - x0) * buckets as f64).floor() as usize).min(buckets - 1);
    for k in [0, 17, 150, buckets - 1] {
        let orig: Vec<_> = pts.iter().copied().filter(|p| bucket(p[0]) == k).collect();
        let dec: Vec<_> = d.iter().copied().filter(|p| bucket(p[0]) == k).collect();
        assert_eq!(max(&dec), max(&orig), "bucket {k}");
        assert_eq!(min(&dec), min(&orig), "bucket {k}");
    }
}

#[test]
fn visible_points_include_one_neighbour() {
    let pts: Vec<[f64; 2]> = (0..10).map(|i| [i as f64, 0.0]).collect();
    let v = visible_points(&pts, 2.5, 5.5);
    assert_eq!(v.first().unwrap()[0], 2.0);
    assert_eq!(v.last().unwrap()[0], 6.0);
    assert!(visible_points(&[], 0.0, 1.0).is_empty());
}

#[test]
fn decimation_cache_recomputes_only_on_change() {
    let series = vec![ScopeSeries {
        label: "s".into(),
        points: wave(10_000),
    }];
    let mut c = DecimationCache::default();
    c.lines(1, &series, 0.0, 1.0, 200);
    c.lines(1, &series, 0.0, 1.0, 200);
    assert_eq!(c.computations(), 1);
    c.lines(1, &series, 0.0, 0.5, 200);
    assert_eq!(c.computations(), 2);
    c.lines(1, &series, 0.0, 0.5, 300);
    assert_eq!(c.computations(), 3);
    c.lines(2, &series, 0.0, 0.5, 300);
    assert_eq!(c.computations(), 4);
}

#[test]
fn app_state_scope_cache_is_cleared_with_new_results() {
    let mut st = sim_gui::state::AppState::new();
    assert!(st.scope_series_cached(BlockId(3)).is_empty());
    let g0 = st.results_generation;
    st.set_results(Some(results(vec![0.0, 1.0], "Scope", 3, 1, vec![1.0, 2.0])));
    assert_eq!(st.scope_series_cached(BlockId(3))[0].points.len(), 2);
    st.set_results(Some(results(vec![0.0], "Scope", 3, 1, vec![1.0])));
    assert_eq!(st.scope_series_cached(BlockId(3))[0].points.len(), 1);
    assert!(st.results_generation > g0);
    st.set_results(None);
    assert!(st.scope_series_cached(BlockId(3)).is_empty());
}

#[test]
fn vector_port_elements_share_the_axis_in_element_order() {
    let mut r = results(vec![0.0, 1.0], "Scope/1(2)", 3, 1, vec![2.0, 4.0]);
    r.channels[0].element = Some(2);
    r.channels.push(Channel {
        name: "Scope/1(1)".into(),
        block_sid: 3,
        port: 1,
        element: Some(1),
        values: vec![1.0, 2.0],
    });
    let series = scope_series(&r, BlockId(3));
    assert_eq!(
        series.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(),
        vec!["Scope/1(1)", "Scope/1(2)"]
    );
}
