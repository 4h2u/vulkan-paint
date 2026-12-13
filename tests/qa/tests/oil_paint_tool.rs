//! Cross-crate tests: the Oil Paint effect (`EffectSpec::OilPaint`, a Kuwahara
//! filter).
//!
//! The filter is verified against an independent re-implementation of the
//! documented algorithm: `r = clamp(brush_size, 1, 8)`, four `(r+1)²` quadrants
//! around each pixel (TL/TR/BL/BR, centre included, edge-repeat sampling),
//! Rec.601 luma population variance, earliest-quadrant tie-break with an epsilon
//! of `1e-5`, RGB mean of the least-varying quadrant, alpha copied
//! byte-identically.

use vpaint_core::{
    Document, EffectSpec, History, LUMA_BLUE, LUMA_GREEN, LUMA_RED, OIL_PAINT_DEFAULT_BRUSH_SIZE,
    OIL_PAINT_MAX_BRUSH_SIZE, OIL_PAINT_MIN_BRUSH_SIZE, OIL_PAINT_VARIANCE_EPSILON, Point, Rect,
    Rgba8, Selection, Surface, apply_effect, apply_masked, oil_paint, sanitize_oil_brush_size,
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

fn unorm(value: f32) -> u8 {
    if value.is_finite() {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        0
    }
}

/// Independent Kuwahara reference following the documented contract.
fn reference_oil_paint(input: &Surface, brush_size: u32) -> Surface {
    let radius = i64::from(sanitize_oil_brush_size(brush_size));
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let width = i64::from(input.width());
    let height = i64::from(input.height());
    let sample = |x: i64, y: i64| -> Rgba8 {
        let x = x.clamp(0, width - 1) as usize;
        let y = y.clamp(0, height - 1) as usize;
        input.pixels()[y * width as usize + x]
    };
    for y in 0..height {
        for x in 0..width {
            let mut best_variance = f32::INFINITY;
            let mut best_mean = [0.0f32; 3];
            let mut has_best = false;
            // TL, TR, BL, BR; the earliest quadrant wins near-ties.
            for quadrant in 0..4u32 {
                let (x_start, x_end, y_start, y_end) = match quadrant {
                    0 => (x - radius, x, y - radius, y),
                    1 => (x, x + radius, y - radius, y),
                    2 => (x - radius, x, y, y + radius),
                    _ => (x, x + radius, y, y + radius),
                };
                let mut sum_luma = 0.0f32;
                let mut sum_luma_sq = 0.0f32;
                let mut sum_rgb = [0.0f32; 3];
                let mut count = 0.0f32;
                for sample_y in y_start..=y_end {
                    for sample_x in x_start..=x_end {
                        let [r, g, b, _] = sample(sample_x, sample_y).to_f32();
                        let luma = LUMA_RED * r + LUMA_GREEN * g + LUMA_BLUE * b;
                        sum_luma += luma;
                        sum_luma_sq += luma * luma;
                        sum_rgb[0] += r;
                        sum_rgb[1] += g;
                        sum_rgb[2] += b;
                        count += 1.0;
                    }
                }
                let mean_luma = sum_luma / count;
                let variance = (sum_luma_sq / count - mean_luma * mean_luma).max(0.0);
                if !has_best || variance < best_variance - OIL_PAINT_VARIANCE_EPSILON {
                    has_best = true;
                    best_variance = variance;
                    best_mean = [sum_rgb[0] / count, sum_rgb[1] / count, sum_rgb[2] / count];
                }
            }
            let index = y as usize * width as usize + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] = Rgba8::new(
                unorm(best_mean[0]),
                unorm(best_mean[1]),
                unorm(best_mean[2]),
                alpha,
            );
        }
    }
    out
}

fn oil(brush_size: u32) -> EffectSpec {
    EffectSpec::OilPaint { brush_size }
}

// ---------------------------------------------------------------------------
// Reference parity / classic Kuwahara properties
// ---------------------------------------------------------------------------

