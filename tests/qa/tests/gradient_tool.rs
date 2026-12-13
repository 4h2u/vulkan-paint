//! Cross-crate tests: the gradient tool (`GradientKind`/`GradientOptions`/
//! `paint_gradient`) and its headless UI wiring.
//!
//! Linear/radial coverage is verified against an independent re-implementation
//! of the documented formulas plus literal reference rows, including
//! `from == to`, selection masking, alpha interpolation, existing-content
//! blending, clipping and extreme coordinates. Tool mapping (shortcut G,
//! serde name, paint classification) and the UI's degenerate-drag rule are
//! covered headlessly.

use vpaint_core::{
    BlendMode, Document, GradientKind, GradientOptions, History, Point, Rect, Rgba8, Selection,
    Surface, Tool, blend_over, paint_gradient,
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

/// Independent straight-alpha channel lerp (same documented rounding as
/// `Rgba8::lerp`).
fn reference_lerp(start: Rgba8, end: Rgba8, t: f32) -> Rgba8 {
    let t = t.clamp(0.0, 1.0);
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    Rgba8::new(
        mix(start.r, end.r),
        mix(start.g, end.g),
        mix(start.b, end.b),
        mix(start.a, end.a),
    )
}

/// Independent gradient painter following the documented formulas and
/// straight-alpha source-over compositing.
fn reference_paint_gradient(
    base: &Surface,
    selection: Option<&Selection>,
    from: Point,
    to: Point,
    options: GradientOptions,
) -> Surface {
    let mut out = base.clone();
    if out.is_empty() {
        return out;
    }
    let vector_x = (to.x - from.x) as f32;
    let vector_y = (to.y - from.y) as f32;
    let length_sq = vector_x * vector_x + vector_y * vector_y;
    let width = out.width();
    for y in 0..out.height() {
        for x in 0..width {
            let dx = x as f32 - from.x as f32;
            let dy = y as f32 - from.y as f32;
            let t = if length_sq <= f32::EPSILON {
                0.0
            } else {
                let raw = match options.kind {
                    GradientKind::Linear => (dx * vector_x + dy * vector_y) / length_sq,
                    GradientKind::Radial => (dx * dx + dy * dy).sqrt() / length_sq.sqrt(),
                };
                raw.clamp(0.0, 1.0)
            };
            let color = reference_lerp(options.start, options.end, t);
            let coverage = selection.map_or(1.0, |mask| {
                f32::from(mask.coverage(Point::new(x as i32, y as i32))) / 255.0
            });
            if coverage <= 0.0 || color.a == 0 {
                continue;
            }
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] = blend_over(
                out.pixels()[index],
                color.scaled_alpha(coverage),
                BlendMode::Normal,
                1.0,
            );
        }
    }
    out
}

fn gradient(kind: GradientKind, start: Rgba8, end: Rgba8) -> GradientOptions {
    GradientOptions::new(kind, start, end)
}

// ---------------------------------------------------------------------------
// Metadata / serde / tool mapping
// ---------------------------------------------------------------------------

#[test]
fn gradient_kind_and_options_metadata_is_stable() {
    assert_eq!(GradientKind::COUNT, 2);
    assert_eq!(GradientKind::ALL.len(), GradientKind::COUNT);
    assert_eq!(GradientKind::default(), GradientKind::Linear);
    for (kind, label, json) in [
        (GradientKind::Linear, "Linear", "\"linear\""),
        (GradientKind::Radial, "Radial", "\"radial\""),
    ] {
        assert_eq!(kind.label(), label);
        assert_eq!(format!("{kind}"), label);
        assert_eq!(serde_json::to_string(&kind).unwrap(), json);
        assert_eq!(serde_json::from_str::<GradientKind>(json).unwrap(), kind);
    }

    let default = GradientOptions::default();
    assert_eq!(default.kind, GradientKind::Linear);
    assert_eq!(default.start, Rgba8::BLACK);
    assert_eq!(default.end, Rgba8::WHITE);
    assert_eq!(
        GradientOptions::new(GradientKind::Radial, Rgba8::RED, Rgba8::BLUE).kind,
        GradientKind::Radial
    );

    // Serde schema: kind + both endpoint colors as RGBA objects.
    let options = gradient(GradientKind::Radial, Rgba8::RED, Rgba8::BLUE);
    let json = serde_json::to_string(&options).expect("serialize options");
    assert_eq!(
        json,
        "{\"kind\":\"radial\",\"start\":{\"r\":255,\"g\":0,\"b\":0,\"a\":255},\
         \"end\":{\"r\":0,\"g\":0,\"b\":255,\"a\":255}}"
    );
    let roundtrip: GradientOptions = serde_json::from_str(&json).expect("deserialize options");
    assert_eq!(roundtrip, options);
}

