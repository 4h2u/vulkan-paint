//! Cross-crate tests: the gradient tool (`GradientKind`/`GradientOptions`/
//! `paint_gradient`) and its headless UI wiring.
//!
//! All seven gradient kinds are verified against an independent re-implementation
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
                let length = length_sq.sqrt();
                let radial = (dx * dx + dy * dy).sqrt() / length;
                let conical = (dy.atan2(dx) - vector_y.atan2(vector_x))
                    .rem_euclid(std::f32::consts::TAU)
                    / std::f32::consts::TAU;
                let raw = match options.kind {
                    GradientKind::Linear => (dx * vector_x + dy * vector_y) / length_sq,
                    GradientKind::LinearReflected => {
                        (dx * vector_x + dy * vector_y).abs() / length_sq
                    }
                    GradientKind::Diamond => (dx.abs() + dy.abs()) / length,
                    GradientKind::Radial => radial,
                    GradientKind::Conical => conical,
                    GradientKind::SpiralClockwise => (conical + radial).rem_euclid(1.0),
                    GradientKind::SpiralAnticlockwise => (conical - radial).rem_euclid(1.0),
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
    assert_eq!(GradientKind::COUNT, 7);
    assert_eq!(GradientKind::ALL.len(), GradientKind::COUNT);
    assert_eq!(GradientKind::default(), GradientKind::Linear);
    assert_eq!(
        GradientKind::ALL,
        [
            GradientKind::Linear,
            GradientKind::LinearReflected,
            GradientKind::Diamond,
            GradientKind::Radial,
            GradientKind::Conical,
            GradientKind::SpiralClockwise,
            GradientKind::SpiralAnticlockwise
        ]
    );
    for (kind, label, json) in [
        (GradientKind::Linear, "Linear", "\"linear\""),
        (
            GradientKind::LinearReflected,
            "Linear Reflected",
            "\"linear_reflected\"",
        ),
        (GradientKind::Diamond, "Diamond", "\"diamond\""),
        (GradientKind::Radial, "Radial", "\"radial\""),
        (GradientKind::Conical, "Conical", "\"conical\""),
        (
            GradientKind::SpiralClockwise,
            "Spiral Clockwise",
            "\"spiral_clockwise\"",
        ),
        (
            GradientKind::SpiralAnticlockwise,
            "Spiral Anticlockwise",
            "\"spiral_anticlockwise\"",
        ),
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
    // Headless mirror of `gradient_kind_label`: all seven kinds have unique labels.
    let labels: Vec<&str> = GradientKind::ALL.iter().map(|kind| kind.label()).collect();
    let mut unique = labels.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), labels.len());
    assert_eq!(
        labels,
        [
            "Linear",
            "Linear Reflected",
            "Diamond",
            "Radial",
            "Conical",
            "Spiral Clockwise",
            "Spiral Anticlockwise"
        ]
    );
}

// ---------------------------------------------------------------------------
// Seven gradient kinds (task-303)
// ---------------------------------------------------------------------------

#[test]
fn all_seven_gradient_kinds_match_the_independent_reference() {
    let from = Point::new(2, 3);
    let to = Point::new(6, 3);
    for kind in GradientKind::ALL {
        for (start, end) in [
            (Rgba8::BLACK, Rgba8::WHITE),
            (Rgba8::RED, Rgba8::BLUE),
            (Rgba8::new(10, 20, 30, 0), Rgba8::new(200, 100, 50, 128)),
        ] {
            let mut actual = Surface::transparent(9, 7);
            paint_gradient(&mut actual, None, from, to, gradient(kind, start, end));
            let expected = reference_paint_gradient(
                &Surface::transparent(9, 7),
                None,
                from,
                to,
                gradient(kind, start, end),
            );
            assert_eq!(actual, expected, "{kind:?} with {start:?}->{end:?}");
        }
    }
    // All seven kinds produce pairwise different images for a distinctive setup.
    let mut distinct = std::collections::HashSet::new();
    for kind in GradientKind::ALL {
        let mut surface = Surface::transparent(13, 11);
        paint_gradient(
            &mut surface,
            None,
            Point::new(6, 5),
            Point::new(12, 5),
            gradient(kind, Rgba8::BLACK, Rgba8::WHITE),
        );
        assert!(
            distinct.insert(surface.pixels().to_vec()),
            "{kind:?} duplicate"
        );
    }
    assert_eq!(distinct.len(), 7);
}

