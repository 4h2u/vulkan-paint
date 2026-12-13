//! Cross-crate tests: Motion Blur and Pencil Sketch.
//!
//! MotionBlur: `d = round(clamp(distance,0,64))`, direction `(cos,sin)` of the
//! angle in degrees, `2d+1` taps at `(round(t·cos), round(t·sin))` with
//! per-axis edge-repeat, RGB mean, alpha byte-identical; identity for `d == 0`.
//!
//! PencilSketch: Sobel on the Rec.601 luma (same kernel as EdgeDetect),
//! `edge = clamp((|grad|/4)·strength, 0, 1)`, output `RGB = 1−edge` (white),
//! alpha byte-identical; never an identity.

use vpaint_core::{
    Document, EffectSpec, History, MOTION_BLUR_DEFAULT_ANGLE, MOTION_BLUR_DEFAULT_DISTANCE,
    MOTION_BLUR_MAX_DISTANCE, PENCIL_SKETCH_DEFAULT_STRENGTH, PENCIL_SKETCH_STRENGTH_MAX, Point,
    Rect, Rgba8, Selection, Surface, apply_effect, apply_masked, motion_blur, pencil_sketch,
    sanitize_motion_blur_angle, sanitize_motion_blur_distance, sanitize_pencil_sketch_strength,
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

fn rgb_at(surface: &Surface, x: i32, y: i32) -> (u8, u8, u8) {
    let pixel = surface.get(Point::new(x, y)).unwrap();
    (pixel.r, pixel.g, pixel.b)
}

// ---------------------------------------------------------------------------
// Independent references
// ---------------------------------------------------------------------------

fn reference_motion_blur(input: &Surface, distance: f32, angle: f32) -> Surface {
    let distance = sanitize_motion_blur_distance(distance);
    let angle = sanitize_motion_blur_angle(angle);
    let mut out = input.clone();
    let taps = distance.round() as i64;
    if taps == 0 || input.is_empty() {
        return out;
    }
    let width = i64::from(input.width());
    let height = i64::from(input.height());
    let (sin, cos) = angle.to_radians().sin_cos();
    let sample = |x: i64, y: i64| -> Rgba8 {
        let x = x.clamp(0, width - 1) as usize;
        let y = y.clamp(0, height - 1) as usize;
        input.pixels()[y * width as usize + x]
    };
    let divisor = (2 * taps + 1) as f32;
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0.0f32; 3];
            for step in -taps..=taps {
                let dx = (step as f32 * cos).round() as i64;
                let dy = (step as f32 * sin).round() as i64;
                let [r, g, b, _] = sample(x + dx, y + dy).to_f32();
                sum[0] += r;
                sum[1] += g;
                sum[2] += b;
            }
            let index = y as usize * width as usize + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] = Rgba8::new(
                unorm(sum[0] / divisor),
                unorm(sum[1] / divisor),
                unorm(sum[2] / divisor),
                alpha,
            );
        }
    }
    out
}

fn luma_of(pixel: Rgba8) -> f32 {
    // Rec.601, independent of the crate's constants.
    0.299 * f32::from(pixel.r) / 255.0
        + 0.587 * f32::from(pixel.g) / 255.0
        + 0.114 * f32::from(pixel.b) / 255.0
}

fn reference_pencil_sketch(input: &Surface, strength: f32) -> Surface {
    let strength = sanitize_pencil_sketch_strength(strength);
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    let plane: Vec<f32> = input.pixels().iter().map(|pixel| luma_of(*pixel)).collect();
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
            let edge = (magnitude * strength).clamp(0.0, 1.0);
            let value = 1.0 - edge;
            let index = y as usize * width + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] = Rgba8::new(unorm(value), unorm(value), unorm(value), alpha);
        }
    }
    out
}

fn motion(distance: f32, angle: f32) -> EffectSpec {
    EffectSpec::MotionBlur { distance, angle }
}

fn pencil(strength: f32) -> EffectSpec {
    EffectSpec::PencilSketch { strength }
}

// ---------------------------------------------------------------------------
// Motion Blur: literal rows
// ---------------------------------------------------------------------------

