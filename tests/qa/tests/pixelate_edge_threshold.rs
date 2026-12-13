//! Cross-crate tests: neighborhood RGB effects — Pixelate, EdgeDetect and
//! Threshold.
//!
//! Each effect is checked against an independent re-implementation of the
//! documented formula (block average, Sobel on the Rec.601 luma plane, luma
//! threshold) plus edge-repeat/edge-block/boundary invariants and the
//! apply/undo/UI-no-op paths. The GPU parity for the same specs lives in
//! `effects_gpu.rs`.

use vpaint_core::{
    Document, EffectSpec, History, LUMA_BLUE, LUMA_GREEN, LUMA_RED, Point, Rect, Rgba8, Selection,
    Surface, apply_effect, apply_effect_pixel, apply_masked, edge_detect, luma, pixelate,
    sanitize_edge_strength, sanitize_pixelate_size, sanitize_threshold_level, threshold_luma,
};

fn unorm(value: f32) -> u8 {
    if value.is_finite() {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        0
    }
}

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

// ---------------------------------------------------------------------------
// Independent references
// ---------------------------------------------------------------------------

/// Independent block-average pixelation: blocks aligned to the origin, edge
/// blocks divided by the actual pixel count, alpha copied from the source pixel.
fn reference_pixelate(input: &Surface, size: u32) -> Surface {
    let size = if size <= 1 { 1 } else { size.clamp(2, 64) } as usize;
    let mut out = input.clone();
    if size <= 1 || input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    for block_y in (0..height).step_by(size) {
        for block_x in (0..width).step_by(size) {
            let rows = size.min(height - block_y);
            let columns = size.min(width - block_x);
            let mut sum = [0.0f32; 3];
            for y in block_y..block_y + rows {
                for x in block_x..block_x + columns {
                    let [r, g, b, _] = input.pixels()[y * width + x].to_f32();
                    sum[0] += r;
                    sum[1] += g;
                    sum[2] += b;
                }
            }
            let count = (rows * columns) as f32;
            for y in block_y..block_y + rows {
                for x in block_x..block_x + columns {
                    let alpha = input.pixels()[y * width + x].a;
                    out.pixels_mut()[y * width + x] = Rgba8::new(
                        unorm(sum[0] / count),
                        unorm(sum[1] / count),
                        unorm(sum[2] / count),
                        alpha,
                    );
                }
            }
        }
    }
    out
}

/// Independent Sobel edge detector on the Rec.601 luma plane with edge-repeat.
fn reference_edge_detect(input: &Surface, strength: f32) -> Surface {
    let strength = if strength.is_nan() {
        1.0
    } else {
        strength.clamp(0.0, 4.0)
    };
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    let plane: Vec<f32> = input
        .pixels()
        .iter()
        .map(|pixel| {
            let [r, g, b, _] = pixel.to_f32();
            LUMA_RED * r + LUMA_GREEN * g + LUMA_BLUE * b
        })
        .collect();
    let sample = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width as i64 - 1) as usize;
        let y = y.clamp(0, height as i64 - 1) as usize;
        plane[y * width + x]
    };
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let gx = -sample(x - 1, y - 1) + sample(x + 1, y - 1) - 2.0 * sample(x - 1, y)
                + 2.0 * sample(x + 1, y)
                - sample(x - 1, y + 1)
                + sample(x + 1, y + 1);
            let gy = -sample(x - 1, y - 1) - 2.0 * sample(x, y - 1) - sample(x + 1, y - 1)
                + sample(x - 1, y + 1)
                + 2.0 * sample(x, y + 1)
                + sample(x + 1, y + 1);
            let magnitude = ((gx * gx + gy * gy).sqrt() / 4.0).clamp(0.0, 1.0);
            let value = unorm((magnitude * strength).clamp(0.0, 1.0));
            let index = y as usize * width + x as usize;
            out.pixels_mut()[index] = Rgba8::new(value, value, value, input.pixels()[index].a);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Pixelate
// ---------------------------------------------------------------------------