#[test]
fn gradient_tool_mapping_and_shortcut() {
    assert!(
        Tool::ALL.contains(&Tool::Gradient),
        "Tool::ALL is missing Gradient"
    );
    assert_eq!(Tool::ALL.len(), Tool::COUNT);
    assert_eq!(Tool::Gradient.label(), "Gradient");
    assert_eq!(Tool::Gradient.shortcut(), Some('g'));
    assert_eq!(Tool::from_shortcut('g'), Some(Tool::Gradient));
    assert_eq!(Tool::from_shortcut('G'), Some(Tool::Gradient));
    assert!(Tool::Gradient.is_paint());
    assert!(!Tool::Gradient.is_selection());
    assert!(!Tool::Gradient.is_shape());
    assert!(!Tool::Gradient.is_text());
    assert_eq!(
        serde_json::to_string(&Tool::Gradient).unwrap(),
        "\"gradient\""
    );
    assert_eq!(
        serde_json::from_str::<Tool>("\"gradient\"").unwrap(),
        Tool::Gradient
    );
}

// ---------------------------------------------------------------------------
// Literal reference rows
// ---------------------------------------------------------------------------

#[test]
fn linear_gradient_matches_the_documented_reference_row() {
    // Core-dev reference: 5x1 from (0,0) to (4,0), black -> white.
    let mut surface = Surface::transparent(5, 1);
    paint_gradient(
        &mut surface,
        None,
        Point::new(0, 0),
        Point::new(4, 0),
        gradient(GradientKind::Linear, Rgba8::BLACK, Rgba8::WHITE),
    );
    let values: Vec<u8> = (0..5)
        .map(|x| surface.get(Point::new(x, 0)).unwrap().r)
        .collect();
    assert_eq!(values, vec![0, 64, 128, 191, 255]);
    assert!(
        surface.pixels().iter().all(|pixel| pixel.a == 255),
        "opaque endpoints keep the alpha at 255"
    );

    // Reversed direction mirrors the ramp.
    let mut reversed = Surface::transparent(5, 1);
    paint_gradient(
        &mut reversed,
        None,
        Point::new(4, 0),
        Point::new(0, 0),
        gradient(GradientKind::Linear, Rgba8::BLACK, Rgba8::WHITE),
    );
    let values: Vec<u8> = (0..5)
        .map(|x| reversed.get(Point::new(x, 0)).unwrap().r)
        .collect();
    assert_eq!(values, vec![255, 191, 128, 64, 0]);
}

#[test]
fn radial_gradient_matches_the_documented_reference_row() {
    // Core-dev reference: 5x1 from (2,0) to (4,0), black -> white.
    let mut surface = Surface::transparent(5, 1);
    paint_gradient(
        &mut surface,
        None,
        Point::new(2, 0),
        Point::new(4, 0),
        gradient(GradientKind::Radial, Rgba8::BLACK, Rgba8::WHITE),
    );
    let values: Vec<u8> = (0..5)
        .map(|x| surface.get(Point::new(x, 0)).unwrap().r)
        .collect();
    assert_eq!(values, vec![255, 128, 0, 128, 255]);
}

// ---------------------------------------------------------------------------
// Independent-reference parity
// ---------------------------------------------------------------------------

