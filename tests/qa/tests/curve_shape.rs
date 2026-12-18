//! CPU reference tests for the Curve tool (`task-298/299/300`):
//! `paint_curve_shape`, quadratic Bézier sampling and `Tool::CurveShape`.
//!
//! Bend (clamped `[-2, 2]`, NaN→0) defines the control point
//! `midpoint + normal·bend·|to−from|/2`; the curve is sampled as a polyline with
//! `ceil(|from−control| + |control−to|)` segments clamped to
//! `16..=256` and each segment is painted with `paint_line_shape_dirty`.
//! `bend == 0` (and coincident endpoints) is exactly the straight line shape.

mod common;

use vpaint_core::{
    CURVE_BEND_MAX, CURVE_MAX_SEGMENTS, CURVE_MIN_SEGMENTS, MAX_STROKE_WIDTH, Point, Rect, Rgba8,
    Selection, Surface, Tool, paint_curve_shape, paint_line_shape_dirty, sanitize_curve_bend,
    sanitize_stroke_width,
};

// ---------------------------------------------------------------------------
// Independent reference of the documented sampling
// ---------------------------------------------------------------------------

fn curve_control(from: Point, to: Point, bend: f32) -> (f32, f32) {
    let dx = to.x as f32 - from.x as f32;
    let dy = to.y as f32 - from.y as f32;
    let length = (dx * dx + dy * dy).sqrt();
    let mid_x = (from.x as f32 + to.x as f32) / 2.0;
    let mid_y = (from.y as f32 + to.y as f32) / 2.0;
    if length <= 0.0 {
        return (mid_x, mid_y);
    }
    let normal_x = -dy / length;
    let normal_y = dx / length;
    let reach = bend * length / 2.0;
    (mid_x + normal_x * reach, mid_y + normal_y * reach)
}

fn curve_segments(from: Point, to: Point, bend: f32) -> u32 {
    let (control_x, control_y) = curve_control(from, to, bend);
    let from_x = from.x as f32;
    let from_y = from.y as f32;
    let to_x = to.x as f32;
    let to_y = to.y as f32;
    let first = ((control_x - from_x).powi(2) + (control_y - from_y).powi(2)).sqrt();
    let second = ((to_x - control_x).powi(2) + (to_y - control_y).powi(2)).sqrt();
    let estimate = (first + second).ceil();
    if estimate.is_finite() {
        (estimate as u32).clamp(CURVE_MIN_SEGMENTS, CURVE_MAX_SEGMENTS)
    } else {
        CURVE_MAX_SEGMENTS
    }
}

fn curve_sample_points(from: Point, to: Point, bend: f32) -> Vec<Point> {
    let (control_x, control_y) = curve_control(from, to, bend);
    let segments = curve_segments(from, to, bend) as usize;
    let (from_x, from_y) = (from.x as f32, from.y as f32);
    let (to_x, to_y) = (to.x as f32, to.y as f32);
    let mut points = Vec::with_capacity(segments + 1);
    for index in 0..=segments {
        let t = index as f32 / segments as f32;
        let one_minus_t = 1.0 - t;
        let a = one_minus_t * one_minus_t;
        let b = 2.0 * one_minus_t * t;
        let c = t * t;
        points.push(Point::new(
            (a * from_x + b * control_x + c * to_x).round() as i32,
            (a * from_y + b * control_y + c * to_y).round() as i32,
        ));
    }
    points
}

fn reference_curve(
    surface: &mut Surface,
    selection: Option<&Selection>,
    from: Point,
    to: Point,
    bend: f32,
    color: Rgba8,
    width: f32,
) -> Option<Rect> {
    let bend = sanitize_curve_bend(bend);
    if surface.is_empty() || color.a == 0 {
        return None;
    }
    if bend == 0.0 || from == to {
        return paint_line_shape_dirty(surface, selection, from, to, color, width);
    }
    let points = curve_sample_points(from, to, bend);
    let mut dirty: Option<Rect> = None;
    for pair in points.windows(2) {
        if let Some(rect) =
            paint_line_shape_dirty(surface, selection, pair[0], pair[1], color, width)
        {
            dirty = Some(match dirty {
                Some(acc) => acc.union(rect).unwrap_or(acc),
                None => rect,
            });
        }
    }
    dirty
}

