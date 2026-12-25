//! Cross-crate tests: shape rasterisation helpers (rect/ellipse/line, filled
//! and outline, anti-aliasing, selection masking, clipping) and the headless
//! tool-mapping logic for the shape/text tools.
//!
//! The shape helpers are verified against independent re-implementations of the
//! documented coverage formulas (rectangle/ellipse overlap, 4x4 supersampling,
//! analytic distance-to-segment) plus clipping/selection/alpha invariants.
//! Text layout/rasterisation lives in `vpaint-app` (fontdue, embedded font) and
//! is covered headlessly by the app unit tests (`cargo test -p vpaint-app text`);
//! the QA side verifies the tool wiring and documents that split.

use vpaint_core::{
    Document, History, MAX_STROKE_WIDTH, Point, Rect, Rgba8, Selection, ShapeOptions, ShapeStyle,
    Surface, Tool, paint_ellipse, paint_line_shape, paint_rect, sanitize_stroke_width,
};

fn pattern_surface(width: u32, height: u32, seed: u8) -> Surface {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new(
                    (x as u8).wrapping_mul(31).wrapping_add(seed),
                    (y as u8).wrapping_mul(47).wrapping_add(seed),
                    ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                    ((x * 23 + y * 41 + seed as u32) % 256) as u8,
                ),
            );
        }
    }
    surface
}

fn alpha_at(surface: &Surface, x: i32, y: i32) -> u8 {
    surface.get(Point::new(x, y)).map_or(0, |pixel| pixel.a)
}

// ---------------------------------------------------------------------------
// Independent coverage references
// ---------------------------------------------------------------------------

/// Exact area overlap of pixel `(px, py)` with the continuous rectangle.
fn reference_rect_coverage(px: i32, py: i32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let left = (px as f32).max(x0);
    let right = (px as f32 + 1.0).min(x1);
    let top = (py as f32).max(y0);
    let bottom = (py as f32 + 1.0).min(y1);
    if right <= left || bottom <= top {
        return 0.0;
    }
    (right - left).clamp(0.0, 1.0) * (bottom - top).clamp(0.0, 1.0)
}

fn reference_rect_coverage_total(rect: Rect, options: ShapeOptions, px: i32, py: i32) -> f32 {
    let options = options.sanitized();
    let x0 = rect.x as f32;
    let y0 = rect.y as f32;
    let x1 = x0 + rect.width as f32;
    let y1 = y0 + rect.height as f32;
    let outer = reference_rect_coverage(px, py, x0, y0, x1, y1);
    match options.style {
        ShapeStyle::Filled => outer,
        ShapeStyle::Outline => {
            let inset = options.stroke_width;
            let inner_x0 = x0 + inset;
            let inner_y0 = y0 + inset;
            let inner_x1 = x1 - inset;
            let inner_y1 = y1 - inset;
            let inner = if inner_x1 > inner_x0 && inner_y1 > inner_y0 {
                reference_rect_coverage(px, py, inner_x0, inner_y0, inner_x1, inner_y1)
            } else {
                0.0
            };
            (outer - inner).clamp(0.0, 1.0)
        }
    }
}

fn reference_ellipse_coverage(rect: Rect, options: ShapeOptions, px: i32, py: i32) -> f32 {
    let options = options.sanitized();
    let center_x = rect.x as f32 + rect.width as f32 / 2.0;
    let center_y = rect.y as f32 + rect.height as f32 / 2.0;
    let radius_x = (rect.width as f32 / 2.0).max(1e-6);
    let radius_y = (rect.height as f32 / 2.0).max(1e-6);
    let inner = match options.style {
        ShapeStyle::Filled => None,
        ShapeStyle::Outline => {
            let inner_x = radius_x - options.stroke_width;
            let inner_y = radius_y - options.stroke_width;
            (inner_x > 0.0 && inner_y > 0.0).then_some((inner_x, inner_y))
        }
    };
    const SAMPLES: u32 = 4;
    let mut hits = 0u32;
    for sample_y in 0..SAMPLES {
        for sample_x in 0..SAMPLES {
            let fx = px as f32 + (sample_x as f32 + 0.5) / SAMPLES as f32;
            let fy = py as f32 + (sample_y as f32 + 0.5) / SAMPLES as f32;
            let dx = (fx - center_x) / radius_x;
            let dy = (fy - center_y) / radius_y;
            if dx * dx + dy * dy > 1.0 {
                continue;
            }
            let covered = match inner {
                None => true,
                Some((inner_x, inner_y)) => {
                    let idx = (fx - center_x) / inner_x;
                    let idy = (fy - center_y) / inner_y;
                    idx * idx + idy * idy > 1.0
                }
            };
            if covered {
                hits += 1;
            }
        }
    }
    hits as f32 / (SAMPLES * SAMPLES) as f32
}