#[test]
fn oil_paint_matches_the_independent_kuwahara_reference() {
    for (width, height) in [
        (1u32, 1u32),
        (3, 2),
        (6, 5),
        (9, 9),
        (12, 7),
        (1, 9),
        (9, 1),
    ] {
        let input = pattern_surface(width, height, 7);
        let before = input.clone();
        for brush_size in 0..=10u32 {
            assert_eq!(
                oil_paint(&input, brush_size),
                reference_oil_paint(&input, brush_size),
                "{width}x{height} brush_size {brush_size}"
            );
        }
        assert_eq!(input, before, "oil paint must not mutate its input");
    }

    // Larger/oversized brush sizes clamp to 8 in both implementations.
    let input = pattern_surface(13, 9, 3);
    for brush_size in [9u32, 20, u32::MAX] {
        assert_eq!(
            oil_paint(&input, brush_size),
            reference_oil_paint(&input, brush_size)
        );
    }
}

#[test]
fn oil_paint_flat_images_are_byte_exact() {
    for color in [
        Rgba8::BLACK,
        Rgba8::WHITE,
        Rgba8::opaque(51, 96, 200),
        Rgba8::new(12, 34, 56, 128),
        Rgba8::new(7, 8, 9, 0),
    ] {
        let input = Surface::new(7, 5, color);
        for brush_size in [1u32, 2, 3, 8] {
            let out = oil_paint(&input, brush_size);
            assert_eq!(out, input, "flat {color:?} brush {brush_size}");
        }
    }
}

#[test]
fn oil_paint_impulse_reference_value() {
    // 9x9 black, white impulse at the centre, r = 2: every quadrant includes the
    // impulse exactly once in 9 pixels, so all variances tie and TL wins; the
    // RGB mean is 255/9 = 28.33 -> 28.
    let mut input = Surface::new(9, 9, Rgba8::BLACK);
    input.set(Point::new(4, 4), Rgba8::WHITE);
    let out = oil_paint(&input, 2);
    assert_eq!(out.get(Point::new(4, 4)), Some(Rgba8::opaque(28, 28, 28)));
    // The reference implementation agrees for the whole surface.
    assert_eq!(out, reference_oil_paint(&input, 2));
    // Alpha stays byte-identically opaque.
    assert!(out.pixels().iter().all(|pixel| pixel.a == 255));
}

#[test]
fn oil_paint_single_row_prefers_the_top_left_quadrant() {
    // 1x9 horizontal ramp 0,10,...,80; r=2 at x=4: TL samples 20,30,40 (mean 30)
    // and TR 40,50,60 (mean 50) with equal variance -> TL wins deterministically.
    let mut input = Surface::transparent(9, 1);
    for x in 0..9 {
        let value = (x * 10) as u8;
        input.set(Point::new(x, 0), Rgba8::opaque(value, value, value));
    }
    let out = oil_paint(&input, 2);
    assert_eq!(out.get(Point::new(4, 0)), Some(Rgba8::opaque(30, 30, 30)));
    assert_eq!(out, reference_oil_paint(&input, 2));

    // On a single row the filter is deterministic and does not crash for r=8.
    assert_eq!(
        out.get(Point::new(8, 0)),
        oil_paint(&input, 8).get(Point::new(8, 0))
    );
}

#[test]
fn oil_paint_reduces_isolated_outliers() {
    // A single dark outlier on a flat grey field is smoothed toward the flat
    // value (the outlier's quadrants still average it with 8 neighbours).
    let flat = Rgba8::opaque(120, 120, 120);
    let mut input = Surface::new(11, 11, flat);
    input.set(Point::new(5, 5), Rgba8::BLACK);
    let out = oil_paint(&input, 2);
    let center = out.get(Point::new(5, 5)).unwrap();
    assert!(
        center.r > 80,
        "oil paint should pull the outlier toward the flat field, got {center:?}"
    );
    assert!(
        center.r < flat.r,
        "the outlier still darkens its result slightly, got {center:?}"
    );
}

// ---------------------------------------------------------------------------
// Clamps / alpha / metadata
// ---------------------------------------------------------------------------