#[test]
fn motion_blur_literal_impulse_rows() {
    // 7x1 impulse at x=3, distance 2, angle 0: five taps horizontal.
    let mut row = Surface::transparent(7, 1);
    row.set(Point::new(3, 0), Rgba8::WHITE);
    let out = motion_blur(&row, 2.0, 0.0);
    let values: Vec<u8> = (0..7)
        .map(|x| out.get(Point::new(x, 0)).unwrap().r)
        .collect();
    assert_eq!(values, vec![0, 51, 51, 51, 51, 51, 0]);

    // Angle 90: the same taps vertically (1x7 impulse at y=3).
    let mut column = Surface::transparent(1, 7);
    column.set(Point::new(0, 3), Rgba8::WHITE);
    let out = motion_blur(&column, 2.0, 90.0);
    let values: Vec<u8> = (0..7)
        .map(|y| out.get(Point::new(0, y)).unwrap().r)
        .collect();
    assert_eq!(values, vec![0, 51, 51, 51, 51, 51, 0]);

    // 45° on a 5x5 impulse at (2,2): offsets round to (-1,-1),(0,0),(1,1),
    // so (2,2) sees the impulse once (51) and (3,3) sees it twice (102).
    let mut square = Surface::new(5, 5, Rgba8::BLACK);
    square.set(Point::new(2, 2), Rgba8::WHITE);
    let out = motion_blur(&square, 2.0, 45.0);
    assert_eq!(rgb_at(&out, 2, 2), (51, 51, 51));
    assert_eq!(rgb_at(&out, 3, 3), (102, 102, 102));
    assert_eq!(out, reference_motion_blur(&square, 2.0, 45.0));
}

#[test]
fn motion_blur_matches_the_independent_reference() {
    for (width, height) in [(1u32, 1u32), (5, 3), (7, 1), (1, 7), (6, 5), (9, 9)] {
        let input = pattern_surface(width, height, 7);
        let before = input.clone();
        for distance in [
            0.0f32,
            0.4,
            0.5,
            1.0,
            2.0,
            3.7,
            8.0,
            64.0,
            100.0,
            f32::NAN,
            -2.0,
            f32::INFINITY,
        ] {
            for angle in [
                0.0f32,
                30.0,
                45.0,
                90.0,
                135.0,
                180.0,
                -45.0,
                360.0,
                f32::NAN,
                f32::INFINITY,
            ] {
                assert_eq!(
                    motion_blur(&input, distance, angle),
                    reference_motion_blur(&input, distance, angle),
                    "{width}x{height} distance {distance} angle {angle}"
                );
            }
        }
        assert_eq!(input, before, "motion blur must not mutate its input");
    }
}

#[test]
fn motion_blur_rounds_distance_half_away_from_zero_and_clamps() {
    // 0.5, 1.5, 2.5 use round-half-away -> taps 1, 2, 3.
    let mut row = Surface::transparent(7, 1);
    row.set(Point::new(3, 0), Rgba8::WHITE);
    assert_eq!(motion_blur(&row, 0.5, 0.0), motion_blur(&row, 1.0, 0.0));
    assert_eq!(motion_blur(&row, 1.5, 0.0), motion_blur(&row, 2.0, 0.0));
    assert_eq!(motion_blur(&row, 2.5, 0.0), motion_blur(&row, 3.0, 0.0));
    // Above the maximum the distance clamps to 64.
    let input = pattern_surface(6, 5, 3);
    assert_eq!(
        motion_blur(&input, 65.0, 20.0),
        motion_blur(&input, 64.0, 20.0)
    );
    assert_eq!(
        motion_blur(&input, u32::MAX as f32, 20.0),
        motion_blur(&input, 64.0, 20.0)
    );
}

#[test]
fn motion_blur_identity_and_angle_normalization() {
    let input = pattern_surface(7, 5, 9);
    // distance < 0.5 (incl. NaN/negative -> 0) is a byte-exact identity.
    for distance in [0.0f32, 0.49, -1.0, f32::NAN, f32::NEG_INFINITY] {
        assert_eq!(
            motion_blur(&input, distance, 0.0),
            input,
            "distance {distance} must be an identity"
        );
        assert!(motion(distance, 0.0).is_identity());
    }
    // distance >= 0.5 is not an identity (parameter rule), even if a flat image
    // happens to stay unchanged.
    assert!(!motion(0.5, 0.0).is_identity());
    let flat = Surface::new(4, 4, Rgba8::opaque(50, 60, 70));
    assert_eq!(motion_blur(&flat, 8.0, 30.0), flat);
    // Finite angles are periodic (450° == 90°, -270° == 90°); NaN/Inf -> 0.
    for angle in [450.0f32, -270.0] {
        assert_eq!(
            motion_blur(&input, 2.0, angle),
            motion_blur(&input, 2.0, 90.0),
            "angle {angle}"
        );
    }
    for angle in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            motion_blur(&input, 2.0, angle),
            motion_blur(&input, 2.0, 0.0),
            "angle {angle}"
        );
    }
    assert_eq!(sanitize_motion_blur_angle(30.0), 30.0);
    assert_eq!(sanitize_motion_blur_angle(f32::NAN), 0.0);
    assert_eq!(sanitize_motion_blur_distance(f32::NAN), 0.0);
    assert_eq!(sanitize_motion_blur_distance(-1.0), 0.0);
    assert_eq!(sanitize_motion_blur_distance(100.0), 64.0);
}