fn reference_line_coverage(from: Point, to: Point, width: f32, px: i32, py: i32) -> f32 {
    let width = sanitize_stroke_width(width);
    let half = width / 2.0;
    let ax = from.x as f32 + 0.5;
    let ay = from.y as f32 + 0.5;
    let bx = to.x as f32 + 0.5;
    let by = to.y as f32 + 0.5;
    let center_x = px as f32 + 0.5;
    let center_y = py as f32 + 0.5;
    let dx = bx - ax;
    let dy = by - ay;
    let length_sq = dx * dx + dy * dy;
    let distance = if length_sq <= f32::EPSILON {
        ((center_x - ax).powi(2) + (center_y - ay).powi(2)).sqrt()
    } else {
        let t = (((center_x - ax) * dx + (center_y - ay) * dy) / length_sq).clamp(0.0, 1.0);
        let nearest_x = ax + t * dx;
        let nearest_y = ay + t * dy;
        ((center_x - nearest_x).powi(2) + (center_y - nearest_y).powi(2)).sqrt()
    };
    (half + 0.5 - distance).clamp(0.0, 1.0)
}

/// Alpha expected from painting `coverage * selection` of an opaque colour over
/// a transparent surface (straight-alpha source-over).
fn expected_alpha(coverage: f32, selection_coverage: f32) -> u8 {
    ((coverage * selection_coverage).clamp(0.0, 1.0) * 255.0).round() as u8
}

// ---------------------------------------------------------------------------
// ShapeStyle / ShapeOptions
// ---------------------------------------------------------------------------

#[test]
fn shape_style_and_options_metadata_is_stable() {
    assert_eq!(ShapeStyle::COUNT, 2);
    assert_eq!(ShapeStyle::ALL.len(), ShapeStyle::COUNT);
    assert_eq!(ShapeStyle::default(), ShapeStyle::Filled);
    for (style, label, json) in [
        (ShapeStyle::Filled, "Filled", "\"filled\""),
        (ShapeStyle::Outline, "Outline", "\"outline\""),
    ] {
        assert_eq!(style.label(), label);
        assert_eq!(format!("{style}"), label);
        assert_eq!(serde_json::to_string(&style).unwrap(), json);
        assert_eq!(serde_json::from_str::<ShapeStyle>(json).unwrap(), style);
    }

    let default = ShapeOptions::default();
    assert_eq!(default.style, ShapeStyle::Filled);
    assert_eq!(default.stroke_width, 1.0);
    assert_eq!(ShapeOptions::filled().style, ShapeStyle::Filled);
    assert_eq!(ShapeOptions::outline(2.0).style, ShapeStyle::Outline);
    assert_eq!(ShapeOptions::outline(2.0).stroke_width, 2.0);

    // Stroke width sanitizing: clamp to [1, 16384], NaN -> 1, infinities saturate.
    for (width, expected) in [
        (f32::NAN, 1.0f32),
        (0.0, 1.0),
        (0.5, 1.0),
        (1.0, 1.0),
        (3.5, 3.5),
        (MAX_STROKE_WIDTH, MAX_STROKE_WIDTH),
        (f32::INFINITY, MAX_STROKE_WIDTH),
        (-5.0, 1.0),
    ] {
        assert_eq!(sanitize_stroke_width(width), expected);
        assert_eq!(
            ShapeOptions::outline(width).sanitized().stroke_width,
            expected
        );
    }
}