#[test]
fn pixelate_matches_the_independent_block_average_reference() {
    for (width, height) in [(5u32, 3u32), (6, 4), (7, 5), (1, 1)] {
        let input = pattern_surface(width, height, 7);
        let before = input.clone();
        for size in [0u32, 1, 2, 3, 4, 8, 64] {
            assert_eq!(
                pixelate(&input, size),
                reference_pixelate(&input, size),
                "{width}x{height} pixelate size {size}"
            );
        }
        assert_eq!(input, before, "pixelate must not mutate its input");
    }
}

#[test]
fn pixelate_identity_sizes_are_exact_clones() {
    let input = pattern_surface(6, 4, 3);
    for size in [0u32, 1] {
        assert_eq!(
            pixelate(&input, size),
            input,
            "size {size} must be identity"
        );
    }
    // Legacy alias sizes are canonicalized the same way.
    assert_eq!(sanitize_pixelate_size(0), 1);
    assert_eq!(sanitize_pixelate_size(1), 1);
    assert_eq!(sanitize_pixelate_size(2), 2);
    assert_eq!(sanitize_pixelate_size(64), 64);
    assert_eq!(sanitize_pixelate_size(1000), 64);
}

#[test]
fn pixelate_edge_blocks_use_the_actual_pixel_count() {
    // 5x3 with a block size of 2: the right column (x=4) and bottom row (y=2)
    // form 1-pixel-wide edge blocks that must average only the pixels present.
    let mut input = Surface::transparent(5, 3);
    for y in 0..3 {
        for x in 0..5 {
            input.set(
                Point::new(x, y),
                Rgba8::opaque(x as u8 * 10, y as u8 * 10, 0),
            );
        }
    }
    let out = pixelate(&input, 2);

    // Interior 2x2 block at (0,0)..(1,1): average of the four pixels.
    let expected_r = unorm((0.0 + 10.0 / 255.0 + 0.0 + 10.0 / 255.0) / 4.0);
    assert_eq!(out.get(Point::new(0, 0)).unwrap().r, expected_r);
    // Right edge block at x=4 (single column, rows 0..1): average of two pixels.
    let edge_r = unorm((40.0 / 255.0 + 40.0 / 255.0) / 2.0);
    assert_eq!(out.get(Point::new(4, 0)).unwrap().r, edge_r);
    // Corner block (4,2) is a single pixel: unchanged average of one.
    assert_eq!(out.get(Point::new(4, 2)).unwrap().r, unorm(40.0 / 255.0));
}

#[test]
fn pixelate_blocks_are_aligned_to_the_origin_and_keep_alpha() {
    let mut input = Surface::transparent(4, 2);
    for y in 0..2 {
        for x in 0..4 {
            input.set(
                Point::new(x, y),
                Rgba8::new((x as u8) * 60, 20, 40, 77 + (x as u8) * 3),
            );
        }
    }
    let out = pixelate(&input, 2);
    // Both pixels in a block share the block average (alpha stays per-pixel).
    let rgb = |point| {
        let pixel = out.get(point).unwrap();
        (pixel.r, pixel.g, pixel.b)
    };
    assert_eq!(rgb(Point::new(0, 0)), rgb(Point::new(1, 1)));
    assert_eq!(rgb(Point::new(2, 0)), rgb(Point::new(3, 1)));
    assert_ne!(rgb(Point::new(0, 0)), rgb(Point::new(2, 0)));

    // Alpha is copied byte-identically from each source pixel (not averaged).
    for (source, result) in input.pixels().iter().zip(out.pixels()) {
        assert_eq!(
            source.a, result.a,
            "pixelate must keep alpha byte-identically"
        );
    }
}

#[test]
fn pixelate_block_larger_than_the_image_averages_everything() {
    let input = pattern_surface(5, 3, 11);
    let out = pixelate(&input, 64);
    let first = out.get(Point::new(0, 0)).unwrap();
    for pixel in out.pixels() {
        assert_eq!((pixel.r, pixel.g, pixel.b), (first.r, first.g, first.b));
    }
    for (source, result) in input.pixels().iter().zip(out.pixels()) {
        assert_eq!(source.a, result.a);
    }
}