#[test]
fn motion_blur_metadata_and_alpha() {
    assert_eq!(MOTION_BLUR_MAX_DISTANCE, 64.0);
    assert_eq!(MOTION_BLUR_DEFAULT_DISTANCE, 8.0);
    assert_eq!(MOTION_BLUR_DEFAULT_ANGLE, 0.0);
    assert_eq!(motion(8.0, 0.0).label(), "Motion Blur");
    assert_eq!(motion(8.0, 0.0).mode_id(), 16);
    assert_eq!(EffectSpec::from_mode_id(16), Some(motion(8.0, 0.0)));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert_eq!(EffectSpec::ALL.len(), EffectSpec::COUNT);
    assert_eq!(
        serde_json::to_string(&motion(8.0, 45.0)).unwrap(),
        "{\"motion_blur\":{\"distance\":8.0,\"angle\":45.0}}"
    );

    // Alpha is taken from the centre pixel, byte-identically, for all angles.
    let input = pattern_surface(9, 7, 4);
    for angle in [0.0f32, 45.0, 90.0, 200.0] {
        let out = motion_blur(&input, 3.0, angle);
        for (source, result) in input.pixels().iter().zip(out.pixels()) {
            assert_eq!(source.a, result.a, "alpha must be byte-identical");
        }
    }
}

// ---------------------------------------------------------------------------
// Pencil Sketch
// ---------------------------------------------------------------------------

#[test]
fn pencil_sketch_literal_edge_reference() {
    // 4x2 black/white vertical edge (columns 0-1 black, 2-3 white).
    let mut edge = Surface::new(4, 2, Rgba8::BLACK);
    for y in 0..2 {
        edge.set(Point::new(2, y), Rgba8::WHITE);
        edge.set(Point::new(3, y), Rgba8::WHITE);
    }
    let sketch = pencil_sketch(&edge, 1.0);
    // Flat sides are white, the edge columns are black.
    assert_eq!(rgb_at(&sketch, 0, 0), (255, 255, 255));
    assert_eq!(rgb_at(&sketch, 3, 0), (255, 255, 255));
    assert_eq!(rgb_at(&sketch, 1, 0), (0, 0, 0));
    assert_eq!(rgb_at(&sketch, 2, 0), (0, 0, 0));

    // strength 0.5 halves the edge -> 128; strength 0 is all white.
    let half = pencil_sketch(&edge, 0.5);
    assert_eq!(rgb_at(&half, 1, 0), (128, 128, 128));
    let white = pencil_sketch(&edge, 0.0);
    assert!(white.pixels().iter().all(|pixel| *pixel == Rgba8::WHITE));
    // Reference implementation agrees.
    assert_eq!(sketch, reference_pencil_sketch(&edge, 1.0));
    assert_eq!(half, reference_pencil_sketch(&edge, 0.5));
}

#[test]
fn pencil_sketch_matches_the_independent_reference() {
    for (width, height) in [(1u32, 1u32), (3, 2), (4, 2), (6, 5), (9, 9), (1, 7)] {
        let input = pattern_surface(width, height, 5);
        let before = input.clone();
        for strength in [
            0.0f32,
            0.25,
            0.5,
            1.0,
            2.0,
            4.0,
            5.0,
            100.0,
            -1.0,
            f32::NAN,
            f32::INFINITY,
        ] {
            assert_eq!(
                pencil_sketch(&input, strength),
                reference_pencil_sketch(&input, strength),
                "{width}x{height} strength {strength}"
            );
        }
        assert_eq!(input, before, "pencil sketch must not mutate its input");
    }
}