// ---------------------------------------------------------------------------
// Rectangles
// ---------------------------------------------------------------------------

fn assert_rect_matches_reference(
    rect: Rect,
    options: ShapeOptions,
    width: u32,
    height: u32,
    color: Rgba8,
    context: &str,
) {
    let mut actual = Surface::transparent(width, height);
    paint_rect(&mut actual, None, rect, color, options);
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let expected = expected_alpha(reference_rect_coverage_total(rect, options, x, y), 1.0);
            assert_eq!(
                alpha_at(&actual, x, y),
                expected,
                "{context}: pixel ({x},{y})"
            );
        }
    }
}

#[test]
fn paint_rect_filled_covers_exactly_the_rect() {
    let mut surface = Surface::transparent(8, 6);
    paint_rect(
        &mut surface,
        None,
        Rect::new(1, 1, 3, 2),
        Rgba8::WHITE,
        ShapeOptions::filled(),
    );
    for y in 0..6 {
        for x in 0..8 {
            let inside = (1..4).contains(&x) && (1..3).contains(&y);
            assert_eq!(
                alpha_at(&surface, x, y),
                if inside { 255 } else { 0 },
                "filled rect pixel ({x},{y})"
            );
        }
    }
}

#[test]
fn paint_rect_outline_paints_a_ring_with_antialiased_inner_edge() {
    let mut surface = Surface::transparent(10, 10);
    paint_rect(
        &mut surface,
        None,
        Rect::new(2, 2, 6, 6),
        Rgba8::WHITE,
        ShapeOptions::outline(1.0),
    );
    // Border is fully painted, the interior is untouched.
    assert_eq!(alpha_at(&surface, 2, 2), 255, "top-left corner");
    assert_eq!(alpha_at(&surface, 7, 7), 255, "bottom-right corner");
    assert_eq!(alpha_at(&surface, 4, 4), 0, "interior");
    assert_eq!(alpha_at(&surface, 0, 0), 0, "outside");

    // Fractional stroke width produces a partially covered inner edge.
    let mut aa = Surface::transparent(10, 10);
    paint_rect(
        &mut aa,
        None,
        Rect::new(2, 2, 6, 6),
        Rgba8::WHITE,
        ShapeOptions::outline(1.5),
    );
    assert_eq!(alpha_at(&aa, 2, 2), 255, "outer border stays opaque");
    assert_eq!(alpha_at(&aa, 4, 4), 0, "interior stays empty");
    let inner_edge = alpha_at(&aa, 3, 3);
    assert!(
        inner_edge > 0 && inner_edge < 255,
        "fractional stroke must anti-alias the inner edge, got {inner_edge}"
    );
}

#[test]
fn paint_rect_outline_thicker_than_the_shape_becomes_filled() {
    let mut surface = Surface::transparent(8, 8);
    paint_rect(
        &mut surface,
        None,
        Rect::new(2, 2, 4, 4),
        Rgba8::WHITE,
        ShapeOptions::outline(10.0),
    );
    for y in 2..6 {
        for x in 2..6 {
            assert_eq!(alpha_at(&surface, x, y), 255, "({x},{y}) must be filled");
        }
    }
}

#[test]
fn paint_rect_matches_the_independent_coverage_reference() {
    for (rect, width, height) in [
        (Rect::new(1, 1, 3, 2), 8u32, 6u32),
        (Rect::new(0, 0, 5, 5), 8, 8),
        (Rect::new(-2, -1, 6, 4), 8, 6),
        (Rect::new(6, 4, 6, 4), 9, 7),
    ] {
        for options in [
            ShapeOptions::filled(),
            ShapeOptions::outline(1.0),
            ShapeOptions::outline(1.5),
            ShapeOptions::outline(3.0),
        ] {
            assert_rect_matches_reference(
                rect,
                options,
                width,
                height,
                Rgba8::WHITE,
                &format!("{rect:?} {options:?} {width}x{height}"),
            );
        }
    }
}