#[test]
fn pixelate_dispatches_through_apply_effect() {
    let input = pattern_surface(6, 4, 2);
    assert_eq!(
        apply_effect(&input, &EffectSpec::Pixelate { size: 3 }),
        pixelate(&input, 3)
    );
    // Pixelate is not pointwise: the single-pixel helper leaves pixels alone.
    let source = input.get(Point::new(2, 2)).unwrap();
    assert_eq!(
        apply_effect_pixel(source, &EffectSpec::Pixelate { size: 4 }),
        source
    );
}

// ---------------------------------------------------------------------------
// EdgeDetect
// ---------------------------------------------------------------------------

#[test]
fn edge_detect_matches_the_independent_sobel_reference() {
    for (width, height) in [(5u32, 3u32), (6, 4), (7, 5), (1, 1), (1, 9)] {
        let input = pattern_surface(width, height, 13);
        let before = input.clone();
        for strength in [0.0f32, 0.5, 1.0, 2.0, 4.0, -2.0, 9.0, f32::NAN] {
            assert_eq!(
                edge_detect(&input, strength),
                reference_edge_detect(&input, strength),
                "{width}x{height} edge strength {strength}"
            );
        }
        assert_eq!(input, before, "edge_detect must not mutate its input");
    }
}

#[test]
fn edge_detect_sanitizes_strength() {
    for (strength, expected) in [
        (f32::NAN, 1.0f32),
        (-1.0, 0.0),
        (0.5, 0.5),
        (4.0, 4.0),
        (5.0, 4.0),
        (f32::INFINITY, 4.0),
        (f32::NEG_INFINITY, 0.0),
    ] {
        assert_eq!(sanitize_edge_strength(strength), expected);
    }
}

#[test]
fn edge_detect_of_a_uniform_image_is_black() {
    // Edge repeat means a constant image has zero gradient everywhere.
    for alpha in [0u8, 1, 128, 255] {
        let input = Surface::new(6, 4, Rgba8::new(90, 140, 210, alpha));
        for strength in [0.0f32, 1.0, 4.0] {
            let out = edge_detect(&input, strength);
            for (source, result) in input.pixels().iter().zip(out.pixels()) {
                assert_eq!(
                    (result.r, result.g, result.b),
                    (0, 0, 0),
                    "uniform image must stay black (strength {strength})"
                );
                assert_eq!(source.a, result.a);
            }
        }
    }
}

#[test]
fn edge_detect_vertical_step_is_symmetric_and_silent_far_away() {
    // 6x3: white columns 0..2, black columns 3..5.
    let mut input = Surface::new(6, 3, Rgba8::BLACK);
    for y in 0..3 {
        for x in 0..3 {
            input.set(Point::new(x, y), Rgba8::WHITE);
        }
    }
    let out = edge_detect(&input, 1.0);

    // The step is at columns 2 and 3; those are the only non-black columns.
    for x in [0, 1, 4, 5] {
        assert_eq!(
            out.get(Point::new(x, 1)).unwrap(),
            Rgba8::new(0, 0, 0, 255),
            "column {x} must stay black"
        );
    }
    for x in [2, 3] {
        assert!(
            out.get(Point::new(x, 1)).unwrap().r > 0,
            "column {x} must detect the step"
        );
    }
    // All rows are identical (vertical symmetry of the vertical edge).
    for y in 1..3 {
        for x in 0..6 {
            assert_eq!(
                out.get(Point::new(x, y)),
                out.get(Point::new(x, 0)),
                "vertical step must be row-symmetric at ({x},{y})"
            );
        }
    }
}

#[test]
fn edge_detect_strength_zero_is_black_and_strength_scales() {
    let input = pattern_surface(6, 4, 21);
    let black = edge_detect(&input, 0.0);
    for pixel in black.pixels() {
        assert_eq!((pixel.r, pixel.g, pixel.b), (0, 0, 0));
    }
    for (source, result) in input.pixels().iter().zip(black.pixels()) {
        assert_eq!(source.a, result.a);
    }

    // Doubling the strength doubles the (pre-clamp) magnitude; values that do
    // not clamp grow accordingly.
    let one = edge_detect(&input, 1.0);
    let two = edge_detect(&input, 2.0);
    let mut scaled_somewhere = false;
    for (a, b) in one.pixels().iter().zip(two.pixels()) {
        assert!(b.r >= a.r, "strength must not reduce the magnitude");
        if b.r > a.r {
            scaled_somewhere = true;
        }
        assert_eq!(a.a, b.a);
    }
    assert!(
        scaled_somewhere,
        "strength 2 must exceed strength 1 somewhere"
    );
}

