//! CPU reference tests for `PolarInversion` (mode 48) and `Soften` (mode 49),
//! task-320 / 50th effect.
//!
//! * PolarInversion: centre `((w−1)/2,(h−1)/2)`, `radius2 = cx²+cy²`,
//!   `d = p−centre`, `inverted = radius2/max(|d|², 1e-6)`,
//!   `factor = 1 + (inverted−1)·amount`, sample `centre + d·factor`
//!   (nearest + `1e-4` bias + clamp). `amount == 0` is a clone; NaN→0; centre
//!   and corners are fixed; RGBA incl. alpha is sampled.
//! * Soften: Gaussian blur with radius `amount·8` using the existing kernel
//!   (edge-repeat); alpha is byte-identical. `amount` 0…1 (NaN→0); very small
//!   amounts (<1/16) are no-ops because the radius rounds to 0.

mod common;

use vpaint_core::{
    EffectSpec, NEAREST_SAMPLE_BIAS, POLAR_INVERSION_AMOUNT_MAX, POLAR_INVERSION_EPSILON, Point,
    Rgba8, SOFTEN_AMOUNT_MAX, SOFTEN_MAX_RADIUS, Surface, apply_effect, gaussian_blur,
    polar_inversion, sanitize_polar_inversion_amount, sanitize_soften_amount, soften,
};