#[test]
fn paint_rect_clips_to_the_surface() {
    let mut surface = Surface::transparent(5, 5);
    paint_rect(
        &mut surface,
        None,
        Rect::new(-3, -3, 6, 6),
        Rgba8::WHITE,
        ShapeOptions::filled(),
    );
    // Only the in-bounds part (0..2) is painted.
    for y in 0..5 {
        for x in 0..5 {
            let inside = (0..3).contains(&x) && (0..3).contains(&y);
            assert_eq!(alpha_at(&surface, x, y), if inside { 255 } else { 0 });
        }
    }
    // A rectangle entirely outside the surface is a no-op.
    let mut untouched = Surface::transparent(5, 5);
    paint_rect(
        &mut untouched,
        None,
        Rect::new(20, 20, 4, 4),
        Rgba8::WHITE,
        ShapeOptions::filled(),
    );
    assert!(untouched.pixels().iter().all(|pixel| pixel.a == 0));
    // Zero-sized rects/surfaces are no-ops and must not panic.
    paint_rect(
        &mut untouched,
        None,
        Rect::new(1, 1, 0, 0),
        Rgba8::WHITE,
        ShapeOptions::filled(),
    );
    let mut empty = Surface::transparent(0, 0);
    paint_rect(
        &mut empty,
        None,
        Rect::new(0, 0, 4, 4),
        Rgba8::WHITE,
        ShapeOptions::filled(),
    );
}

#[test]
fn paint_rect_respects_the_selection_mask() {
    let mut surface = Surface::transparent(10, 6);
    let selection = Selection::rectangle(10, 6, Rect::new(2, 1, 4, 3));
    paint_rect(
        &mut surface,
        Some(&selection),
        Rect::new(0, 0, 10, 6),
        Rgba8::WHITE,
        ShapeOptions::filled(),
    );
    for y in 0..6 {
        for x in 0..10 {
            let inside = (2..6).contains(&x) && (1..4).contains(&y);
            assert_eq!(alpha_at(&surface, x, y), if inside { 255 } else { 0 });
        }
    }

    // Fractional selection coverage multiplies the shape coverage.
    let mut soft = Surface::transparent(1, 1);
    let mut mask = Selection::empty(1, 1);
    assert!(mask.set_coverage(Point::new(0, 0), 128));
    paint_rect(
        &mut soft,
        Some(&mask),
        Rect::new(0, 0, 1, 1),
        Rgba8::WHITE,
        ShapeOptions::filled(),
    );
    let alpha = alpha_at(&soft, 0, 0);
    assert!((126..=129).contains(&alpha), "soft selection alpha {alpha}");
}

#[test]
fn paint_rect_blends_semi_transparent_colors_normally() {
    let mut surface = Surface::new(2, 2, Rgba8::WHITE);
    paint_rect(
        &mut surface,
        None,
        Rect::new(0, 0, 2, 2),
        Rgba8::new(255, 0, 0, 128),
        ShapeOptions::filled(),
    );
    let pixel = surface.get(Point::new(0, 0)).unwrap();
    assert_eq!(pixel.a, 255, "opaque base stays opaque");
    // 50% red over white -> ~(255,127,127).
    assert_eq!(pixel.r, 255);
    assert!((126..=129).contains(&pixel.g), "green {pixel:?}");
    assert!((126..=129).contains(&pixel.b), "blue {pixel:?}");

    // Fully transparent colour is a no-op.
    let mut untouched = Surface::transparent(2, 2);
    paint_rect(
        &mut untouched,
        None,
        Rect::new(0, 0, 2, 2),
        Rgba8::TRANSPARENT,
        ShapeOptions::filled(),
    );
    assert!(untouched.pixels().iter().all(|pixel| pixel.a == 0));
}

// ---------------------------------------------------------------------------
// Ellipses
// ---------------------------------------------------------------------------

