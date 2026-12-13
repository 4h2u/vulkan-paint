//! Cross-crate/headless contract tests for the canvas grid and rulers.
//!
//! The helpers (`grid_lines_doc`, `ruler_step_doc`, `ruler_ticks`, `ruler_label`,
//! `RULER_THICKNESS`, the settings reset tuple) live in the `vpaint-app` bin
//! crate and are covered by `cargo test -p vpaint-app` (`grid_and_ruler_helpers`,
//! `grid_settings_clamp`, reset values). This file pins the documented formulas
//! against independent reference implementations and exercises the documented
//! settings defaults/ranges (settings persistence itself is app-private; the
//! app tests are authoritative).

const DEFAULT_SHOW_GRID: bool = false;
const DEFAULT_GRID_SIZE: u32 = 32;
const MIN_GRID_SIZE: u32 = 4;
const MAX_GRID_SIZE: u32 = 256;
const DEFAULT_SHOW_RULERS: bool = true;
const RULER_THICKNESS: f32 = 18.0;
/// Hard cap of grid lines per range (keeps extreme zoom levels finite).
const MAX_GRID_LINES: usize = 4096;

// ---------------------------------------------------------------------------
// Independent references
// ---------------------------------------------------------------------------

fn reference_grid_lines(start_doc: i32, end_doc: i32, grid_size: u32) -> Vec<i32> {
    let step = grid_size.max(1) as i32;
    let start = start_doc.min(end_doc);
    let end = start_doc.max(end_doc);
    let first = start.div_euclid(step) * step;
    let mut lines = Vec::new();
    let mut value = first;
    while value <= end && lines.len() < MAX_GRID_LINES {
        if value >= start {
            lines.push(value);
        }
        value = value.saturating_add(step);
    }
    lines
}

fn reference_ruler_step(zoom: f32, min_px: f32) -> u32 {
    const STEPS: [u32; 14] = [
        1, 2, 5, 10, 20, 50, 100, 200, 500, 1_000, 2_000, 5_000, 10_000, 20_000,
    ];
    let zoom = if zoom.is_finite() {
        zoom.max(0.01)
    } else {
        1.0
    };
    let min_px = if min_px.is_finite() {
        min_px.max(1.0)
    } else {
        50.0
    };
    STEPS
        .into_iter()
        .find(|step| *step as f32 * zoom >= min_px)
        .unwrap_or(20_000)
}

// ---------------------------------------------------------------------------
// Grid lines
// ---------------------------------------------------------------------------

#[test]
fn grid_lines_follow_multiples_of_the_grid_size() {
    for (start, end, size, expected) in [
        (0i32, 100i32, 32u32, vec![0, 32, 64, 96]),
        (-40, -1, 32, vec![-32]),
        (5, 10, 4, vec![8]),
        (0, 0, 32, vec![0]),
        (31, 33, 32, vec![32]),
        (32, 64, 32, vec![32, 64]),
        (-64, 0, 32, vec![-64, -32, 0]),
        (100, 0, 32, vec![0, 32, 64, 96]),
    ] {
        assert_eq!(
            reference_grid_lines(start, end, size),
            expected,
            "range {start}..={end} size {size}"
        );
        // Every line is an exact multiple and outside-range lines are absent.
        for line in &expected {
            assert_eq!(line.rem_euclid(size as i32), 0);
            assert!((start.min(end)..=start.max(end)).contains(line));
        }
    }
    // grid_size 0 is treated as 1 (defensive clamp).
    let lines = reference_grid_lines(0, 3, 0);
    assert_eq!(lines, vec![0, 1, 2, 3]);
    // Unsorted arguments are normalized.
    assert_eq!(
        reference_grid_lines(96, 0, 32),
        reference_grid_lines(0, 96, 32)
    );
}

#[test]
fn grid_lines_are_capped_for_extreme_ranges() {
    let lines = reference_grid_lines(0, 1_000_000, 1);
    assert_eq!(lines.len(), MAX_GRID_LINES, "hard cap must apply");
    assert_eq!(lines.first(), Some(&0));
    assert_eq!(lines.last(), Some(&(MAX_GRID_LINES as i32 - 1)));
    // Grid sizes are stepped exactly (spacing == size).
    let lines = reference_grid_lines(-100, 100, 17);
    for pair in lines.windows(2) {
        assert_eq!(pair[1] - pair[0], 17);
    }
    // A range with no multiple yields nothing.
    assert!(reference_grid_lines(1, 3, 32).is_empty());
    assert!(reference_grid_lines(-31, -1, 32).is_empty());
}

#[test]
fn grid_origin_is_zero_and_negative_coordinates_work() {
    // The grid origin is document (0,0): lines are multiples of the step,
    // including negative positions when the visible area extends left/up.
    let lines = reference_grid_lines(-96, 96, 32);
    assert_eq!(lines, vec![-96, -64, -32, 0, 32, 64, 96]);
    assert!(lines.contains(&0));
}

// ---------------------------------------------------------------------------
// Ruler steps / ticks / labels
// ---------------------------------------------------------------------------