fn pattern(width: u32, height: u32, seed: u8) -> Vec<Rgba8> {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            pixels.push(Rgba8::new(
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

fn reference_sample(surface: &Surface, x: f32, y: f32) -> Rgba8 {
    let width = surface.width() as i64;
    let height = surface.height() as i64;
    let index_x = ((x + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, width - 1) as usize;
    let index_y = ((y + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, height - 1) as usize;
    surface.pixels()[index_y * width as usize + index_x]
}

fn reference_polar_inversion(input: &Surface, amount: f32) -> Surface {
    let amount = if amount.is_nan() {
        0.0
    } else {
        amount.clamp(-POLAR_INVERSION_AMOUNT_MAX, POLAR_INVERSION_AMOUNT_MAX)
    };
    let mut out = input.clone();
    if input.is_empty() || amount == 0.0 {
        return out;
    }
    let (width, height) = (input.width(), input.height());
    if width <= 1 && height <= 1 {
        return out;
    }
    let centre_x = (width as f32 - 1.0) / 2.0;
    let centre_y = (height as f32 - 1.0) / 2.0;
    let radius2 = centre_x * centre_x + centre_y * centre_y;
    if radius2 <= 0.0 {
        return out;
    }
    for y in 0..height {
        for x in 0..width {
            let dx = x as f32 - centre_x;
            let dy = y as f32 - centre_y;
            let distance_sq = dx * dx + dy * dy;
            let inverted = radius2 / distance_sq.max(POLAR_INVERSION_EPSILON);
            let factor = 1.0 + (inverted - 1.0) * amount;
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] =
                reference_sample(input, centre_x + dx * factor, centre_y + dy * factor);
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

#[test]
fn polar_inversion_matches_the_independent_reference() {
    assert_eq!(POLAR_INVERSION_AMOUNT_MAX, 4.0);
    assert_eq!(POLAR_INVERSION_EPSILON, 1e-6);
    for (width, height, seed) in [
        (1u32, 1u32, 0u8),
        (2, 2, 1),
        (5, 5, 3),
        (9, 7, 5),
        (13, 5, 9),
    ] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for amount in [
            -4.0f32,
            -2.0,
            -1.0,
            -0.5,
            0.0,
            0.5,
            1.0,
            2.0,
            4.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            100.0,
        ] {
            assert_surfaces_equal(
                &polar_inversion(&input, amount),
                &reference_polar_inversion(&input, amount),
                &format!("{width}x{height} polar amount {amount}"),
            );
        }
    }
    // Flat images are unchanged; centre and corners are fixed points.
    let flat = Surface::new(7, 5, Rgba8::new(64, 100, 200, 77));
    for amount in [-1.0f32, 0.0, 0.5, 1.0, 100.0, f32::NAN] {
        assert_eq!(polar_inversion(&flat, amount), flat, "flat {amount}");
    }
    let mut image = surface_of(7, 5, pattern(7, 5, 7));
    image.set(Point::new(3, 2), Rgba8::new(1, 2, 3, 4));
    for amount in [-1.0f32, -0.5, 0.5, 1.0] {
        let out = polar_inversion(&image, amount);
        assert_eq!(
            out.get(Point::new(3, 2)),
            Some(Rgba8::new(1, 2, 3, 4)),
            "centre amount {amount}"
        );
        for (x, y) in [(0, 0), (6, 0), (0, 4), (6, 4)] {
            assert_eq!(
                out.get(Point::new(x, y)),
                image.get(Point::new(x, y)),
                "corner ({x},{y}) amount {amount}"
            );
        }
    }
    // +1 and -1 distort differently; amount 0 is a byte-exact clone.
    assert_ne!(polar_inversion(&image, 1.0), polar_inversion(&image, -1.0));
    assert_eq!(polar_inversion(&image, 0.0), image);
    assert_eq!(polar_inversion(&image, f32::NAN), image);
    // 1x1/empty clones; 100 clamps to 4, -100 to -4.
    let one = Surface::new(1, 1, Rgba8::new(9, 8, 7, 6));
    assert_eq!(polar_inversion(&one, 2.0), one);
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        assert_eq!(polar_inversion(&empty, 2.0), empty);
    }
    assert_eq!(polar_inversion(&image, 100.0), polar_inversion(&image, 4.0));
    assert_eq!(
        polar_inversion(&image, -100.0),
        polar_inversion(&image, -4.0)
    );
    // Radially symmetric input stays radially symmetric: equal distances from
    // the centre keep equal colours.
    let mut radial = Surface::transparent(9, 9);
    for y in 0..9 {
        for x in 0..9 {
            let dx = x as f32 - 4.0;
            let dy = y as f32 - 4.0;
            let value = ((dx * dx + dy * dy) * 4.0).min(255.0) as u8;
            radial.set(Point::new(x, y), Rgba8::new(value, value, value, 255));
        }
    }
    let out = polar_inversion(&radial, 1.0);
    for amount in [0.5f32, 1.0, -1.0] {
        let out = if amount == 1.0 {
            out.clone()
        } else {
            polar_inversion(&radial, amount)
        };
        for (x, y) in [(0, 0), (8, 0), (0, 8), (8, 8)] {
            assert_eq!(
                out.get(Point::new(x, y)),
                out.get(Point::new(8 - x, 8 - y)),
                "radial symmetry ({x},{y}) amount {amount}"
            );
        }
        assert_eq!(out.get(Point::new(2, 4)), out.get(Point::new(6, 4)));
    }
    // Alpha is sampled with the RGBA: a transparent source region can map onto
    // opaque target pixels (alpha not preserved).
    let mut alpha_pattern = Surface::transparent(9, 9);
    for y in 0..9 {
        for x in 0..9 {
            // Checkerboard alpha: nearest sampling shifts the parity for many
            // pixels, which directly proves that alpha is sampled.
            alpha_pattern.set(
                Point::new(x, y),
                Rgba8::new(10, 20, 30, if (x + y) % 2 == 0 { 255 } else { 0 }),
            );
        }
    }
    let sample = reference_polar_inversion(&alpha_pattern, 1.0);
    assert_surfaces_equal(
        &polar_inversion(&alpha_pattern, 1.0),
        &sample,
        "polar alpha",
    );
    // The mapping moves alpha values between source pixels (nearest sampling of
    // the binary-alpha pattern differs from the source).
    assert!(
        sample
            .pixels()
            .iter()
            .zip(alpha_pattern.pixels())
            .any(|(sampled, source)| sampled.a != source.a),
        "alpha must be sampled with the RGBA"
    );
}

#[test]
fn soften_equals_gaussian_blur_with_amount_times_eight() {
    assert_eq!(SOFTEN_AMOUNT_MAX, 1.0);
    assert_eq!(SOFTEN_MAX_RADIUS, 8.0);
    let input = surface_of(11, 9, pattern(11, 9, 3));
    for (amount, radius) in [
        (1.0f32, 8.0f32),
        (0.5, 4.0),
        (0.25, 2.0),
        (0.125, 1.0),
        (0.0625, 0.5),
    ] {
        let expected = gaussian_blur(&input, radius);
        assert_eq!(
            soften(&input, amount),
            expected,
            "soften {amount} == blur {radius}"
        );
    }
    // Amount 0.05 rounds to radius 0 -> byte-exact no-op (data-dependent).
    assert_eq!(soften(&input, 0.05), input);
    // Flat images are unchanged.
    let flat = Surface::new(7, 5, Rgba8::new(64, 100, 200, 77));
    for amount in [0.0f32, 0.05, 0.5, 1.0, 100.0, f32::NAN] {
        assert_eq!(soften(&flat, amount), flat, "flat soften {amount}");
    }
    // 1x1/empty are clones; clamps 100 == 1, NaN == 0.
    let one = Surface::new(1, 1, Rgba8::new(9, 8, 7, 6));
    assert_eq!(soften(&one, 1.0), one);
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        assert_eq!(soften(&empty, 0.5), empty);
    }
    assert_eq!(soften(&input, 100.0), soften(&input, 1.0));
    assert_eq!(soften(&input, f32::NAN), input);
    // Alpha is byte-identical to the source.
    let softened = soften(&input, 0.75);
    for (index, (source, result)) in input.pixels().iter().zip(softened.pixels()).enumerate() {
        assert_eq!(source.a, result.a, "alpha at pixel {index}");
    }
}

#[test]
fn polar_and_soften_sanitizers_metadata_and_dispatch() {
    // Sanitizers.
    assert_eq!(sanitize_polar_inversion_amount(f32::NAN), 0.0);
    assert_eq!(sanitize_polar_inversion_amount(-100.0), -4.0);
    assert_eq!(sanitize_polar_inversion_amount(100.0), 4.0);
    assert_eq!(sanitize_polar_inversion_amount(1.5), 1.5);
    assert_eq!(sanitize_soften_amount(f32::NAN), 0.0);
    assert_eq!(sanitize_soften_amount(-1.0), 0.0);
    assert_eq!(sanitize_soften_amount(100.0), 1.0);
    // Metadata / identity.
    let polar_spec = EffectSpec::PolarInversion { amount: 0.5 };
    assert_eq!(polar_spec.mode_id(), 48);
    assert_eq!(polar_spec.label(), "Polar Inversion");
    assert_eq!(
        EffectSpec::from_mode_id(48),
        Some(EffectSpec::PolarInversion { amount: 0.0 })
    );
    assert!(EffectSpec::PolarInversion { amount: 0.0 }.is_identity());
    assert!(!EffectSpec::PolarInversion { amount: 0.01 }.is_identity());
    assert_eq!(
        serde_json::to_string(&polar_spec).unwrap(),
        "{\"polar_inversion\":{\"amount\":0.5}}"
    );
    let soften_spec = EffectSpec::Soften { amount: 0.5 };
    assert_eq!(soften_spec.mode_id(), 49);
    assert_eq!(soften_spec.label(), "Soften");
    assert_eq!(
        EffectSpec::from_mode_id(49),
        Some(EffectSpec::Soften { amount: 0.0 })
    );
    assert!(EffectSpec::Soften { amount: 0.0 }.is_identity());
    assert!(!EffectSpec::Soften { amount: 0.01 }.is_identity());
    // NaN sanitizes to 0 -> the raw NaN spec is an identity as well.
    assert!(EffectSpec::Soften { amount: f32::NAN }.is_identity());
    assert_eq!(
        serde_json::to_string(&soften_spec).unwrap(),
        "{\"soften\":{\"amount\":0.5}}"
    );
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    // Dispatch equals the direct functions and does not mutate the input.
    let input = surface_of(9, 7, pattern(9, 7, 4));
    let before = input.clone();
    for spec in [
        EffectSpec::PolarInversion { amount: 0.75 },
        EffectSpec::PolarInversion { amount: -1.5 },
        EffectSpec::Soften { amount: 0.5 },
        EffectSpec::Soften { amount: 1.0 },
    ] {
        let out = apply_effect(&input, &spec);
        let direct = match spec {
            EffectSpec::PolarInversion { amount } => polar_inversion(&input, amount),
            EffectSpec::Soften { amount } => soften(&input, amount),
            _ => unreachable!(),
        };
        assert_eq!(out, direct, "{spec:?}");
        assert_eq!(out.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
    }
}