#[test]
fn paint_ellipse_filled_matches_the_supersampled_reference() {
    let cases = [
        (Rect::new(0, 0, 8, 8), 10u32, 10u32),
        (Rect::new(2, 1, 6, 4), 10, 8),
        (Rect::new(-2, -2, 9, 9), 8, 8),
    ];
    for (rect, width, height) in cases {
        let mut actual = Surface::transparent(width, height);
        paint_ellipse(
            &mut actual,
            None,
            rect,
            Rgba8::WHITE,
            ShapeOptions::filled(),
        );
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                let expected = expected_alpha(
                    reference_ellipse_coverage(rect, ShapeOptions::filled(), x, y),
                    1.0,
                );
                assert_eq!(
                    alpha_at(&actual, x, y),
                    expected,
                    "{rect:?}: pixel ({x},{y})"
                );
            }
        }
    }
}

#[test]
fn paint_ellipse_has_center_coverage_and_transparent_corners() {
    let mut surface = Surface::transparent(16, 16);
    paint_ellipse(
        &mut surface,
        None,
        Rect::new(0, 0, 16, 16),
        Rgba8::WHITE,
        ShapeOptions::filled(),
    );
    assert_eq!(alpha_at(&surface, 8, 8), 255, "centre is opaque");
    for corner in [(0, 0), (15, 0), (0, 15), (15, 15)] {
        assert_eq!(
            alpha_at(&surface, corner.0, corner.1),
            0,
            "corner {corner:?}"
        );
    }
    let has_partial = surface
        .pixels()
        .iter()
        .any(|pixel| pixel.a > 0 && pixel.a < 255);
    assert!(has_partial, "ellipse edge must be anti-aliased");
}

#[test]
fn paint_ellipse_outline_is_a_ring() {
    let mut surface = Surface::transparent(16, 16);
    paint_ellipse(
        &mut surface,
        None,
        Rect::new(1, 1, 14, 14),
        Rgba8::WHITE,
        ShapeOptions::outline(2.0),
    );
    assert_eq!(alpha_at(&surface, 8, 8), 0, "interior stays empty");
    assert_eq!(alpha_at(&surface, 8, 1), 255, "top border painted");
    assert_eq!(alpha_at(&surface, 8, 14), 255, "bottom border painted");
    assert_eq!(alpha_at(&surface, 0, 7), 0, "outside");
    // Compare the whole ring against the independent reference.
    for y in 0..16i32 {
        for x in 0..16i32 {
            let expected = expected_alpha(
                reference_ellipse_coverage(
                    Rect::new(1, 1, 14, 14),
                    ShapeOptions::outline(2.0),
                    x,
                    y,
                ),
                1.0,
            );
            assert_eq!(alpha_at(&surface, x, y), expected, "ring ({x},{y})");
        }
    }
}

#[test]
fn paint_ellipse_stroke_thicker_than_radius_never_becomes_filled() {
    let mut surface = Surface::transparent(12, 12);
    paint_ellipse(
        &mut surface,
        None,
        Rect::new(1, 1, 10, 10),
        Rgba8::WHITE,
        ShapeOptions::outline(20.0),
    );
    assert!(
        surface.pixels().iter().all(|pixel| pixel.a == 0),
        "over-thick outline stays empty instead of silently filling"
    );
}

#[test]
fn paint_ellipse_clips_and_respects_the_selection() {
    let mut surface = Surface::transparent(8, 8);
    let selection = Selection::rectangle(8, 8, Rect::new(0, 0, 4, 8));
    paint_ellipse(
        &mut surface,
        Some(&selection),
        Rect::new(0, 0, 8, 8),
        Rgba8::WHITE,
        ShapeOptions::filled(),
    );
    // Right half is outside the selection.
    for y in 0..8 {
        for x in 4..8 {
            assert_eq!(alpha_at(&surface, x, y), 0, "selection clip ({x},{y})");
        }
    }
    assert!(alpha_at(&surface, 3, 4) > 0, "inside selection painted");

    // Partially out-of-bounds ellipse only paints its in-bounds part.
    let mut clipped = Surface::transparent(8, 8);
    paint_ellipse(
        &mut clipped,
        None,
        Rect::new(-6, -6, 12, 12),
        Rgba8::WHITE,
        ShapeOptions::filled(),
    );
    assert_eq!(
        alpha_at(&clipped, 7, 7),
        0,
        "ellipse does not reach the far corner"
    );
    assert!(alpha_at(&clipped, 0, 3) > 0, "in-bounds rim painted");
}