#[test]
fn gradient_kind_t_reference_rows() {
    // 15x11, from (4,5), to (8,5): v = (4,0), len = 4, len² = 16.
    // Black -> white: the red channel is the rounded t ramp.
    let from = Point::new(4, 5);
    let to = Point::new(8, 5);
    let render = |kind| {
        let mut surface = Surface::transparent(15, 11);
        paint_gradient(
            &mut surface,
            None,
            from,
            to,
            gradient(kind, Rgba8::BLACK, Rgba8::WHITE),
        );
        surface
    };
    let value = |surface: &Surface, x: i32, y: i32| surface.get(Point::new(x, y)).unwrap().r;
    let linear = render(GradientKind::Linear);
    assert_eq!(value(&linear, 6, 5), 128); // d=(2,0) -> 0.5
    assert_eq!(value(&linear, 3, 5), 0); // d=(-1,0) -> clamp 0
    assert_eq!(value(&linear, 10, 5), 255); // d=(6,0) -> clamp 1
    let reflected = render(GradientKind::LinearReflected);
    assert_eq!(value(&reflected, 6, 5), 128); // |2|/4
    assert_eq!(value(&reflected, 2, 5), 128); // |−2|/4 (symmetric around from)
    assert_eq!(value(&reflected, 10, 5), 255); // clamp 1
    let diamond = render(GradientKind::Diamond);
    assert_eq!(value(&diamond, 5, 6), 128); // (|1|+|1|)/4
    assert_eq!(value(&diamond, 6, 7), 255); // (2+2)/4
    let radial = render(GradientKind::Radial);
    assert_eq!(value(&radial, 6, 5), 128); // 2/4
    assert_eq!(value(&radial, 7, 9), 255); // sqrt(9+16)/4
    let conical = render(GradientKind::Conical);
    assert_eq!(value(&conical, 4, 6), 64); // d=(0,1) -> 0.25
    assert_eq!(value(&conical, 3, 5), 128); // d=(−1,0) -> 0.5
    assert_eq!(value(&conical, 4, 4), 191); // d=(0,−1) -> 0.75
    assert_eq!(value(&conical, 5, 5), 0); // d=(1,0) -> 0
    for kind in [
        GradientKind::SpiralClockwise,
        GradientKind::SpiralAnticlockwise,
    ] {
        let spiral = render(kind);
        assert_eq!(value(&spiral, 4, 7), 191, "{kind:?}"); // d=(0,2): conical .75
        assert_eq!(value(&spiral, 6, 5), 128, "{kind:?}"); // d=(2,0): .5
        assert_eq!(value(&spiral, 2, 5), 0, "{kind:?}"); // d=(−2,0): 0
    }
    // d=(2,2): conical=0.125, radial=√8/4≈0.7071 -> CW≈0.8321, CCW≈0.4179.
    let cw = render(GradientKind::SpiralClockwise);
    let ccw = render(GradientKind::SpiralAnticlockwise);
    let cw_value = value(&cw, 6, 7) as i32;
    let ccw_value = value(&ccw, 6, 7) as i32;
    assert!((cw_value - 212).abs() <= 2, "CW {cw_value}");
    assert!((ccw_value - 107).abs() <= 2, "CCW {ccw_value}");
    // `from` pixel is the start colour for every kind; opaque endpoints keep alpha.
    for kind in GradientKind::ALL {
        assert_eq!(value(&render(kind), 4, 5), 0, "{kind:?} start colour");
        assert!(
            render(kind).pixels().iter().all(|pixel| pixel.a == 255),
            "{kind:?} opaque alpha"
        );
    }
}

#[test]
fn gradient_kind_properties_selection_alpha_and_degenerate_cases() {
    // from == to fills everything with the start colour for every kind.
    for kind in GradientKind::ALL {
        let mut surface = Surface::transparent(5, 4);
        let start = Rgba8::new(20, 40, 60, 200);
        paint_gradient(
            &mut surface,
            None,
            Point::new(2, 2),
            Point::new(2, 2),
            gradient(kind, start, Rgba8::WHITE),
        );
        assert!(
            surface.pixels().iter().all(|pixel| pixel.a == 200),
            "{kind:?} start fill"
        );
    }
    // Selection coverage scales source alpha (128 -> alpha 128).
    let mut selection = Selection::empty(9, 7);
    for y in 0..7 {
        for x in 0..9 {
            assert!(selection.set_coverage(Point::new(x, y), 128));
        }
    }
    for kind in GradientKind::ALL {
        let mut surface = Surface::transparent(9, 7);
        paint_gradient(
            &mut surface,
            Some(&selection),
            Point::new(2, 3),
            Point::new(7, 3),
            gradient(kind, Rgba8::BLACK, Rgba8::WHITE),
        );
        assert!(
            surface.pixels().iter().all(|pixel| pixel.a == 128),
            "{kind:?} coverage alpha"
        );
    }
    // LinearReflected is symmetric around `from`.
    let width = 17;
    let from = Point::new(8, 5);
    let to = Point::new(14, 5);
    let mut reflected = Surface::transparent(width, 11);
    paint_gradient(
        &mut reflected,
        None,
        from,
        to,
        gradient(GradientKind::LinearReflected, Rgba8::BLACK, Rgba8::WHITE),
    );
    for offset in 1..=6 {
        assert_eq!(
            reflected.get(Point::new(8 + offset, 5)),
            reflected.get(Point::new(8 - offset, 5)),
            "offset {offset}"
        );
    }
    // Rotating the Conical direction rotates the image.
    let mut left = Surface::transparent(9, 9);
    paint_gradient(
        &mut left,
        None,
        Point::new(4, 4),
        Point::new(8, 4),
        gradient(GradientKind::Conical, Rgba8::BLACK, Rgba8::WHITE),
    );
    let mut down = Surface::transparent(9, 9);
    paint_gradient(
        &mut down,
        None,
        Point::new(4, 4),
        Point::new(4, 8),
        gradient(GradientKind::Conical, Rgba8::BLACK, Rgba8::WHITE),
    );
    assert_ne!(left, down, "conical direction changes the image");
    // 0-sized surfaces are safe for every kind.
    for kind in GradientKind::ALL {
        let mut empty = Surface::transparent(0, 0);
        paint_gradient(
            &mut empty,
            None,
            from,
            to,
            gradient(kind, Rgba8::BLACK, Rgba8::WHITE),
        );
        assert_eq!(empty.pixels().len(), 0);
    }
}