#[test]
fn pencil_sketch_flat_images_are_white() {
    for color in [
        Rgba8::BLACK,
        Rgba8::WHITE,
        Rgba8::opaque(51, 96, 200),
        Rgba8::new(12, 34, 56, 128),
        Rgba8::new(7, 8, 9, 0),
    ] {
        let input = Surface::new(6, 4, color);
        for strength in [0.0f32, 0.5, 1.0, 4.0] {
            let out = pencil_sketch(&input, strength);
            for (source, result) in input.pixels().iter().zip(out.pixels()) {
                assert_eq!(
                    (result.r, result.g, result.b),
                    (255, 255, 255),
                    "flat {color:?} strength {strength}"
                );
                assert_eq!(result.a, source.a, "alpha must be byte-identical");
            }
        }
    }
}

#[test]
fn pencil_sketch_metadata_clamps_and_never_identity() {
    assert_eq!(PENCIL_SKETCH_STRENGTH_MAX, 4.0);
    assert_eq!(PENCIL_SKETCH_DEFAULT_STRENGTH, 1.0);
    assert_eq!(sanitize_pencil_sketch_strength(f32::NAN), 1.0);
    assert_eq!(sanitize_pencil_sketch_strength(-1.0), 0.0);
    assert_eq!(sanitize_pencil_sketch_strength(100.0), 4.0);
    assert_eq!(pencil(1.5).label(), "Pencil Sketch");
    assert_eq!(pencil(1.5).mode_id(), 17);
    assert_eq!(EffectSpec::from_mode_id(17), Some(pencil(1.0)));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert_eq!(
        serde_json::to_string(&pencil(1.5)).unwrap(),
        "{\"pencil_sketch\":{\"strength\":1.5}}"
    );
    for strength in [0.0f32, 0.5, 1.0, 4.0, f32::NAN] {
        assert!(!pencil(strength).is_identity(), "strength {strength}");
    }
    assert_eq!(
        pencil(0.0).sanitized(),
        EffectSpec::PencilSketch { strength: 0.0 }
    );
    assert_eq!(
        pencil(100.0).sanitized(),
        EffectSpec::PencilSketch { strength: 4.0 }
    );
}

// ---------------------------------------------------------------------------
// Application / masking / editor integration
// ---------------------------------------------------------------------------

#[test]
fn new_effects_dispatch_through_apply_effect() {
    let input = pattern_surface(7, 5, 2);
    assert_eq!(
        apply_effect(&input, &motion(3.0, 30.0)),
        motion_blur(&input, 3.0, 30.0)
    );
    assert_eq!(
        apply_effect(&input, &pencil(1.5)),
        pencil_sketch(&input, 1.5)
    );
}

#[test]
fn new_effects_respect_the_selection_mask() {
    let base = pattern_surface(10, 8, 6);
    let selection = Selection::rectangle(10, 8, Rect::new(2, 1, 5, 4));
    for spec in [motion(3.0, 20.0), pencil(1.5)] {
        let effected = apply_effect(&base, &spec);
        let masked = apply_masked(&base, &effected, Some(&selection));
        for y in 0..8 {
            for x in 0..10 {
                let point = Point::new(x, y);
                let inside = (2..7).contains(&x) && (1..5).contains(&y);
                assert_eq!(
                    masked.get(point),
                    if inside {
                        effected.get(point)
                    } else {
                        base.get(point)
                    },
                    "{spec:?} masked at {point:?}"
                );
            }
        }
        // Empty selection is a no-op.
        assert_eq!(
            apply_masked(&base, &effected, Some(&Selection::empty(10, 8))),
            base
        );
    }
}

#[test]
fn new_effects_on_a_document_layer_are_undoable() {
    for spec in [motion(4.0, 10.0), pencil(2.0)] {
        let mut doc = Document::new(8, 6);
        doc.active_layer_mut().surface = pattern_surface(8, 6, 3);
        doc.add_layer("overlay");
        doc.active_layer_mut().surface.fill(Rgba8::BLUE);
        doc.set_active_index(0);
        let mut history = History::new(4);
        let before = doc.snapshot();
        history.record(before.clone());

        let effected = apply_effect(&doc.active_layer().surface, &spec);
        doc.active_layer_mut().surface = effected;
        assert_ne!(doc.snapshot().layers, before.layers, "{spec:?}");
        assert_eq!(doc.layers()[1].surface, Surface::new(8, 6, Rgba8::BLUE));

        let restored = history.undo(&doc).expect("undo effect");
        doc.restore(restored);
        assert_eq!(doc.snapshot().layers, before.layers);
    }
}