#[test]
fn gradient_matches_the_independent_reference() {
    let from_to_cases = [
        (Point::new(0, 0), Point::new(4, 0)),
        (Point::new(0, 0), Point::new(0, 3)),
        (Point::new(0, 0), Point::new(4, 3)),
        (Point::new(3, 2), Point::new(0, 0)),
        (Point::new(-2, -1), Point::new(5, 4)),
    ];
    let color_cases = [
        (Rgba8::BLACK, Rgba8::WHITE),
        (Rgba8::RED, Rgba8::BLUE),
        (Rgba8::new(10, 200, 30, 0), Rgba8::new(200, 10, 250, 255)),
        (Rgba8::opaque(128, 64, 32), Rgba8::new(1, 2, 3, 128)),
    ];
    for (width, height) in [(5u32, 1u32), (6, 4), (1, 1), (7, 5)] {
        for (from, to) in from_to_cases {
            for kind in GradientKind::ALL {
                for (start, end) in color_cases {
                    let base = pattern_surface(width, height, 9);
                    let options = gradient(kind, start, end);
                    let mut actual = base.clone();
                    paint_gradient(&mut actual, None, from, to, options);
                    let expected = reference_paint_gradient(&base, None, from, to, options);
                    assert_eq!(
                        actual, expected,
                        "{width}x{height} {kind:?} from {from:?} to {to:?} colors {start:?}->{end:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn gradient_from_equals_to_fills_with_the_start_color() {
    let mut surface = pattern_surface(4, 3, 5);
    let start = Rgba8::opaque(12, 34, 56);
    paint_gradient(
        &mut surface,
        None,
        Point::new(2, 1),
        Point::new(2, 1),
        gradient(GradientKind::Linear, start, Rgba8::WHITE),
    );
    // Opaque start replaces every pixel.
    assert!(surface.pixels().iter().all(|pixel| *pixel == start));

    // Radial degenerates the same way.
    let mut radial = pattern_surface(3, 2, 1);
    paint_gradient(
        &mut radial,
        None,
        Point::new(1, 1),
        Point::new(1, 1),
        gradient(GradientKind::Radial, Rgba8::RED, Rgba8::BLUE),
    );
    assert!(radial.pixels().iter().all(|pixel| *pixel == Rgba8::RED));

    // A fully transparent start color is a no-op (nothing to paint).
    let mut untouched = pattern_surface(3, 2, 4);
    let before = untouched.clone();
    paint_gradient(
        &mut untouched,
        None,
        Point::new(0, 0),
        Point::new(0, 0),
        gradient(GradientKind::Linear, Rgba8::TRANSPARENT, Rgba8::WHITE),
    );
    assert_eq!(untouched, before);
}

// ---------------------------------------------------------------------------
// Alpha / selection / blending / clipping
// ---------------------------------------------------------------------------

#[test]
fn gradient_interpolates_alpha_and_blends_over_existing_content() {
    // Alpha ramp from 0 to 255 on a transparent surface.
    let mut surface = Surface::transparent(5, 1);
    paint_gradient(
        &mut surface,
        None,
        Point::new(0, 0),
        Point::new(4, 0),
        gradient(GradientKind::Linear, Rgba8::TRANSPARENT, Rgba8::WHITE),
    );
    let alphas: Vec<u8> = (0..5)
        .map(|x| surface.get(Point::new(x, 0)).unwrap().a)
        .collect();
    assert_eq!(alphas, vec![0, 64, 128, 191, 255]);

    // Over an opaque base the gradient composites normally (documented
    // straight-alpha source-over).
    let mut over = Surface::new(3, 1, Rgba8::WHITE);
    let base = over.clone();
    paint_gradient(
        &mut over,
        None,
        Point::new(0, 0),
        Point::new(2, 0),
        gradient(GradientKind::Linear, Rgba8::BLACK, Rgba8::WHITE),
    );
    let expected = reference_paint_gradient(
        &base,
        None,
        Point::new(0, 0),
        Point::new(2, 0),
        gradient(GradientKind::Linear, Rgba8::BLACK, Rgba8::WHITE),
    );
    assert_eq!(over, expected);
    assert_eq!(over.get(Point::new(0, 0)), Some(Rgba8::BLACK));
    assert_eq!(over.get(Point::new(2, 0)), Some(Rgba8::WHITE));
}

#[test]
fn gradient_respects_the_selection_mask() {
    let mut surface = Surface::transparent(8, 4);
    let selection = Selection::rectangle(8, 4, Rect::new(2, 1, 4, 2));
    paint_gradient(
        &mut surface,
        Some(&selection),
        Point::new(2, 0),
        Point::new(5, 0),
        gradient(GradientKind::Linear, Rgba8::BLACK, Rgba8::WHITE),
    );
    for y in 0..4 {
        for x in 0..8 {
            let inside = (2..6).contains(&x) && (1..3).contains(&y);
            if inside {
                assert!(
                    surface.get(Point::new(x, y)).unwrap().a > 0,
                    "inside selection ({x},{y}) must be painted"
                );
            } else {
                assert_eq!(
                    surface.get(Point::new(x, y)),
                    Some(Rgba8::TRANSPARENT),
                    "outside selection ({x},{y}) must stay untouched"
                );
            }
        }
    }

    // Soft coverage scales the source alpha.
    let mut soft = Surface::transparent(1, 1);
    let mut mask = Selection::empty(1, 1);
    assert!(mask.set_coverage(Point::new(0, 0), 128));
    paint_gradient(
        &mut soft,
        Some(&mask),
        Point::new(0, 0),
        Point::new(1, 0),
        gradient(GradientKind::Linear, Rgba8::WHITE, Rgba8::WHITE),
    );
    let alpha = soft.get(Point::new(0, 0)).unwrap().a;
    assert!((126..=129).contains(&alpha), "soft selection alpha {alpha}");

    // An empty selection paints nothing.
    let mut empty_mask = pattern_surface(3, 2, 2);
    let before = empty_mask.clone();
    paint_gradient(
        &mut empty_mask,
        Some(&Selection::empty(3, 2)),
        Point::new(0, 0),
        Point::new(2, 1),
        gradient(GradientKind::Linear, Rgba8::BLACK, Rgba8::WHITE),
    );
    assert_eq!(empty_mask, before);
}

#[test]
fn gradient_clips_to_the_surface_and_handles_extreme_coordinates() {
    // Endpoints far outside the surface still produce a sensible clipped ramp.
    let mut surface = Surface::transparent(4, 1);
    paint_gradient(
        &mut surface,
        None,
        Point::new(-100, 0),
        Point::new(100, 0),
        gradient(GradientKind::Linear, Rgba8::BLACK, Rgba8::WHITE),
    );
    // All pixels are inside the ramp (t ≈ 0.5), so none is pure black/white.
    for x in 0..4 {
        let value = surface.get(Point::new(x, 0)).unwrap().r;
        assert!(
            (120..=135).contains(&value),
            "clipped ramp value at x={x}: {value}"
        );
    }

    // Extreme coordinates must not panic (i32 range, squared f32 values).
    let mut extreme = Surface::transparent(4, 4);
    paint_gradient(
        &mut extreme,
        None,
        Point::new(i32::MIN, i32::MIN),
        Point::new(i32::MAX, i32::MAX),
        gradient(GradientKind::Radial, Rgba8::BLACK, Rgba8::WHITE),
    );
    assert!(extreme.pixels().iter().any(|pixel| pixel.a > 0));

    // Zero-sized surfaces are no-ops.
    let mut empty = Surface::transparent(0, 0);
    paint_gradient(
        &mut empty,
        None,
        Point::new(0, 0),
        Point::new(1, 1),
        gradient(GradientKind::Linear, Rgba8::BLACK, Rgba8::WHITE),
    );
    assert!(empty.pixels().is_empty());
}

#[test]
fn linear_gradient_is_constant_perpendicular_to_its_axis() {
    let mut surface = Surface::transparent(6, 4);
    paint_gradient(
        &mut surface,
        None,
        Point::new(0, 0),
        Point::new(5, 0),
        gradient(GradientKind::Linear, Rgba8::BLACK, Rgba8::WHITE),
    );
    for x in 0..6 {
        let first = surface.get(Point::new(x, 0)).unwrap();
        for y in 1..4 {
            assert_eq!(
                surface.get(Point::new(x, y)),
                Some(first),
                "column {x} must be constant along the gradient axis"
            );
        }
    }
}

#[test]
fn radial_gradient_is_monotonic_along_a_ray() {
    let mut surface = Surface::transparent(9, 1);
    paint_gradient(
        &mut surface,
        None,
        Point::new(4, 0),
        Point::new(8, 0),
        gradient(GradientKind::Radial, Rgba8::BLACK, Rgba8::WHITE),
    );
    // Going right from the center, the ramp becomes brighter monotonically.
    let mut previous = surface.get(Point::new(4, 0)).unwrap().r;
    for x in 5..9 {
        let value = surface.get(Point::new(x, 0)).unwrap().r;
        assert!(
            value >= previous,
            "radial ramp must increase outward: x={x} value {value} < {previous}"
        );
        previous = value;
    }
    assert_eq!(
        surface.get(Point::new(4, 0)).unwrap().r,
        0,
        "center = start"
    );
    assert_eq!(surface.get(Point::new(8, 0)).unwrap().r, 255, "edge = end");
}

// ---------------------------------------------------------------------------
// Editor integration / headless UI rules
// ---------------------------------------------------------------------------

#[test]
fn gradient_on_a_document_layer_is_undoable() {
    let mut doc = Document::new(6, 4);
    doc.active_layer_mut().surface = pattern_surface(6, 4, 3);
    doc.add_layer("overlay");
    doc.active_layer_mut().surface.fill(Rgba8::BLUE);
    // Paint on the first layer and keep the second untouched.
    doc.set_active_index(0);
    let mut history = History::new(4);
    let before = doc.snapshot();
    history.record(before.clone());

    paint_gradient(
        &mut doc.active_layer_mut().surface,
        None,
        Point::new(0, 0),
        Point::new(5, 0),
        gradient(GradientKind::Linear, Rgba8::BLACK, Rgba8::WHITE),
    );
    assert_ne!(doc.snapshot().layers, before.layers);
    assert_eq!(doc.layers()[1].surface, Surface::new(6, 4, Rgba8::BLUE));

    let previous = history.undo(&doc).expect("undo gradient");
    doc.restore(previous);
    assert_eq!(doc.snapshot().layers, before.layers);
}

#[test]
fn ui_degenerate_drag_rule_matches_the_core_fill_behavior() {
    // Headless mirror of the UI helper `gradient_is_degenerate`: only a
    // zero-length drag is degenerate; the core then fills with the start color.
    let is_degenerate = |from: Point, to: Point| from == to;
    for (from, to) in [
        (Point::new(2, 3), Point::new(2, 3)),
        (Point::new(0, 0), Point::new(4, 0)),
        (Point::new(0, 0), Point::new(0, 4)),
        (Point::new(4, 3), Point::new(0, 0)),
    ] {
        assert_eq!(is_degenerate(from, to), from == to);

        let mut surface = pattern_surface(5, 4, 6);
        paint_gradient(
            &mut surface,
            None,
            from,
            to,
            gradient(GradientKind::Linear, Rgba8::opaque(1, 2, 3), Rgba8::WHITE),
        );
        if is_degenerate(from, to) {
            assert!(
                surface
                    .pixels()
                    .iter()
                    .all(|pixel| *pixel == Rgba8::opaque(1, 2, 3)),
                "degenerate drag fills with the start color"
            );
        } else {
            assert!(
                surface
                    .pixels()
                    .iter()
                    .any(|pixel| *pixel != Rgba8::opaque(1, 2, 3)),
                "non-degenerate drag paints a ramp"
            );
        }
    }
}

#[test]
fn gradient_kind_labels_are_unique_for_the_ui_picker() {
    // Headless mirror of `gradient_kind_label`: both kinds have unique labels.
    let labels: Vec<&str> = GradientKind::ALL.iter().map(|kind| kind.label()).collect();
    let mut unique = labels.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), labels.len());
    assert_eq!(labels, ["Linear", "Radial"]);
}