fn painted(surface: &Surface) -> Vec<(i32, i32)> {
    let mut result = Vec::new();
    for y in 0..surface.height() as i32 {
        for x in 0..surface.width() as i32 {
            if surface.get(Point::new(x, y)).is_some_and(|p| p.a > 0) {
                result.push((x, y));
            }
        }
    }
    result
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn bend_zero_and_nan_are_exactly_the_line_shape() {
    assert_eq!(CURVE_BEND_MAX, 2.0);
    assert_eq!(sanitize_curve_bend(100.0), 2.0);
    assert_eq!(sanitize_curve_bend(-100.0), -2.0);
    assert_eq!(sanitize_curve_bend(f32::NAN), 0.0);
    for (from, to, width) in [
        (Point::new(1, 2), Point::new(6, 2), 1.0f32),
        (Point::new(0, 0), Point::new(8, 5), 1.0),
        (Point::new(3, 1), Point::new(3, 9), 2.5),
        (Point::new(0, 0), Point::new(10, 10), 3.7),
    ] {
        for bend in [0.0f32, f32::NAN, f32::NEG_INFINITY * 0.0] {
            let mut curve = Surface::transparent(14, 12);
            let mut line = Surface::transparent(14, 12);
            let curve_dirty =
                paint_curve_shape(&mut curve, None, from, to, bend, Rgba8::WHITE, width);
            let line_dirty = paint_line_shape_dirty(&mut line, None, from, to, Rgba8::WHITE, width);
            assert_eq!(curve, line, "bend {bend} from {from:?} to {to:?}");
            assert_eq!(curve_dirty, line_dirty, "dirty bend {bend}");
        }
    }
    // Coincident endpoints are the line-shape dot.
    let mut curve = Surface::transparent(8, 8);
    let mut line = Surface::transparent(8, 8);
    let a = paint_curve_shape(
        &mut curve,
        None,
        Point::new(4, 4),
        Point::new(4, 4),
        1.0,
        Rgba8::WHITE,
        1.0,
    );
    let b = paint_line_shape_dirty(
        &mut line,
        None,
        Point::new(4, 4),
        Point::new(4, 4),
        Rgba8::WHITE,
        1.0,
    );
    assert_eq!(curve, line);
    assert_eq!(a, b);
}

#[test]
fn control_point_midpoint_and_mirror_references() {
    // from (0,0) to (10,0), bend 1: control (5,5), B(0.5) = (5,2.5) -> (5,3).
    let control = curve_control(Point::new(0, 0), Point::new(10, 0), 1.0);
    assert_eq!(control, (5.0, 5.0));
    let points = curve_sample_points(Point::new(0, 0), Point::new(10, 0), 1.0);
    assert!(
        points.contains(&Point::new(5, 3)),
        "midpoint sample {points:?}"
    );
    // The sampled midpoint sits on the painted curve.
    let mut surface = Surface::transparent(21, 17);
    paint_curve_shape(
        &mut surface,
        None,
        Point::new(0, 0),
        Point::new(10, 0),
        1.0,
        Rgba8::WHITE,
        1.0,
    );
    assert!(surface.get(Point::new(5, 3)).unwrap().a > 0);

    // from (2,8) to (18,8), bend 1 on 21x17: endpoints and midpoint (10,12)
    // painted, chord midpoint (10,8) stays empty.
    let mut arc = Surface::transparent(21, 17);
    paint_curve_shape(
        &mut arc,
        None,
        Point::new(2, 8),
        Point::new(18, 8),
        1.0,
        Rgba8::WHITE,
        1.0,
    );
    for point in [Point::new(2, 8), Point::new(18, 8), Point::new(10, 12)] {
        assert!(arc.get(point).unwrap().a > 0, "painted {point:?}");
    }
    assert_eq!(arc.get(Point::new(10, 8)).unwrap().a, 0, "chord is empty");
    // bend -1 is the exact vertical mirror around y=8 (pixel row 15-y).
    let mut mirrored = Surface::transparent(21, 17);
    paint_curve_shape(
        &mut mirrored,
        None,
        Point::new(2, 8),
        Point::new(18, 8),
        -1.0,
        Rgba8::WHITE,
        1.0,
    );
    for y in 0..17 {
        for x in 0..21 {
            let reflected = mirrored.get(Point::new(x, 16 - y));
            assert_eq!(arc.get(Point::new(x, y)), reflected, "mirror at ({x},{y})");
        }
    }
    // Segment count is always inside the documented bounds.
    for (from, to, bend) in [
        (Point::new(0, 0), Point::new(1, 0), 0.0f32),
        (Point::new(0, 0), Point::new(3, 1), 2.0),
        (Point::new(0, 0), Point::new(500, 300), 1.0),
        (Point::new(i32::MIN, 0), Point::new(i32::MAX, 0), 1.0),
    ] {
        let segments = curve_segments(from, to, bend);
        assert!(
            (CURVE_MIN_SEGMENTS..=CURVE_MAX_SEGMENTS).contains(&segments),
            "{from:?}->{to:?} bend {bend}: {segments}"
        );
    }
}

#[test]
fn curve_matches_the_independent_bezier_reference() {
    let endpoints = [
        (Point::new(0, 0), Point::new(10, 0)),
        (Point::new(2, 8), Point::new(18, 8)),
        (Point::new(1, 1), Point::new(9, 6)),
        (Point::new(3, 9), Point::new(6, 2)),
    ];
    for (from, to) in endpoints {
        for bend in [
            -2.0f32,
            -1.5,
            -1.0,
            -0.5,
            0.5,
            1.0,
            1.5,
            2.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            for width in [0.0f32, 1.0, 2.5, 4.0, f32::NAN] {
                let mut actual = Surface::transparent(22, 18);
                let mut expected = Surface::transparent(22, 18);
                let actual_dirty =
                    paint_curve_shape(&mut actual, None, from, to, bend, Rgba8::WHITE, width);
                let expected_dirty =
                    reference_curve(&mut expected, None, from, to, bend, Rgba8::WHITE, width);
                assert_eq!(
                    actual, expected,
                    "from {from:?} to {to:?} bend {bend} width {width}"
                );
                assert_eq!(
                    actual_dirty, expected_dirty,
                    "dirty from {from:?} to {to:?} bend {bend} width {width}"
                );
            }
        }
    }
    // Sanitizers.
    assert_eq!(sanitize_stroke_width(f32::NAN), 1.0);
    assert_eq!(sanitize_stroke_width(0.0), 1.0);
    assert_eq!(sanitize_stroke_width(100_000.0), MAX_STROKE_WIDTH);
}

#[test]
fn curve_selection_clipping_none_cases_and_extremes() {
    let from = Point::new(2, 8);
    let to = Point::new(18, 8);
    // Selection: only x < 10; x >= 10 must stay fully transparent.
    let mut selection = Selection::empty(21, 17);
    for y in 0..17 {
        for x in 0..10 {
            assert!(selection.set_coverage(Point::new(x, y), 255));
        }
    }
    let mut clipped = Surface::transparent(21, 17);
    paint_curve_shape(
        &mut clipped,
        Some(&selection),
        from,
        to,
        1.0,
        Rgba8::WHITE,
        1.0,
    )
    .expect("partially selected curve");
    for y in 0..17 {
        for x in 10..21 {
            assert_eq!(
                clipped.get(Point::new(x, y)).unwrap().a,
                0,
                "x {x}, y {y} outside selection"
            );
        }
    }
    // Wider strokes paint more pixels.
    let mut thin = Surface::transparent(21, 17);
    paint_curve_shape(&mut thin, None, from, to, 1.0, Rgba8::WHITE, 1.0).expect("thin");
    let mut wide = Surface::transparent(21, 17);
    paint_curve_shape(&mut wide, None, from, to, 1.0, Rgba8::WHITE, 4.0).expect("wide");
    assert!(painted(&wide).len() > painted(&thin).len());
    // Empty surface / transparent colour / fully masked -> None, unchanged.
    let mut empty = Surface::transparent(0, 0);
    assert!(paint_curve_shape(&mut empty, None, from, to, 1.0, Rgba8::WHITE, 1.0).is_none());
    let mut transparent = Surface::transparent(21, 17);
    let before = transparent.clone();
    assert!(
        paint_curve_shape(
            &mut transparent,
            None,
            from,
            to,
            1.0,
            Rgba8::new(1, 2, 3, 0),
            1.0
        )
        .is_none()
    );
    assert_eq!(transparent, before);
    let mut masked = Surface::transparent(21, 17);
    assert!(
        paint_curve_shape(
            &mut masked,
            Some(&Selection::empty(21, 17)),
            from,
            to,
            1.0,
            Rgba8::WHITE,
            1.0
        )
        .is_none()
    );
    assert!(painted(&masked).is_empty());
    // Extreme coordinates never panic.
    for (a, b) in [
        (
            Point::new(i32::MIN, i32::MIN),
            Point::new(i32::MAX, i32::MAX),
        ),
        (Point::new(i32::MAX, 0), Point::new(i32::MIN, 16)),
        (Point::new(0, i32::MIN), Point::new(20, i32::MAX)),
    ] {
        let mut surface = Surface::transparent(21, 17);
        let _ = paint_curve_shape(&mut surface, None, a, b, 2.0, Rgba8::WHITE, 1.0);
        let _ = paint_curve_shape(&mut surface, None, a, b, f32::NAN, Rgba8::WHITE, 1.0);
    }
}

#[test]
fn curve_tool_metadata_matches_the_catalogue() {
    assert_eq!(Tool::ALL.len(), Tool::COUNT);
    assert_eq!(Tool::COUNT, 33);
    assert_eq!(Tool::ALL[21], Tool::CurveShape);
    assert_eq!(Tool::CurveShape.label(), "Curve");
    assert_eq!(Tool::CurveShape.shortcut(), Some('o'));
    assert_eq!(
        serde_json::to_string(&Tool::CurveShape).unwrap(),
        "\"curve_shape\""
    );
    assert_eq!(
        serde_json::from_str::<Tool>("\"curve_shape\"").unwrap(),
        Tool::CurveShape
    );
    assert!(Tool::CurveShape.is_shape());
    assert!(!Tool::CurveShape.is_paint());
    assert!(!Tool::CurveShape.is_selection());
    assert!(!Tool::CurveShape.is_text());
    // Shape group: Line → Curve → Rectangle → Ellipse → Freeform (wrapping).
    assert_eq!(
        Tool::SHAPE_SHORTCUT_GROUP,
        [
            Tool::LineShape,
            Tool::CurveShape,
            Tool::RectangleShape,
            Tool::EllipseShape,
            Tool::FreeformShape,
            Tool::RoundedRect
        ]
    );
    assert_eq!(Tool::from_shortcut('o'), Some(Tool::LineShape));
    assert_eq!(
        Tool::LineShape.shortcut_cycle(false),
        Some(Tool::CurveShape)
    );
    assert_eq!(
        Tool::CurveShape.shortcut_cycle(false),
        Some(Tool::RectangleShape)
    );
    assert_eq!(
        Tool::FreeformShape.shortcut_cycle(false),
        Some(Tool::RoundedRect)
    );
    assert_eq!(
        Tool::LineShape.shortcut_cycle(true),
        Some(Tool::RoundedRect)
    );
    for tool in Tool::SHAPE_SHORTCUT_GROUP {
        assert_eq!(tool.shortcut(), Some('o'), "{tool:?}");
    }
}