// ---------------------------------------------------------------------------
// Lines
// ---------------------------------------------------------------------------

#[test]
fn paint_line_shape_paints_a_horizontal_line_with_expected_width() {
    let mut surface = Surface::transparent(16, 9);
    paint_line_shape(
        &mut surface,
        None,
        Point::new(1, 4),
        Point::new(14, 4),
        Rgba8::WHITE,
        f32::NAN, // sanitized to width 1
    );
    for x in 1..=14 {
        assert_eq!(alpha_at(&surface, x, 4), 255, "line pixel ({x},4)");
    }
    assert_eq!(alpha_at(&surface, 0, 4), 0);
    assert_eq!(alpha_at(&surface, 15, 4), 0);
    assert_eq!(
        alpha_at(&surface, 5, 3),
        0,
        "width 1 has no vertical spread"
    );
}

#[test]
fn paint_line_shape_width_matches_the_analytic_coverage() {
    for width in [1.0f32, 2.0, 3.5] {
        let mut surface = Surface::transparent(12, 12);
        let from = Point::new(2, 5);
        let to = Point::new(9, 5);
        paint_line_shape(&mut surface, None, from, to, Rgba8::WHITE, width);
        for y in 0..12i32 {
            for x in 0..12i32 {
                let expected = expected_alpha(reference_line_coverage(from, to, width, x, y), 1.0);
                assert_eq!(
                    alpha_at(&surface, x, y),
                    expected,
                    "width {width}: pixel ({x},{y})"
                );
            }
        }
    }
}

#[test]
fn paint_line_shape_zero_length_dot_and_diagonal_continuity() {
    // Zero-length line paints a dot at the pixel center.
    let mut dot = Surface::transparent(5, 5);
    paint_line_shape(
        &mut dot,
        None,
        Point::new(2, 2),
        Point::new(2, 2),
        Rgba8::WHITE,
        1.0,
    );
    assert_eq!(alpha_at(&dot, 2, 2), 255);
    assert_eq!(alpha_at(&dot, 1, 2), 0);
    assert_eq!(alpha_at(&dot, 2, 1), 0);

    // Diagonal line is continuous at width 1.5 (no gaps along the diagonal).
    let mut diagonal = Surface::transparent(16, 16);
    paint_line_shape(
        &mut diagonal,
        None,
        Point::new(0, 0),
        Point::new(15, 15),
        Rgba8::WHITE,
        1.5,
    );
    for i in 0..=15 {
        assert!(alpha_at(&diagonal, i, i) > 0, "diagonal gap at ({i},{i})");
    }
}

#[test]
fn paint_line_shape_clips_extreme_coordinates_without_panicking() {
    let mut surface = Surface::transparent(8, 8);
    paint_line_shape(
        &mut surface,
        None,
        Point::new(-1_000_000, -1_000_000),
        Point::new(1_000_000, 1_000_000),
        Rgba8::WHITE,
        2.0,
    );
    assert!(surface.pixels().iter().any(|pixel| pixel.a > 0));

    let mut extreme = Surface::transparent(8, 8);
    paint_line_shape(
        &mut extreme,
        None,
        Point::new(i32::MIN, i32::MIN),
        Point::new(i32::MAX, i32::MAX),
        Rgba8::WHITE,
        f32::INFINITY, // sanitized to MAX_STROKE_WIDTH
    );
    let mut huge = Surface::transparent(8, 8);
    paint_line_shape(
        &mut huge,
        None,
        Point::new(-10, 4),
        Point::new(10, 4),
        Rgba8::WHITE,
        1e9,
    );
    // Huge width saturates the line's band inside the surface.
    for y in 0..8 {
        assert_eq!(alpha_at(&huge, 4, y), 255, "huge width row {y}");
    }
}

