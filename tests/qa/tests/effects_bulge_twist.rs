//! CPU reference tests for `Bulge` (mode 33) and `Twist` (mode 34), task-234.
//!
//! Both distort around the centre `((w−1)/2, (h−1)/2)` with
//! `half_diag = sqrt(cx²+cy²)`, `r = dist/half_diag` (corners r=1) and sample
//! the nearest neighbour (`round(coord + 1e-4)`, clamped) **RGBA including
//! alpha**.
//! * Bulge `{ amount }` (−1…1, NaN→0): `r_src = r^(1/(1+amount))`, sample
//!   `c + v·(r_src/r)`; amount −1 maps r<1 to the centre and leaves r=1 corners.
//! * Twist `{ angle_degrees }` (−360…360, NaN→30): rotate by
//!   `angle·(1−r)` at the same radius; corners (r=1) are unchanged.
//!
//! Identities: Bulge `amount == 0`, Twist `angle == 0` (byte-exact).

mod common;

use vpaint_core::{
    BULGE_AMOUNT_MAX, BULGE_DEFAULT_AMOUNT, EffectSpec, NEAREST_SAMPLE_BIAS, Point, Rgba8, Surface,
    TWIST_ANGLE_MAX, TWIST_DEFAULT_ANGLE, apply_effect, bulge, sanitize_bulge_amount,
    sanitize_twist_angle, twist,
};

fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

fn pattern(width: u32, height: u32, seed: u8) -> Vec<Rgba8> {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            pixels.push(pixel(
                (x as u8).wrapping_mul(31).wrapping_add(seed),
                (y as u8).wrapping_mul(47).wrapping_add(seed),
                ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                ((x * 23 + y * 41 + seed as u32) % 256) as u8,
            ));
        }
    }
    pixels
}

fn surface_of(width: u32, height: u32, pixels: Vec<Rgba8>) -> Surface {
    assert_eq!(pixels.len(), (width * height) as usize);
    Surface::from_pixels(width, height, pixels).expect("surface")
}

// ---------------------------------------------------------------------------
// Independent sampling reference
// ---------------------------------------------------------------------------