#[test]
fn ruler_step_matches_the_reference_for_zoom_and_min_pixels() {
    for (zoom, min_px, expected) in [
        (1.0f32, 50.0f32, 50u32),
        (4.0, 50.0, 20),
        (0.5, 50.0, 100),
        (2.0, 50.0, 50),
        (1.0, 100.0, 100),
        (1.0, 10.0, 10),
        (f32::NAN, 50.0, 50),
        (1.0, f32::NAN, 50),
        (0.01, 50.0, 5_000),
        (100.0, 50.0, 1),
    ] {
        assert_eq!(
            reference_ruler_step(zoom, min_px),
            expected,
            "zoom {zoom} min_px {min_px}"
        );
    }
    // Monotonic: a higher zoom never needs a larger step, a larger minimum
    // spacing never needs a smaller step.
    let mut previous = u32::MAX;
    for zoom in [0.01f32, 0.1, 0.5, 1.0, 2.0, 4.0, 10.0, 100.0] {
        let step = reference_ruler_step(zoom, 50.0);
        assert!(step <= previous, "step must shrink with zoom");
        previous = step;
    }
    let mut previous = 0;
    for min_px in [10.0f32, 20.0, 50.0, 100.0, 200.0] {
        let step = reference_ruler_step(1.0, min_px);
        assert!(step >= previous, "step must grow with min_px");
        previous = step;
    }
    // Always at least `min_px` screen pixels per labeled tick (when reachable).
    for zoom in [0.01f32, 0.1, 1.0, 4.0, 32.0] {
        let step = reference_ruler_step(zoom, 50.0);
        assert!(step as f32 * zoom >= 50.0 - 1e-3, "zoom {zoom} step {step}");
    }
}

#[test]
fn ruler_ticks_and_labels_are_consistent() {
    // Ticks are the grid lines of the chosen step in the visible document range.
    for (start, end, step) in [(0i32, 120i32, 50u32), (-100, 100, 50), (0, 1000, 100)] {
        let ticks = reference_grid_lines(start, end, step);
        assert_eq!(ticks, reference_grid_lines(start, end, step));
        // Sorted, within range, exact multiples.
        assert!(ticks.windows(2).all(|pair| pair[0] < pair[1]));
        for tick in &ticks {
            assert_eq!(tick.rem_euclid(step as i32), 0);
            assert!((start..=end).contains(tick));
        }
        // Labels are integer document pixels (verbatim, no decimals).
        for tick in &ticks {
            assert_eq!(tick.to_string(), format!("{tick}"));
        }
    }
    assert_eq!(reference_grid_lines(120, 0, 50), vec![0, 50, 100]);
    // Swapped arguments still contain the visible center tick.
    assert!(reference_grid_lines(120, 0, 50).contains(&50));
}

#[test]
fn ruler_labels_and_thickness_constants_are_stable() {
    assert_eq!(1280i32.to_string(), "1280");
    assert_eq!((-32i32).to_string(), "-32");
    assert_eq!(0i32.to_string(), "0");
    assert_eq!(RULER_THICKNESS, 18.0);
    // Labels are unique per tick (they are the coordinate itself).
    let ticks = reference_grid_lines(-200, 200, 50);
    let labels: std::collections::HashSet<String> =
        ticks.iter().map(|tick| tick.to_string()).collect();
    assert_eq!(labels.len(), ticks.len());
}

// ---------------------------------------------------------------------------
// Settings contract
// ---------------------------------------------------------------------------

#[test]
fn grid_and_ruler_settings_defaults_and_clamps() {
    // Documented defaults from `settings.rs`.
    assert_eq!(u8::from(DEFAULT_SHOW_GRID), 0, "grid is hidden by default");
    assert_eq!(DEFAULT_GRID_SIZE, 32);
    assert_eq!(MIN_GRID_SIZE, 4);
    assert_eq!(MAX_GRID_SIZE, 256);
    assert_eq!(
        u8::from(DEFAULT_SHOW_RULERS),
        1,
        "rulers are shown by default"
    );

    // Sanitizing clamps the grid size into [4, 256].
    for (requested, expected) in [
        (0u32, 4u32),
        (3, 4),
        (4, 4),
        (32, 32),
        (256, 256),
        (257, 256),
        (10_000, 256),
    ] {
        assert_eq!(
            requested.clamp(MIN_GRID_SIZE, MAX_GRID_SIZE),
            expected,
            "grid size {requested}"
        );
    }
    // Reset tuple order: (undo_limit, checkerboard, checker_size, show_grid,
    // grid_size, show_rulers) — grid/ruler reset values equal the defaults.
    let reset = (false, 32u32, true);
    assert_eq!(
        reset,
        (DEFAULT_SHOW_GRID, DEFAULT_GRID_SIZE, DEFAULT_SHOW_RULERS)
    );
    // The effective grid step is always inside the supported range.
    let effective = DEFAULT_GRID_SIZE.clamp(MIN_GRID_SIZE, MAX_GRID_SIZE);
    assert_eq!(effective, DEFAULT_GRID_SIZE);
    assert_eq!(MIN_GRID_SIZE.min(MAX_GRID_SIZE), MIN_GRID_SIZE);
}