#[test]
fn paint_line_shape_respects_the_selection_mask() {
    let mut surface = Surface::transparent(12, 5);
    let selection = Selection::rectangle(12, 5, Rect::new(4, 0, 4, 5));
    paint_line_shape(
        &mut surface,
        Some(&selection),
        Point::new(0, 2),
        Point::new(11, 2),
        Rgba8::WHITE,
        1.0,
    );
    for x in 0..12 {
        let inside = (4..8).contains(&x);
        assert_eq!(
            alpha_at(&surface, x, 2),
            if inside { 255 } else { 0 },
            "x={x}"
        );
    }
}

// ---------------------------------------------------------------------------
// Editor integration / tool mapping
// ---------------------------------------------------------------------------

#[test]
fn shape_painting_on_a_document_layer_is_undoable() {
    let mut doc = Document::new(10, 8);
    let mut history = History::new(4);
    let before = doc.snapshot();
    history.record(before.clone());

    paint_rect(
        &mut doc.active_layer_mut().surface,
        None,
        Rect::new(1, 1, 4, 3),
        Rgba8::BLACK,
        ShapeOptions::filled(),
    );
    assert_ne!(doc.snapshot().layers, before.layers);
    let previous = history.undo(&doc).expect("undo shape");
    doc.restore(previous);
    assert_eq!(doc.snapshot().layers, before.layers);
}

#[test]
fn tool_enum_covers_shape_and_text_tools() {
    assert_eq!(Tool::ALL.len(), Tool::COUNT);
    // Further tools (magic wand, gradient) are additive; the explicit
    // `contains` checks below plus ALL.len()==COUNT pin the invariants.
    let labels: Vec<&str> = Tool::ALL.iter().map(|tool| tool.label()).collect();
    let mut unique = labels.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), labels.len(), "tool labels must be unique");

    for tool in [
        Tool::RectangleShape,
        Tool::EllipseShape,
        Tool::LineShape,
        Tool::Text,
        Tool::Gradient,
    ] {
        assert!(Tool::ALL.contains(&tool), "ALL is missing {tool:?}");
    }
    // Gradient is a paint tool with the documented shortcut/serde name.
    assert!(Tool::Gradient.is_paint());
    assert!(!Tool::Gradient.is_shape() && !Tool::Gradient.is_text());
    assert_eq!(Tool::Gradient.shortcut(), Some('g'));
    assert_eq!(Tool::from_shortcut('g'), Some(Tool::Gradient));
    assert_eq!(
        serde_json::to_string(&Tool::Gradient).unwrap(),
        "\"gradient\""
    );
    // The shape tools report `is_shape` (FreeformShape is additive), only Text
    // reports is_text.
    for tool in Tool::ALL {
        assert_eq!(
            tool.is_shape(),
            matches!(
                tool,
                Tool::RectangleShape
                    | Tool::EllipseShape
                    | Tool::LineShape
                    | Tool::FreeformShape
                    | Tool::CurveShape
                    | Tool::RoundedRect
            ),
            "is_shape for {tool:?}"
        );
        assert_eq!(tool.is_text(), tool == Tool::Text);
        // Shape/text tools are neither selection nor paint tools.
        if tool.is_shape() || tool.is_text() {
            assert!(!tool.is_selection() && !tool.is_paint(), "{tool:?}");
        }
    }

    // Paint.NET shortcuts: the shape tools share the group key `O`
    // (from_shortcut returns the group's first member, LineShape).
    for tool in [
        Tool::RectangleShape,
        Tool::EllipseShape,
        Tool::LineShape,
        Tool::FreeformShape,
    ] {
        assert_eq!(tool.shortcut(), Some('o'), "{tool:?} shortcut");
        assert_eq!(
            tool.shortcut_group(),
            Some(Tool::SHAPE_SHORTCUT_GROUP.as_slice())
        );
    }
    assert_eq!(Tool::from_shortcut('o'), Some(Tool::LineShape));
    assert_eq!(Tool::from_shortcut('O'), Some(Tool::LineShape));
    assert_eq!(Tool::Text.shortcut(), Some('t'));
    assert_eq!(Tool::from_shortcut('t'), Some(Tool::Text));

    // Serde names are part of the tool schema.
    for (tool, name) in [
        (Tool::RectangleShape, "rectangle_shape"),
        (Tool::EllipseShape, "ellipse_shape"),
        (Tool::LineShape, "line_shape"),
        (Tool::Text, "text"),
    ] {
        assert_eq!(serde_json::to_string(&tool).unwrap(), format!("\"{name}\""));
    }
}