#[test]
fn edge_detect_dispatches_through_apply_effect() {
    let input = pattern_surface(5, 4, 4);
    assert_eq!(
        apply_effect(&input, &EffectSpec::EdgeDetect { strength: 2.0 }),
        edge_detect(&input, 2.0)
    );
    let source = input.get(Point::new(1, 2)).unwrap();
    assert_eq!(
        apply_effect_pixel(source, &EffectSpec::EdgeDetect { strength: 1.0 }),
        source,
        "EdgeDetect is not pointwise"
    );
}

// ---------------------------------------------------------------------------
// Threshold
// ---------------------------------------------------------------------------

#[test]
fn threshold_matches_the_luma_rule_and_keeps_alpha() {
    let input = pattern_surface(6, 4, 33);
    let before = input.clone();
    for level in [-1.0f32, 0.0, 0.25, 0.5, 0.75, 1.0, 2.0, f32::NAN] {
        let sanitized = sanitize_threshold_level(level);
        let out = apply_effect(&input, &EffectSpec::Threshold { level });
        for (source, result) in input.pixels().iter().zip(out.pixels()) {
            let expected = if luma(*source) >= sanitized { 255 } else { 0 };
            assert_eq!(
                (result.r, result.g, result.b),
                (expected, expected, expected),
                "threshold level {level} for pixel {source:?}"
            );
            assert_eq!(result.a, source.a, "threshold must keep alpha");
        }
    }
    assert_eq!(input, before, "threshold must not mutate its input");
}

#[test]
fn threshold_sanitizes_level_and_luma() {
    for (level, expected) in [
        (f32::NAN, 0.5f32),
        (-1.0, 0.0),
        (0.0, 0.0),
        (0.25, 0.25),
        (1.0, 1.0),
        (2.0, 1.0),
        (f32::INFINITY, 1.0),
    ] {
        assert_eq!(sanitize_threshold_level(level), expected);
    }
    // Helper: >= level -> 1, NaN luma -> 0, out-of-range luma clamps.
    assert_eq!(threshold_luma(0.5, 0.5), 1.0);
    assert_eq!(threshold_luma(0.499, 0.5), 0.0);
    assert_eq!(threshold_luma(f32::NAN, 0.5), 0.0);
    assert_eq!(threshold_luma(2.0, 1.0), 1.0);
}

#[test]
fn threshold_boundaries_are_exact() {
    // Level 0 turns everything white; level 1 only keeps pure white.
    let mut input = Surface::new(3, 1, Rgba8::BLACK);
    input.set(Point::new(1, 0), Rgba8::opaque(128, 128, 128));
    input.set(Point::new(2, 0), Rgba8::WHITE);

    let all_white = apply_effect(&input, &EffectSpec::Threshold { level: 0.0 });
    assert!(all_white.pixels().iter().all(|pixel| pixel.r == 255));

    let only_white = apply_effect(&input, &EffectSpec::Threshold { level: 1.0 });
    assert_eq!(only_white.get(Point::new(0, 0)).unwrap().r, 0);
    assert_eq!(only_white.get(Point::new(1, 0)).unwrap().r, 0);
    assert_eq!(only_white.get(Point::new(2, 0)).unwrap().r, 255);

    // Equality is inclusive: grey 128 has luma 128/255, so the same level is
    // white, while the next representable level is black.
    let grey = Rgba8::opaque(128, 128, 128);
    let exact_level = luma(grey);
    assert_eq!(
        apply_effect(
            &Surface::new(1, 1, grey),
            &EffectSpec::Threshold { level: exact_level }
        )
        .get(Point::new(0, 0))
        .unwrap()
        .r,
        255,
        "luma >= level is inclusive"
    );
    assert_eq!(
        apply_effect(
            &Surface::new(1, 1, grey),
            &EffectSpec::Threshold {
                level: f32::from_bits(exact_level.to_bits() + 1)
            }
        )
        .get(Point::new(0, 0))
        .unwrap()
        .r,
        0,
        "one ULP above the luma must be black"
    );

    // Pure red (luma 0.299) splits exactly at 0.299.
    let red = Surface::new(1, 1, Rgba8::RED);
    assert_eq!(
        apply_effect(&red, &EffectSpec::Threshold { level: 0.299 })
            .get(Point::new(0, 0))
            .unwrap()
            .r,
        255
    );
    assert_eq!(
        apply_effect(&red, &EffectSpec::Threshold { level: 0.3 })
            .get(Point::new(0, 0))
            .unwrap()
            .r,
        0
    );
}