#[test]
fn oil_paint_sanitizes_brush_size_and_is_never_an_identity() {
    assert_eq!(OIL_PAINT_MIN_BRUSH_SIZE, 1);
    assert_eq!(OIL_PAINT_MAX_BRUSH_SIZE, 8);
    assert_eq!(OIL_PAINT_DEFAULT_BRUSH_SIZE, 3);
    assert_eq!(OIL_PAINT_VARIANCE_EPSILON, 1e-5);
    for (brush_size, expected) in [(0u32, 1u32), (1, 1), (3, 3), (8, 8), (9, 8), (u32::MAX, 8)] {
        assert_eq!(sanitize_oil_brush_size(brush_size), expected);
    }
    // brush size 0 behaves exactly like 1; sizes above 8 like 8.
    let input = pattern_surface(8, 6, 4);
    assert_eq!(oil_paint(&input, 0), oil_paint(&input, 1));
    assert_eq!(oil_paint(&input, 9), oil_paint(&input, 8));
    // is_identity is always false for Oil Paint (the UI must not auto-skip).
    for brush_size in [0u32, 1, 3, 8, 100] {
        assert!(!oil(brush_size).is_identity());
        assert!(!oil(brush_size).sanitized().is_identity());
    }
}

#[test]
fn oil_paint_preserves_alpha_and_metadata_is_stable() {
    let input = pattern_surface(9, 7, 12);
    for brush_size in [1u32, 3, 5, 8] {
        let out = oil_paint(&input, brush_size);
        assert_eq!(out.size(), input.size());
        for (source, result) in input.pixels().iter().zip(out.pixels()) {
            assert_eq!(source.a, result.a, "alpha must be byte-identical");
        }
    }

    let spec = oil(3);
    assert_eq!(spec.label(), "Oil Paint");
    assert_eq!(spec.mode_id(), 15);
    assert_eq!(
        EffectSpec::from_mode_id(15),
        Some(oil(OIL_PAINT_DEFAULT_BRUSH_SIZE))
    );
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert_eq!(EffectSpec::ALL.len(), EffectSpec::COUNT);
    assert!(EffectSpec::ALL.contains(&oil(3)));
    assert_eq!(EffectSpec::default().label(), "Brightness/Contrast");
    assert_eq!(
        serde_json::to_string(&spec).unwrap(),
        "{\"oil_paint\":{\"brush_size\":3}}"
    );
    assert_eq!(
        serde_json::from_str::<EffectSpec>("{\"oil_paint\":{\"brush_size\":3}}").unwrap(),
        spec
    );
    assert_eq!(oil(0).sanitized(), EffectSpec::OilPaint { brush_size: 1 });
    assert_eq!(
        oil(u32::MAX).sanitized(),
        EffectSpec::OilPaint { brush_size: 8 }
    );
}

// ---------------------------------------------------------------------------
// Masking / editor integration
// ---------------------------------------------------------------------------

#[test]
fn oil_paint_respects_the_selection_mask() {
    let base = pattern_surface(10, 8, 3);
    let spec = oil(3);
    let effected = apply_effect(&base, &spec);
    let selection = Selection::rectangle(10, 8, Rect::new(2, 1, 6, 5));
    let out = apply_masked(&base, &effected, Some(&selection));
    for y in 0..8 {
        for x in 0..10 {
            let point = Point::new(x, y);
            let inside = (2..8).contains(&x) && (1..6).contains(&y);
            assert_eq!(
                out.get(point),
                if inside {
                    effected.get(point)
                } else {
                    base.get(point)
                },
                "masked oil paint at {point:?}"
            );
        }
    }
    // Empty selection leaves the input untouched.
    assert_eq!(
        apply_masked(&base, &effected, Some(&Selection::empty(10, 8))),
        base
    );
}

#[test]
fn oil_paint_on_a_document_layer_is_undoable() {
    let mut doc = Document::new(8, 6);
    doc.active_layer_mut().surface = pattern_surface(8, 6, 9);
    doc.add_layer("overlay");
    doc.active_layer_mut().surface.fill(Rgba8::BLUE);
    doc.set_active_index(0);
    let mut history = History::new(4);
    let before = doc.snapshot();
    history.record(before.clone());

    let effected = apply_effect(&doc.active_layer().surface, &oil(3));
    doc.active_layer_mut().surface = effected;
    assert_ne!(doc.snapshot().layers, before.layers);
    assert_eq!(doc.layers()[1].surface, Surface::new(8, 6, Rgba8::BLUE));

    let previous = history.undo(&doc).expect("undo oil paint");
    doc.restore(previous);
    assert_eq!(doc.snapshot().layers, before.layers);
}