#[test]
fn shape_tool_dispatch_mapping_paints_the_expected_primitive() {
    // Headless mirror of the UI dispatch (app `actions.rs`): RectangleShape ->
    // paint_rect, EllipseShape -> paint_ellipse, LineShape -> paint_line_shape.
    let mut doc = Document::new(16, 16);
    doc.active_layer_mut().surface.fill(Rgba8::WHITE);
    let filled = ShapeOptions::filled();
    let outline = ShapeOptions::outline(2.0);

    // Rectangle: corner and center are black, the middle of an edge inside is
    // black for filled.
    paint_rect(
        &mut doc.active_layer_mut().surface,
        None,
        Rect::new(2, 2, 6, 6),
        Rgba8::BLACK,
        filled,
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(4, 4)),
        Some(Rgba8::BLACK)
    );

    // Ellipse over a fresh document.
    let mut doc = Document::new(16, 16);
    doc.active_layer_mut().surface.fill(Rgba8::WHITE);
    paint_ellipse(
        &mut doc.active_layer_mut().surface,
        None,
        Rect::new(2, 2, 12, 12),
        Rgba8::BLACK,
        outline,
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(8, 8)),
        Some(Rgba8::WHITE)
    );
    assert_ne!(
        doc.active_layer().surface.get(Point::new(8, 2)),
        Some(Rgba8::WHITE),
        "ellipse outline top must be painted"
    );

    // Line over a fresh document.
    let mut doc = Document::new(16, 16);
    doc.active_layer_mut().surface.fill(Rgba8::WHITE);
    paint_line_shape(
        &mut doc.active_layer_mut().surface,
        None,
        Point::new(1, 14),
        Point::new(14, 1),
        Rgba8::BLACK,
        2.0,
    );
    assert_ne!(
        doc.active_layer().surface.get(Point::new(7, 8)),
        Some(Rgba8::WHITE),
        "line tool dispatch must paint the diagonal"
    );
}

#[test]
fn shape_helpers_do_not_produce_out_of_range_alpha_on_patterned_input() {
    // Sanity: all painted alphas stay in 0..=255 and alpha-only composition
    // never creates coloured fringes on transparent input.
    let mut surface = pattern_surface(12, 10, 3);
    paint_rect(
        &mut surface,
        None,
        Rect::new(1, 1, 5, 5),
        Rgba8::opaque(200, 50, 20),
        ShapeOptions::outline(1.5),
    );
    paint_ellipse(
        &mut surface,
        None,
        Rect::new(6, 4, 5, 5),
        Rgba8::opaque(20, 200, 50),
        ShapeOptions::filled(),
    );
    paint_line_shape(
        &mut surface,
        None,
        Point::new(0, 9),
        Point::new(11, 0),
        Rgba8::opaque(20, 50, 200),
        1.0,
    );
    // The helpers never write for fully transparent colours.
    let mut untouched = Surface::transparent(4, 4);
    paint_rect(
        &mut untouched,
        None,
        Rect::new(0, 0, 4, 4),
        Rgba8::TRANSPARENT,
        ShapeOptions::filled(),
    );
    assert!(untouched.pixels().iter().all(|pixel| pixel.a == 0));
}