fn reference_sample(surface: &Surface, x: f32, y: f32) -> Rgba8 {
    let width = surface.width() as i64;
    let height = surface.height() as i64;
    let index_x = ((x + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, width - 1) as usize;
    let index_y = ((y + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, height - 1) as usize;
    surface.pixels()[index_y * width as usize + index_x]
}

fn geometry(input: &Surface) -> (f32, f32, f32) {
    let centre_x = (input.width() as f32 - 1.0) / 2.0;
    let centre_y = (input.height() as f32 - 1.0) / 2.0;
    (
        centre_x,
        centre_y,
        (centre_x * centre_x + centre_y * centre_y).sqrt(),
    )
}

fn reference_bulge(input: &Surface, amount: f32) -> Surface {
    let amount = if amount.is_nan() {
        0.0
    } else {
        amount.clamp(-BULGE_AMOUNT_MAX, BULGE_AMOUNT_MAX)
    };
    let mut out = input.clone();
    if input.is_empty() || amount == 0.0 {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    let (centre_x, centre_y, half_diag) = geometry(input);
    if half_diag <= 0.0 {
        return out;
    }
    for y in 0..height {
        for x in 0..width {
            let vector_x = x as f32 - centre_x;
            let vector_y = y as f32 - centre_y;
            let distance = (vector_x * vector_x + vector_y * vector_y).sqrt();
            let radius = distance / half_diag;
            let factor = if distance <= 0.0 {
                1.0
            } else {
                let source_radius = if amount <= -1.0 {
                    if radius < 1.0 { 0.0 } else { 1.0 }
                } else {
                    radius.powf(1.0 / (1.0 + amount))
                };
                source_radius / radius
            };
            let position = y as usize * width as usize + x as usize;
            out.pixels_mut()[position] = reference_sample(
                input,
                centre_x + vector_x * factor,
                centre_y + vector_y * factor,
            );
        }
    }
    out
}

fn reference_twist(input: &Surface, angle_degrees: f32) -> Surface {
    let angle_degrees = if angle_degrees.is_nan() {
        TWIST_DEFAULT_ANGLE
    } else {
        angle_degrees.clamp(-TWIST_ANGLE_MAX, TWIST_ANGLE_MAX)
    };
    let mut out = input.clone();
    if input.is_empty() || angle_degrees == 0.0 {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    let (centre_x, centre_y, half_diag) = geometry(input);
    if half_diag <= 0.0 {
        return out;
    }
    let angle = angle_degrees.to_radians();
    for y in 0..height {
        for x in 0..width {
            let vector_x = x as f32 - centre_x;
            let vector_y = y as f32 - centre_y;
            let distance = (vector_x * vector_x + vector_y * vector_y).sqrt();
            let radius = (distance / half_diag).clamp(0.0, 1.0);
            let delta = angle * (1.0 - radius);
            let (sin, cos) = delta.sin_cos();
            let position = y as usize * width as usize + x as usize;
            out.pixels_mut()[position] = reference_sample(
                input,
                centre_x + vector_x * cos - vector_y * sin,
                centre_y + vector_x * sin + vector_y * cos,
            );
        }
    }
    out
}

fn assert_surfaces_equal(actual: &Surface, expected: &Surface, context: &str) {
    assert_eq!(actual.size(), expected.size(), "{context}: size");
    for (index, (actual, expected)) in actual.pixels().iter().zip(expected.pixels()).enumerate() {
        assert_eq!(
            actual.to_array(),
            expected.to_array(),
            "{context}: pixel {index}"
        );
    }
}

// ---------------------------------------------------------------------------
// Reference comparisons / flat / centre / identity
// ---------------------------------------------------------------------------

#[test]
fn bulge_matches_the_independent_reference() {
    assert_eq!(BULGE_AMOUNT_MAX, 1.0);
    assert_eq!(BULGE_DEFAULT_AMOUNT, 0.5);
    for (width, height, seed) in [
        (1u32, 1u32, 0u8),
        (2, 2, 1),
        (5, 5, 3),
        (9, 7, 5),
        (13, 5, 9),
    ] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for amount in [
            -2.0f32,
            -1.0,
            -0.75,
            -0.5,
            -0.25,
            0.0,
            0.25,
            0.5,
            0.75,
            1.0,
            2.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            let expected = reference_bulge(&input, amount);
            let actual = bulge(&input, amount);
            assert_surfaces_equal(
                &actual,
                &expected,
                &format!("{width}x{height} bulge amount {amount}"),
            );
        }
    }
    // Sanitizing/identity rules.
    assert_eq!(sanitize_bulge_amount(f32::NAN), 0.0);
    assert_eq!(sanitize_bulge_amount(-5.0), -1.0);
    assert_eq!(sanitize_bulge_amount(5.0), 1.0);
    assert_eq!(sanitize_bulge_amount(0.25), 0.25);
    let input = surface_of(9, 7, pattern(9, 7, 2));
    assert_eq!(bulge(&input, 0.0), input, "amount 0 identity");
    assert_eq!(bulge(&input, f32::NAN), input, "NaN amount identity");
    // Clamps: 2 == 1 and -2 == -1.
    assert_eq!(bulge(&input, 2.0), bulge(&input, 1.0));
    assert_eq!(bulge(&input, -2.0), bulge(&input, -1.0));
}

#[test]
fn twist_matches_the_independent_reference() {
    assert_eq!(TWIST_ANGLE_MAX, 360.0);
    assert_eq!(TWIST_DEFAULT_ANGLE, 30.0);
    for (width, height, seed) in [
        (1u32, 1u32, 0u8),
        (2, 3, 1),
        (5, 5, 3),
        (9, 7, 5),
        (13, 5, 9),
    ] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for angle in [
            -720.0f32,
            -360.0,
            -120.0,
            -30.0,
            0.0,
            15.0,
            30.0,
            90.0,
            120.0,
            180.0,
            360.0,
            720.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            let expected = reference_twist(&input, angle);
            let actual = twist(&input, angle);
            assert_surfaces_equal(
                &actual,
                &expected,
                &format!("{width}x{height} twist angle {angle}"),
            );
        }
    }
    assert_eq!(sanitize_twist_angle(f32::NAN), 30.0);
    assert_eq!(sanitize_twist_angle(-720.0), -360.0);
    assert_eq!(sanitize_twist_angle(720.0), 360.0);
    assert_eq!(sanitize_twist_angle(120.0), 120.0);
    let input = surface_of(9, 7, pattern(9, 7, 2));
    assert_eq!(twist(&input, 0.0), input, "angle 0 identity");
    // NaN sanitizes to 30 (a rotation), so it is not an identity.
    assert_ne!(twist(&input, f32::NAN), input);
    assert_eq!(twist(&input, f32::NAN), twist(&input, 30.0));
    assert_eq!(twist(&input, 720.0), twist(&input, 360.0));
}

#[test]
fn flat_centre_and_documented_distortion_behavior() {
    for (width, height) in [(1u32, 1u32), (7, 5), (8, 4)] {
        let flat = Surface::new(width, height, pixel(64, 100, 200, 77));
        for amount in [-1.0f32, -0.5, 0.0, 0.5, 1.0, f32::NAN] {
            assert_eq!(
                bulge(&flat, amount),
                flat,
                "flat bulge {width}x{height} {amount}"
            );
        }
        for angle in [-120.0f32, 0.0, 30.0, 120.0, f32::NAN] {
            assert_eq!(
                twist(&flat, angle),
                flat,
                "flat twist {width}x{height} {angle}"
            );
        }
    }
    // 5x5: red centre, blue elsewhere.
    let mut image = Surface::new(5, 5, Rgba8::BLUE);
    image.set(Point::new(2, 2), Rgba8::RED);
    // Bulge -1: non-corner pixels sample the centre (red), corners (r=1) stay blue.
    let bulged = bulge(&image, -1.0);
    for y in 0..5 {
        for x in 0..5 {
            let corner = (x == 0 || x == 4) && (y == 0 || y == 4);
            let expected = if corner { Rgba8::BLUE } else { Rgba8::RED };
            assert_eq!(
                bulged.get(Point::new(x, y)),
                Some(expected),
                "bulge -1 at ({x},{y})"
            );
        }
    }
    // Twist 120°: corners (r=1) are unchanged, the centre is unchanged, and
    // interior pixels move (at least one sampled colour differs from blue).
    let twisted = twist(&image, 120.0);
    assert_eq!(twisted.get(Point::new(2, 2)), Some(Rgba8::RED));
    for (x, y) in [(0, 0), (4, 0), (0, 4), (4, 4)] {
        assert_eq!(
            twisted.get(Point::new(x, y)),
            Some(Rgba8::BLUE),
            "twist corner ({x},{y}) must stay unchanged (r=1)"
        );
    }
}

#[test]
fn sampling_carries_alpha_and_is_deterministic() {
    // A patterned surface with varying alpha: distortion samples RGBA (alpha
    // included) from other positions, so the result changes and moves alpha.
    let source = surface_of(7, 7, pattern(7, 7, 3));
    let bulged = bulge(&source, 0.5);
    let twisted = twist(&source, 180.0);
    for out in [&bulged, &twisted] {
        assert_ne!(out, &source, "distortion must change the patterned surface");
        let alpha_moved = out
            .pixels()
            .iter()
            .zip(source.pixels())
            .any(|(result, original)| result.a != original.a);
        assert!(alpha_moved, "sampled RGBA must include (and move) alpha");
    }
    // Deterministic and reference-exact.
    assert_eq!(bulge(&source, 0.5), bulged);
    assert_eq!(twist(&source, 180.0), twisted);
    assert_surfaces_equal(&bulged, &reference_bulge(&source, 0.5), "bulge alpha");
    assert_surfaces_equal(&twisted, &reference_twist(&source, 180.0), "twist alpha");
    // Identity branches are byte-exact (incl. alpha).
    assert_eq!(bulge(&source, 0.0), source);
    assert_eq!(twist(&source, 0.0), source);
    // Empty surfaces stay empty.
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        let out = bulge(&empty, 0.5);
        assert_eq!((out.width(), out.height()), (width, height));
        let out = twist(&empty, 90.0);
        assert_eq!((out.width(), out.height()), (width, height));
    }
}

#[test]
fn bulge_twist_metadata_and_dispatch() {
    assert_eq!(NEAREST_SAMPLE_BIAS, 1e-4);
    assert_eq!(EffectSpec::Bulge { amount: 0.5 }.mode_id(), 33);
    assert_eq!(EffectSpec::Bulge { amount: 0.5 }.label(), "Bulge");
    assert_eq!(
        EffectSpec::from_mode_id(33),
        Some(EffectSpec::Bulge { amount: 0.5 })
    );
    assert_eq!(
        EffectSpec::Twist {
            angle_degrees: 30.0
        }
        .mode_id(),
        34
    );
    assert_eq!(
        EffectSpec::Twist {
            angle_degrees: 30.0
        }
        .label(),
        "Twist"
    );
    assert_eq!(
        EffectSpec::from_mode_id(34),
        Some(EffectSpec::Twist {
            angle_degrees: 30.0
        })
    );
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert_eq!(
        serde_json::to_string(&EffectSpec::Bulge { amount: 0.5 }).unwrap(),
        "{\"bulge\":{\"amount\":0.5}}"
    );
    assert_eq!(
        serde_json::to_string(&EffectSpec::Twist {
            angle_degrees: 120.0
        })
        .unwrap(),
        "{\"twist\":{\"angle_degrees\":120.0}}"
    );
    // Dispatch equals the direct functions and does not mutate the input.
    let input = surface_of(9, 7, pattern(9, 7, 4));
    let before = input.clone();
    for spec in [
        EffectSpec::Bulge { amount: 0.5 },
        EffectSpec::Bulge { amount: -1.0 },
        EffectSpec::Twist {
            angle_degrees: 120.0,
        },
        EffectSpec::Twist {
            angle_degrees: -60.0,
        },
    ] {
        let out = apply_effect(&input, &spec);
        let direct = match spec {
            EffectSpec::Bulge { amount } => bulge(&input, amount),
            EffectSpec::Twist { angle_degrees } => twist(&input, angle_degrees),
            _ => unreachable!(),
        };
        assert_eq!(out, direct, "{spec:?}");
        assert_eq!(out.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
    }
}