// ---------------------------------------------------------------------------
// Masking / editor integration / UI no-op semantics
// ---------------------------------------------------------------------------

#[test]
fn masked_neighborhood_effects_blend_with_the_selection() {
    let base = pattern_surface(12, 10, 5);
    let selection = Selection::ellipse(12, 10, Rect::new(1, 1, 10, 8));
    for spec in [
        EffectSpec::Pixelate { size: 3 },
        EffectSpec::EdgeDetect { strength: 1.0 },
        EffectSpec::Threshold { level: 0.5 },
    ] {
        let effected = apply_effect(&base, &spec);
        let out = apply_masked(&base, &effected, Some(&selection));
        // Corners are outside the ellipse and stay original.
        assert_eq!(
            out.get(Point::new(0, 0)),
            base.get(Point::new(0, 0)),
            "{spec:?}"
        );
        assert_eq!(
            out.get(Point::new(11, 9)),
            base.get(Point::new(11, 9)),
            "{spec:?}"
        );
        // Partial-coverage edge pixels are a mix.
        assert!(
            out.pixels()
                .iter()
                .zip(base.pixels())
                .zip(effected.pixels())
                .any(|((result, original), changed)| result != original && result != changed),
            "{spec:?}: feathered edge must blend original and effected pixels"
        );
        // Alpha is preserved (the effects keep it, so the mask lerp keeps it).
        for (source, result) in base.pixels().iter().zip(out.pixels()) {
            assert_eq!(source.a, result.a, "{spec:?} alpha");
        }
    }
}

#[test]
fn ui_identity_skip_rule_for_neighborhood_effects() {
    // The UI skips `spec.sanitized().is_identity()` edits. Only Pixelate <= 1 is
    // an identity; EdgeDetect/Threshold always rewrite the image.
    let input = pattern_surface(5, 4, 9);
    for size in [0u32, 1] {
        let spec = EffectSpec::Pixelate { size };
        assert!(spec.sanitized().is_identity());
        assert_eq!(
            apply_effect(&input, &spec),
            input,
            "identity pixelate must be a byte-exact no-op"
        );
    }
    for spec in [
        EffectSpec::Pixelate { size: 2 },
        EffectSpec::EdgeDetect { strength: 0.0 },
        EffectSpec::Threshold { level: 0.0 },
    ] {
        assert!(
            !spec.sanitized().is_identity(),
            "{spec:?} is never an identity"
        );
        assert_ne!(
            apply_effect(&input, &spec),
            input,
            "{spec:?} must change the image"
        );
    }
}

#[test]
fn neighborhood_effect_on_a_layer_is_undoable() {
    let mut doc = Document::new(8, 6);
    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    doc.active_layer_mut()
        .surface
        .fill_rect(Rect::new(2, 2, 4, 2), Rgba8::WHITE);
    let mut history = History::new(4);
    let before = doc.snapshot();
    history.record(before.clone());

    let effected = apply_effect(
        &doc.active_layer().surface,
        &EffectSpec::Threshold { level: 0.5 },
    );
    doc.active_layer_mut().surface = effected;
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)),
        Some(Rgba8::new(0, 0, 0, 255))
    );

    let previous = history.undo(&doc).expect("undo effect");
    doc.restore(previous);
    assert_eq!(doc.snapshot().layers, before.layers);
}
